using System;
using System.Collections.Generic;
using System.Threading;
using NAudio.Wave;
using RadioApp.Audio;
using RadioApp.Models;

namespace RadioApp.Services;

/// <summary>
/// Plays a copy of the program on a local or Remote Desktop sound device while the broadcast itself
/// runs on the software clock. Everything here happens on its own thread, and any failure only means
/// the operator hears nothing until the device is back.
/// </summary>
public sealed class LocalMonitorOutput : IDisposable
{
	private readonly MonitorTee _tee;
	private readonly AutoResetEvent _wake = new AutoResetEvent(false);
	private readonly object _gate = new object();
	private bool _enabled;
	private bool _suspended;
	private bool _reopen;
	private int _deviceNumber = -1;
	private string _deviceName = string.Empty;
	private volatile bool _disposed;
	private volatile string _status = "monitor off";

	public event Action? StatusChanged;
	public string Status => _status;

	public LocalMonitorOutput(MonitorTee tee)
	{
		_tee = tee;
		new Thread(Run) { IsBackground = true, Name = "RadioApp.LocalMonitor" }.Start();
	}

	public void Configure(bool enabled, int deviceNumber, string deviceName)
	{
		lock (_gate)
		{
			if (_enabled == enabled && _deviceNumber == deviceNumber && _deviceName == deviceName) return;
			(_enabled, _deviceNumber, _deviceName, _reopen) = (enabled, deviceNumber, deviceName, true);
		}
		_wake.Set();
	}

	/// <summary>Lets go of the device while nobody is connected to the desktop, and picks up the new one afterwards.</summary>
	public void SetSuspended(bool suspended)
	{
		lock (_gate) (_suspended, _reopen) = (suspended, true);
		_wake.Set();
	}

	private void Run()
	{
		WaveOutEvent? output = null;
		MonitorBuffer? buffer = null;
		int stopped = 0;
		long lastReads = 0;
		DateTime lastProgress = DateTime.UtcNow, nextTry = DateTime.MinValue;
		string lastError = string.Empty;

		while (!_disposed)
		{
			bool want, reopen;
			int number;
			string name;
			lock (_gate)
			{
				want = _enabled && !_suspended;
				(reopen, number, name) = (_reopen, _deviceNumber, _deviceName);
				_reopen = false;
			}
			if (reopen) nextTry = DateTime.MinValue;

			if (buffer != null && buffer.Reads != lastReads)
			{
				lastReads = buffer.Reads;
				lastProgress = DateTime.UtcNow;
			}
			bool failed = output != null && (Volatile.Read(ref stopped) != 0 || DateTime.UtcNow - lastProgress > TimeSpan.FromSeconds(5));
			if (output != null && (!want || reopen || failed))
			{
				if (failed && want) LogService.Info("Monitor", "Local sound device stopped. The broadcast is not affected.");
				_tee.Monitor = null;
				Close(output);
				(output, buffer) = (null, null);
				if (failed) nextTry = DateTime.UtcNow.AddSeconds(3);
			}

			if (output == null && want && DateTime.UtcNow >= nextTry)
			{
				nextTry = DateTime.UtcNow.AddSeconds(10);
				WaveOutEvent? candidate = null;
				try
				{
					IReadOnlyList<AudioDeviceInfo> devices = AudioPlaybackService.GetOutputDevices();
					if (devices.Count <= 2) throw new InvalidOperationException("no sound device");
					Volatile.Write(ref stopped, 0);
					buffer = new MonitorBuffer(_tee.WaveFormat);
					candidate = new WaveOutEvent { DesiredLatency = 150, NumberOfBuffers = 3, DeviceNumber = AudioDeviceResolver.Resolve(number, name, devices) };
					candidate.PlaybackStopped += (_, _) => { Volatile.Write(ref stopped, 1); _wake.Set(); };
					candidate.Init(buffer);
					candidate.Play();
					_tee.Monitor = buffer;
					(output, lastReads, lastProgress, lastError) = (candidate, 0, DateTime.UtcNow, string.Empty);
					LogService.Info("Monitor", $"Listening on a local sound device ({devices.Count - 2} present).");
				}
				catch (Exception ex)
				{
					if (candidate != null) Close(candidate);
					buffer = null;
					if (ex.Message != lastError) LogService.Info("Monitor", $"No local monitoring: {ex.Message}. The broadcast is not affected.");
					lastError = ex.Message;
				}
			}

			SetStatus(output != null ? "monitor on" : want ? "no sound device" : "monitor off");
			_wake.WaitOne(1000);
		}
		_tee.Monitor = null;
		if (output != null) Close(output);
	}

	/// <summary>Closing a device whose driver has gone can block, so it gets a thread of its own.</summary>
	private static void Close(WaveOutEvent output) =>
		new Thread(() =>
		{
			try { output.Stop(); } catch (Exception) { }
			Thread.Sleep(300);
			try { output.Dispose(); } catch (Exception) { }
		}) { IsBackground = true }.Start();

	private void SetStatus(string status)
	{
		if (_status == status) return;
		_status = status;
		StatusChanged?.Invoke();
	}

	public void Dispose()
	{
		_disposed = true;
		_wake.Set();
	}
}
