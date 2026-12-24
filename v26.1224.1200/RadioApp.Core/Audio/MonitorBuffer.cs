using System;
using NAudio.Wave;

namespace RadioApp.Audio;

/// <summary>
/// Carries a copy of the program from the broadcast clock to a local sound device. The two run on
/// different clocks, so the buffer drops a little when it fills up and plays silence when it runs dry.
/// Writing never waits: a stuck or missing device cannot hold up the broadcast.
/// </summary>
public sealed class MonitorBuffer : IWaveProvider
{
	private readonly object _gate = new object();
	private readonly byte[] _ring;
	private readonly int _target;
	private int _start, _count;
	private bool _priming = true;
	private long _reads;

	public WaveFormat WaveFormat { get; }

	/// <summary>Counts device requests; stands still when the device has stalled.</summary>
	public long Reads { get { lock (_gate) return _reads; } }

	public MonitorBuffer(WaveFormat format, int targetMs = 200)
	{
		WaveFormat = format;
		_target = format.AverageBytesPerSecond / 1000 * targetMs / format.BlockAlign * format.BlockAlign;
		_ring = new byte[_target * 3];
	}

	public void Write(byte[] buffer, int offset, int count)
	{
		lock (_gate)
		{
			if (count > _ring.Length) return;
			if (_count + count > _ring.Length)
			{
				int drop = Math.Max(_count + count - _ring.Length, _count - _target);
				_start = (_start + drop) % _ring.Length;
				_count -= drop;
			}
			int at = (_start + _count) % _ring.Length;
			int first = Math.Min(count, _ring.Length - at);
			Buffer.BlockCopy(buffer, offset, _ring, at, first);
			Buffer.BlockCopy(buffer, offset + first, _ring, 0, count - first);
			_count += count;
			if (_count >= _target) _priming = false;
		}
	}

	public int Read(byte[] buffer, int offset, int count)
	{
		lock (_gate)
		{
			_reads++;
			int n = _priming ? 0 : Math.Min(count, _count);
			int first = Math.Min(n, _ring.Length - _start);
			Buffer.BlockCopy(_ring, _start, buffer, offset, first);
			Buffer.BlockCopy(_ring, 0, buffer, offset + first, n - first);
			_start = (_start + n) % _ring.Length;
			_count -= n;
			if (n < count)
			{
				Array.Clear(buffer, offset + n, count - n);
				_priming = true;
			}
			return count;
		}
	}
}

/// <summary>Passes audio through and copies it to the current monitor buffer, if there is one.</summary>
public sealed class MonitorTee : IWaveProvider
{
	private readonly IWaveProvider _source;
	private volatile MonitorBuffer? _monitor;

	public MonitorTee(IWaveProvider source) => _source = source;
	public WaveFormat WaveFormat => _source.WaveFormat;
	public MonitorBuffer? Monitor { get => _monitor; set => _monitor = value; }

	public int Read(byte[] buffer, int offset, int count)
	{
		int read = _source.Read(buffer, offset, count);
		if (read > 0) _monitor?.Write(buffer, offset, read);
		return read;
	}
}
