# RadioApp Studio v26.1224.1200 (Windows 10/11 x64)

Radio automation for Windows: gapless Auto-DJ, dayparts, sweepers and station IDs, cartwall, mic talk-over, scheduling, and Icecast/SHOUTcast streaming.

This release continues the C# line from v26.1125.1210. Its goal is that the station stays on air by itself. Settings and library carry over.

## New in v26.1224.1200

**Staying on air**
- A damaged file ends that song only. Before, a decoder error could stop all output for good.
- Songs that will not open are skipped, instead of playback stopping at the first one.
- In unattended mode (on by default) the broadcast runs on RadioApp's own clock, and a sound device only plays a copy. Connecting or disconnecting Remote Desktop does not touch the stream.
- Auto-DJ no longer fills the queue with one song back to back when a rotation has fewer songs than the queue holds.
- Damaged or missing files are left out of the rotation for a while instead of being picked again and again.
- If the music drive disappears, the emergency fallback playset starts at once. Set one under Settings with songs on a local disk; without it, a missing drive means silence.
- If the app crashes or freezes, a small guard process restarts it, and it resumes playing and streaming. File > Exit ends both. (Settings: "Restart RadioApp and resume playing".)
- The watchdog no longer skips good songs when the screen is slow to draw, as it can be on a Cloud PC or over RDP. It used to read the song position from the screen.
- A network drive that stops answering delays a song change by about 3 seconds at most, instead of freezing the app.
- The dead-air watchdog also recovers a deck that has died, a frozen sound card, and an empty library at boot. It leaves a deliberate Stop or Pause alone.
- The emergency fallback playset now really starts when it is needed.
- After a sound card failure the app returns to the card by itself. Repeated failures are retried less often.
- Sound devices are remembered by name, so replugging USB gear does not move the station to another output.
- On startup, playback begins before the music folders are scanned.
- Errors show in the status line. No dialog waits for a click.
- Only one copy of the app can run at a time.

**Protecting the library**
- A network drive that drops out no longer deletes its songs from the library and playsets.
- The library is backed up daily (7 kept). A damaged database is restored from the newest good backup.

**Also new**
- Daily play log (CSV) of songs, carts, sweepers and IDs: Help > Open Play Logs.
- "Test connection" checks the stream password and mount, not just that the server answers.
- Accented titles are sent to Icecast as UTF-8.
- The now-playing title is correct after picking a song by hand.
- Play works with an empty deck: it starts the queue.
- Runs on .NET 10 (support for .NET 8 ended in November 2026).

## Known limits

- If a network share hangs while a song is playing, listeners hear silence until Windows gives up on the read. Keeping music on a local disk avoids this.
- With automatic fallback to the software clock turned off, a lost sound card stops playback.

## Build and test

```powershell
dotnet test v26.1224.1200\RadioApp.Tests\RadioApp.Tests.csproj -c Release
v26.1224.1200\Installer\build-installer.cmd

# Runs the published app as an unattended station in a throwaway data folder, breaks things around it,
# and measures the received stream for silence. The last number is the soak time in minutes.
dotnet run --project v26.1224.1200\tools\StationTest -c Release -- v26.1224.1200\publish\RadioApp.exe station-test 60
```

Set `RADIOAPP_DATA_DIR` to run the app against a different data folder.

## Running on a remote computer over Remote Desktop

- **Disconnect, never sign out.** Close the Remote Desktop window with the X. Signing out ends every program, including RadioApp.
- Under Settings, turn on *start playout on startup*, *connect stream on startup* and *launch when Windows signs in*.
- After a restart (Windows Update, power cut) nothing runs until someone signs in. Set the PC to sign in automatically, or sign in over Remote Desktop yourself.
- If the PC belongs to a company or a hosting provider, ask whether disconnected sessions are ended after a time limit. The policy is *Set time limit for disconnected sessions*.
