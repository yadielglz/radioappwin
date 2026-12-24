using System;
using System.Threading;
using NAudio.Wave;

namespace RadioApp.Audio;

/// <summary>
/// Hands the single program chain to one output device at a time. When outputs are swapped the old
/// feed is retired, so a slow or hung driver can be closed in the background while the new device is
/// already playing. If the chain is blocked (for example on a dead network share) the device is given
/// silence instead of being stalled with it.
/// </summary>
public sealed class SwitchableOutputFeed
{
	private readonly IWaveProvider _source;
	private readonly object _readGate = new object();
	private readonly int _waitMs;
	private Tap? _live;

	public SwitchableOutputFeed(IWaveProvider source, int waitMs = 60)
	{
		_source = source;
		_waitMs = waitMs;
	}

	/// <summary>Creates a feed for a device that is being opened. It is silent until <see cref="Activate"/>.</summary>
	public IWaveProvider CreateTap() => new Tap(this);

	/// <summary>Makes this the only feed that receives audio; the previous one reports end of stream.</summary>
	public void Activate(IWaveProvider tap) => Volatile.Write(ref _live, (Tap)tap);

	public void Deactivate() => Volatile.Write(ref _live, null);

	private sealed class Tap : IWaveProvider
	{
		private readonly SwitchableOutputFeed _feed;
		public WaveFormat WaveFormat => _feed._source.WaveFormat;
		public Tap(SwitchableOutputFeed feed) => _feed = feed;

		public int Read(byte[] buffer, int offset, int count)
		{
			if (!ReferenceEquals(Volatile.Read(ref _feed._live), this)) return 0;
			if (!Monitor.TryEnter(_feed._readGate, _feed._waitMs))
			{
				Array.Clear(buffer, offset, count);
				return count;
			}
			try
			{
				if (!ReferenceEquals(Volatile.Read(ref _feed._live), this)) return 0;
				return _feed._source.Read(buffer, offset, count);
			}
			finally
			{
				Monitor.Exit(_feed._readGate);
			}
		}
	}
}
