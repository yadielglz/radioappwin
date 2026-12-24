using System;
using System.Collections.Generic;
using System.Linq;
using RadioApp.Models;

namespace RadioApp.Services;

/// <summary>
/// Windows renumbers sound cards when one is plugged or unplugged. Matching on the saved name keeps
/// the station on the card the operator picked.
/// </summary>
public static class AudioDeviceResolver
{
	public const int WindowsDefault = -1;

	/// <returns>The device number to use now; Windows default when the chosen card is missing.</returns>
	public static int Resolve(int savedNumber, string? savedName, IReadOnlyList<AudioDeviceInfo> devices)
	{
		if (string.IsNullOrWhiteSpace(savedName))
		{
			return devices.Any(d => d.DeviceNumber == savedNumber) ? savedNumber : WindowsDefault;
		}

		bool Named(AudioDeviceInfo d) => d.DeviceNumber >= 0 && string.Equals(d.Name, savedName, StringComparison.OrdinalIgnoreCase);
		AudioDeviceInfo? match = devices.FirstOrDefault(d => Named(d) && d.DeviceNumber == savedNumber) ?? devices.FirstOrDefault(Named);
		return match?.DeviceNumber ?? WindowsDefault;
	}

	/// <summary>Name to remember for a device number; empty for the Windows default and the software clock.</summary>
	public static string NameFor(int number, IReadOnlyList<AudioDeviceInfo> devices) =>
		number < 0 ? string.Empty : devices.FirstOrDefault(d => d.DeviceNumber == number)?.Name ?? string.Empty;
}
