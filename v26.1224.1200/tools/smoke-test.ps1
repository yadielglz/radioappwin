# Runs the real published app against a throwaway data folder, a fake Icecast server and generated
# music, damages part of the music while it is off air, and checks that the station stays on.
param([Parameter(Mandatory)][string]$Exe, [string]$OutDir = "smoke")
$ErrorActionPreference = 'Stop'
$OutDir = (New-Item -ItemType Directory -Force $OutDir).FullName
$work = Join-Path ([IO.Path]::GetTempPath()) ("radioapp-smoke-" + [guid]::NewGuid().ToString('N'))
$data = (New-Item -ItemType Directory "$work/data").FullName
$music = (New-Item -ItemType Directory "$work/music").FullName
$port = 18473

Add-Type -TypeDefinition @'
using System; using System.IO; using System.Net; using System.Net.Sockets; using System.Text; using System.Threading; using System.Runtime.InteropServices;
public static class Smoke {
  public static long AudioBytes; public static int Sources; public static string LastSong = ""; public static long LoudBytes;
  public static void Serve(int port, string mp3Path) {
    var l = new TcpListener(IPAddress.Loopback, port); l.Start();
    new Thread(() => { while (true) { var c = l.AcceptTcpClient(); new Thread(() => { try { Handle(c, mp3Path); } catch { } }) { IsBackground = true }.Start(); } }) { IsBackground = true }.Start();
  }
  static void Handle(TcpClient c, string path) {
    using (c) { var s = c.GetStream(); var b = new byte[65536]; int n = s.Read(b, 0, b.Length); string h = Encoding.UTF8.GetString(b, 0, n);
      if (h.StartsWith("GET")) { int i = h.IndexOf("song="); if (i > 0) LastSong = Uri.UnescapeDataString(h.Substring(i + 5).Split(' ', '&')[0]);
        var r = Encoding.ASCII.GetBytes("HTTP/1.0 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); s.Write(r, 0, r.Length); return; }
      Interlocked.Increment(ref Sources);
      var ok = Encoding.ASCII.GetBytes("HTTP/1.0 200 OK\r\n\r\n"); s.Write(ok, 0, ok.Length);
      using (var f = new FileStream(path, FileMode.Append, FileAccess.Write, FileShare.ReadWrite)) while ((n = s.Read(b, 0, b.Length)) > 0) { f.Write(b, 0, n); f.Flush(); Interlocked.Add(ref AudioBytes, n); } }
  }
  public static void Tone(string path, double hz, double seconds) {
    int n = (int)(44100 * seconds); using (var w = new BinaryWriter(File.Create(path))) {
      w.Write(Encoding.ASCII.GetBytes("RIFF")); w.Write(36 + n * 4); w.Write(Encoding.ASCII.GetBytes("WAVEfmt ")); w.Write(16); w.Write((short)1); w.Write((short)2);
      w.Write(44100); w.Write(176400); w.Write((short)4); w.Write((short)16); w.Write(Encoding.ASCII.GetBytes("data")); w.Write(n * 4);
      for (int i = 0; i < n; i++) { short v = (short)(9000 * Math.Sin(2 * Math.PI * hz * i / 44100)); w.Write(v); w.Write(v); } } }
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  public struct RECT { public int L, T, R, B; }
}
'@
Add-Type -AssemblyName System.Drawing

function Shot($proc, $name) {
  $proc.Refresh(); $r = New-Object Smoke+RECT
  if ($proc.MainWindowHandle -eq 0 -or -not [Smoke]::GetWindowRect($proc.MainWindowHandle, [ref]$r)) { Write-Host "no window for $name"; return }
  $bmp = New-Object Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T); $g = [Drawing.Graphics]::FromImage($bmp)
  $dc = $g.GetHdc(); [void][Smoke]::PrintWindow($proc.MainWindowHandle, $dc, 2); $g.ReleaseHdc($dc)
  $bmp.Save("$OutDir/$name.png"); $g.Dispose(); $bmp.Dispose()
}
function Plays { @(Get-ChildItem "$data/playlogs/*.csv" -ErrorAction SilentlyContinue | ForEach-Object { Import-Csv $_ }) }
function WaitFor($what, $seconds, [scriptblock]$test, $proc) {
  $until = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $until) {
    if (& $test) { Write-Host "ok: $what"; return }
    if ($proc.HasExited) { throw "App exited (code $($proc.ExitCode)) while waiting for: $what" }
    Start-Sleep -Milliseconds 500
  }
  throw "Timed out waiting for: $what"
}

$proc = $null; $passed = $false
try {
  1..8 | ForEach-Object { [Smoke]::Tone("$music/Artist $_ - Song $_.wav", 200 + 60 * $_, 9) }
  @{ OutputDeviceNumber = -2; AutoStartPlaybackOnStartup = $true; AutoConnectStreamOnStartup = $true; AutoDjEnabled = $true
     AutoDjFillCurrentHour = $false; WatchedLibraryFolders = @($music); StreamHost = '127.0.0.1'; StreamPort = $port; StreamPassword = 'x'
     AutoCheckForUpdatesOnStartup = $false; MinimizeToTray = $false; CloseToTray = $false; SettingsSchemaVersion = 3
     TopOfHourSyncEnabled = $false } | ConvertTo-Json | Set-Content "$data/settings.json"
  $env:RADIOAPP_DATA_DIR = $data
  [Smoke]::Serve($port, "$OutDir/stream.mp3")
  try { Set-DisplayResolution -Width 1920 -Height 1080 -Force | Out-Null } catch { Write-Host "resolution unchanged" }

  Write-Host '--- 1. empty library at start: import, go on air, stream, change songs'
  $proc = Start-Process $Exe -PassThru
  WaitFor 'stream connected' 60 { [Smoke]::Sources -ge 1 } $proc
  WaitFor 'three songs on air' 90 { (Plays).Count -ge 3 } $proc
  WaitFor 'song title sent to the stream' 15 { [Smoke]::LastSong -ne '' } $proc
  Shot $proc 'console'
  [void]$proc.CloseMainWindow()
  if (-not $proc.WaitForExit(20000)) { throw 'App did not close cleanly.' }
  $firstRun = (Plays).Count

  Write-Host '--- 2. damage five of eight songs; the station must step over them'
  1..5 | ForEach-Object { [IO.File]::WriteAllBytes("$music/Artist $_ - Song $_.wav", (New-Object byte[] 5000)) }
  $before = [Smoke]::AudioBytes
  $proc = Start-Process $Exe -PassThru
  WaitFor 'four more songs on air' 90 { (Plays).Count -ge $firstRun + 4 } $proc
  Shot $proc 'console-after-damage'
  $bytes = [Smoke]::AudioBytes - $before
  if ($bytes -lt 200000) { throw "Only $bytes bytes streamed in the second run." }
  [void]$proc.CloseMainWindow()
  if (-not $proc.WaitForExit(20000)) { throw 'App did not close cleanly.' }

  $bad = @(Plays | Select-Object -Skip $firstRun | Where-Object { $_.File -match 'Song [1-5]\.wav' })
  if ($bad.Count) { throw "Damaged files were logged as played: $($bad.File -join ', ')" }
  $log = Get-Content "$data/logs/*.log"
  if ($log -match '\[?Fatal') { throw "Unhandled errors in the log:`n$(($log -match 'Fatal') -join "`n")" }
  if (-not (Test-Path "$data/backups/auto-*.db")) { throw 'No library backup was made.' }
  Write-Host "SMOKE TEST PASSED: $((Plays).Count) plays, $([Smoke]::AudioBytes) bytes streamed, $([Smoke]::Sources) stream connections."
  $passed = $true
}
finally {
  if ($proc -and -not $proc.HasExited) { Shot $proc 'at-failure'; $proc.Kill() }
  if (-not $passed) { Write-Host '--- app log'; Get-Content "$data/logs/*.log" | Select-Object -Last 150 | Write-Host }
  Copy-Item "$data/logs", "$data/playlogs", "$data/settings.json" $OutDir -Recurse -Force -ErrorAction SilentlyContinue
}
