using System;

namespace RadioApp.Services;

public enum DeadAirAction
{
	None,
	/// <summary>Playback should be running but nothing is loaded: start the next track.</summary>
	StartNext,
	/// <summary>The device is pulling audio but the track is silent or frozen: move on.</summary>
	SkipTrack,
	/// <summary>The device stopped pulling audio: reopen it.</summary>
	RestartOutput,
	/// <summary>Reopening did not help: run on the software clock so the stream survives.</summary>
	ForceHeadless
}

public readonly record struct DeadAirSample(
	bool Enabled,
	bool WantsPlayback,
	bool IsPlaying,
	TimeSpan Position,
	double SilenceSeconds,
	long FramesRendered,
	double TimeoutSeconds);

/// <summary>
/// Decides what to do when the station goes quiet. Call once per second. It is told what the operator
/// wants (playing or not) separately from what the deck is doing, so a deck that died is not mistaken
/// for one that was stopped on purpose.
/// </summary>
public sealed class DeadAirMonitor
{
	private long _lastFrames = -1;
	private TimeSpan _lastPosition = TimeSpan.MinValue;
	private double _notPlaying;
	private double _outputFrozen;
	private double _positionFrozen;
	private int _outputRestarts;

	public DeadAirAction Tick(in DeadAirSample s, double elapsedSeconds = 1.0)
	{
		if (!s.Enabled || !s.WantsPlayback)
		{
			Reset();
			return DeadAirAction.None;
		}

		double timeout = Math.Max(3.0, s.TimeoutSeconds);

		if (!s.IsPlaying)
		{
			_outputFrozen = _positionFrozen = 0;
			_notPlaying += elapsedSeconds;
			if (_notPlaying < timeout) return DeadAirAction.None;
			_notPlaying = 0;
			return DeadAirAction.StartNext;
		}
		_notPlaying = 0;

		if (s.FramesRendered == _lastFrames)
		{
			_outputFrozen += elapsedSeconds;
			if (_outputFrozen < timeout) return DeadAirAction.None;
			_outputFrozen = 0;
			_positionFrozen = 0;
			return ++_outputRestarts == 1 ? DeadAirAction.RestartOutput : DeadAirAction.ForceHeadless;
		}
		_lastFrames = s.FramesRendered;
		_outputFrozen = 0;

		if (s.Position == _lastPosition)
		{
			_positionFrozen += elapsedSeconds;
		}
		else
		{
			_lastPosition = s.Position;
			_positionFrozen = 0;
			_outputRestarts = 0;
		}

		if (s.SilenceSeconds >= timeout || _positionFrozen >= timeout)
		{
			_positionFrozen = 0;
			return DeadAirAction.SkipTrack;
		}
		return DeadAirAction.None;
	}

	public void Reset()
	{
		_lastFrames = -1;
		_lastPosition = TimeSpan.MinValue;
		_notPlaying = _outputFrozen = _positionFrozen = 0;
		_outputRestarts = 0;
	}
}
