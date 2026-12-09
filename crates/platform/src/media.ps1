$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.DataReader, Windows.Storage.Streams, ContentType = WindowsRuntime]
$asTaskOp = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | Select-Object -First 1
function Await($op, [Type]$type) { $t = $asTaskOp.MakeGenericMethod($type).Invoke($null, @($op)); $null = $t.Wait(4000); $t.Result }
$mgrType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]
$mgr = Await ($mgrType::RequestAsync()) $mgrType
function Pick($id) {
  if ($id) { foreach ($s in $mgr.GetSessions()) { if ($s.SourceAppUserModelId -eq $id) { return $s } } }
  $c = $mgr.GetCurrentSession(); if ($c) { return $c }
  return ($mgr.GetSessions() | Select-Object -First 1)
}
function Art($props) {
  try {
    if (-not $props.Thumbnail) { return $null }
    $stream = Await ($props.Thumbnail.OpenReadAsync()) ([Windows.Storage.Streams.IRandomAccessStreamWithContentType])
    if ($stream.Size -gt 2000000) { return $null }
    $reader = New-Object Windows.Storage.Streams.DataReader($stream.GetInputStreamAt(0))
    $n = Await ($reader.LoadAsync([uint32]$stream.Size)) ([uint32])
    $bytes = New-Object byte[] $n; $reader.ReadBytes($bytes)
    return 'data:' + $stream.ContentType + ';base64,' + [Convert]::ToBase64String($bytes)
  } catch { return $null }
}
$script:artKey = ''
$script:artVal = $null
function CachedArt($id, $p) {
  $k = "$id`t$($p.Title)`t$($p.Artist)`t$($p.AlbumTitle)"
  if ($k -ne $script:artKey -or $null -eq $script:artVal) {
    $script:artKey = $k
    $script:artVal = Art $p
  }
  return $script:artVal
}
function Status($id) {
  $players = @($mgr.GetSessions() | ForEach-Object { @{ id = $_.SourceAppUserModelId } })
  $s = Pick $id
  $now = $null
  if ($s) {
    $p = Await ($s.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
    $info = $s.GetPlaybackInfo(); $tl = $s.GetTimelineProperties(); $c = $info.Controls
    $now = @{
      id = $s.SourceAppUserModelId; title = $p.Title; artist = $p.Artist; album = $p.AlbumTitle
      status = [string]$info.PlaybackStatus
      position = $tl.Position.TotalSeconds; duration = ($tl.EndTime - $tl.StartTime).TotalSeconds
      shuffle = $info.IsShuffleActive; repeat = [string]$info.AutoRepeatMode
      can_seek = $c.IsPlaybackPositionEnabled; can_next = $c.IsNextEnabled; can_previous = $c.IsPreviousEnabled
      can_play_pause = ($c.IsPlayEnabled -or $c.IsPauseEnabled -or $c.IsPlayPauseToggleEnabled)
      can_shuffle = $c.IsShuffleEnabled; can_repeat = $c.IsRepeatEnabled
      art = (CachedArt $s.SourceAppUserModelId $p)
    }
  }
  @{ players = $players; now = $now } | ConvertTo-Json -Compress -Depth 4
}
function Control($id, $action, $arg) {
  $s = Pick $id; if (-not $s) { return '{"ok":false}' }
  $op = switch ($action) {
    'play_pause' { $s.TryTogglePlayPauseAsync() }
    'next' { $s.TrySkipNextAsync() }
    'previous' { $s.TrySkipPreviousAsync() }
    'seek' { $s.TryChangePlaybackPositionAsync([long]([double]$arg * 10000000)) }
    'shuffle' { $s.TryChangeShuffleActiveAsync($arg -eq 'true') }
    'repeat' { $s.TryChangeAutoRepeatModeAsync([Windows.Media.MediaPlaybackAutoRepeatMode]$arg) }
  }
  if (-not $op) { return '{"ok":false}' }
  $ok = Await $op ([bool])
  @{ ok = [bool]$ok } | ConvertTo-Json -Compress
}
while ($true) {
  $line = [Console]::In.ReadLine()
  if ($null -eq $line) { break }
  $parts = $line.Split("`t")
  try {
    if ($parts[0] -eq 'status') { [Console]::Out.WriteLine((Status $parts[1])) }
    elseif ($parts[0] -eq 'control') { [Console]::Out.WriteLine((Control $parts[1] $parts[2] $parts[3])) }
    else { [Console]::Out.WriteLine('{"error":"unknown"}') }
  } catch { [Console]::Out.WriteLine('{"error":"failed"}') }
  [Console]::Out.Flush()
}
