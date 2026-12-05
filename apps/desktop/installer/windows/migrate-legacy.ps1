# Prepares a machine for the Noyce setup wizard. Run by Noyce-Setup.exe before it copies files.
#
# 1. Stops Noyce, Gnomcode and their daemons when they run from the new install folder or from an
#    older install, so their files can be replaced or removed.
# 2. Removes older installs that used a different installer:
#    - Squirrel installs (Gnomcode 1.0 under %LOCALAPPDATA%\gnomcode, Noyce 2.0 test builds under
#      %LOCALAPPDATA%\noyce): runs Squirrel's own silent uninstall, then removes what it left.
#    - The Gnomcode 1.x native installer (%LOCALAPPDATA%\Gnomcode, Uninstall\Gnomcode): removes its
#      program files and Windows entries directly. Its own uninstaller is never run, because it also
#      clears sign-in and pairing state from the data folder.
# 3. Removes shortcuts, the sign-in (Run) entry, the PATH entry and Explorer menu entries that point
#    into a removed install.
#
# It never deletes user data: ~/.noyce, ~/.gnomcode, %APPDATA%\gnomcode-desktop and agent settings
# are outside every folder it touches, and inside an install folder it deletes only names the old
# installers created. Every location is a parameter so the logic can be tested against a scratch
# layout without touching the real user profile.
#
# Writes key=value lines to -ResultFile: autostart=1 when a removed install was set to start at
# sign-in, removed=<folder> per install removed, leftover=<what> per item that could not be removed.
[CmdletBinding()]
param(
  [string]$InstallDir = '',
  [string]$LocalAppData = $env:LOCALAPPDATA,
  [string]$DesktopDir = [Environment]::GetFolderPath('Desktop'),
  [string]$StartMenuDir = (Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'Microsoft\Windows\Start Menu\Programs'),
  [string]$SoftwareKey = 'HKCU:\Software',
  [string]$EnvironmentKey = 'HKCU:\Environment',
  [string]$ResultFile = '',
  [int]$UninstallTimeoutSeconds = 60
)
$ErrorActionPreference = 'Continue'
$results = New-Object System.Collections.Generic.List[string]
function Add-Result([string]$line) { $results.Add($line) }

function Get-FullPath([string]$path) {
  if ([string]::IsNullOrWhiteSpace($path)) { return $null }
  try { return [IO.Path]::GetFullPath($path.Trim().Trim('"')).TrimEnd('\') } catch { return $null }
}

function Test-Under([string]$path, [string]$root) {
  $p = Get-FullPath $path; $r = Get-FullPath $root
  if (-not $p -or -not $r) { return $false }
  return $p.Equals($r, [StringComparison]::OrdinalIgnoreCase) -or $p.StartsWith($r + '\', [StringComparison]::OrdinalIgnoreCase)
}

# The program path at the start of a command line such as "C:\x\app.exe" --background.
function Get-CommandProgram([string]$command) {
  if ([string]::IsNullOrWhiteSpace($command)) { return $null }
  $c = $command.Trim()
  if ($c.StartsWith('"')) { $end = $c.IndexOf('"', 1); if ($end -gt 1) { return $c.Substring(1, $end - 1) } return $null }
  $space = $c.IndexOf(' ')
  if ($space -gt 0) { return $c.Substring(0, $space) }
  return $c
}

$uninstallKey = Join-Path $SoftwareKey 'Microsoft\Windows\CurrentVersion\Uninstall'
$runKey = Join-Path $SoftwareKey 'Microsoft\Windows\CurrentVersion\Run'
$approvedKey = Join-Path $SoftwareKey 'Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'

# ---- Find older installs -------------------------------------------------------------------------
$squirrel = New-Object System.Collections.Generic.List[string]
$native = New-Object System.Collections.Generic.List[string]
$legacyKeys = New-Object System.Collections.Generic.List[string]
function Add-Unique($list, [string]$dir) {
  $full = Get-FullPath $dir
  if ($full -and -not ($list | Where-Object { $_.Equals($full, [StringComparison]::OrdinalIgnoreCase) })) { $list.Add($full) }
}

if (Test-Path $uninstallKey) {
  foreach ($key in Get-ChildItem $uninstallKey -ErrorAction SilentlyContinue) {
    $p = Get-ItemProperty $key.PSPath -ErrorAction SilentlyContinue
    if (-not $p) { continue }
    $name = $key.PSChildName
    $label = "$name $($p.DisplayName) $($p.InstallLocation)"
    if ($label -notmatch '(?i)noyce|gnomcode') { continue }
    $uninstall = "$($p.UninstallString) $($p.QuietUninstallString)"
    if ($uninstall -match '(?i)Update\.exe') {
      $dir = if ($p.InstallLocation) { $p.InstallLocation } else { Split-Path (Get-CommandProgram $p.UninstallString) -Parent }
      if ($dir -and (Test-Path (Join-Path $dir 'Update.exe'))) { Add-Unique $squirrel $dir }
      $legacyKeys.Add($key.PSPath)
    } elseif ($uninstall -match '(?i)(Noyce|Gnomcode)-Uninstall\.exe') {
      if ($p.InstallLocation) { Add-Unique $native $p.InstallLocation }
      $legacyKeys.Add($key.PSPath)
    }
  }
}
foreach ($name in 'noyce', 'gnomcode') {
  $dir = Join-Path $LocalAppData $name
  if (Test-Path (Join-Path $dir 'Update.exe')) { Add-Unique $squirrel $dir }
}
$nativeDefault = Join-Path $LocalAppData 'Gnomcode'
if ((Test-Path (Join-Path $nativeDefault 'Noyce-Uninstall.exe')) -or (Test-Path (Join-Path $nativeDefault 'Gnomcode-Uninstall.exe')) -or
    ((Test-Path (Join-Path $nativeDefault 'desktop\noyce-desktop.exe')) -and -not (Test-Path (Join-Path $nativeDefault 'Update.exe')))) {
  Add-Unique $native $nativeDefault
}
# The new install folder is never treated as an older install, even if a user picked it.
$target = Get-FullPath $InstallDir
$squirrel = @($squirrel | Where-Object { -not $target -or -not $_.Equals($target, [StringComparison]::OrdinalIgnoreCase) })
$native = @($native | Where-Object { -not $target -or -not $_.Equals($target, [StringComparison]::OrdinalIgnoreCase) })
$legacyDirs = @($squirrel) + @($native)

# ---- Stop running copies -------------------------------------------------------------------------
$stopRoots = @($legacyDirs)
if ($target) { $stopRoots += $target }
function Test-UnderAny([string]$path) { foreach ($r in $stopRoots) { if (Test-Under $path $r) { return $true } } return $false }
function Stop-NoyceProcesses {
  if ($stopRoots.Count -eq 0) { return }
  $names = 'noyce-desktop.exe', 'gnomcode-desktop.exe', 'noyce.exe', 'gnomcode.exe', 'noyce-hook.exe', 'gnomcode-hook.exe'
  $procs = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue | Where-Object {
    $_.ProcessId -ne $PID -and ($names -contains $_.Name) -and $_.ExecutablePath -and (Test-UnderAny $_.ExecutablePath)
  })
  $ordered = @($procs | Where-Object { $_.Name -like '*-desktop.exe' }) + @($procs | Where-Object { $_.Name -notlike '*-desktop.exe' })
  # The desktop app may be this setup's parent (the in-app updater starts it), so it is stopped on its
  # own; the daemon is stopped with its process tree (terminal hosts and the agents they run).
  foreach ($proc in $ordered) {
    if ($proc.Name -like '*-desktop.exe') { & taskkill.exe /F /PID $proc.ProcessId 2>$null | Out-Null }
    else { & taskkill.exe /T /F /PID $proc.ProcessId 2>$null | Out-Null }
  }
  if ($ordered.Count -gt 0) { Start-Sleep -Milliseconds 800 }
}
Stop-NoyceProcesses

# ---- Remember and remove the sign-in entry -------------------------------------------------------
# The sign-in entry is the Run value 'Noyce'; builds before 2.0 wrote 'Gnomcode'. Only an entry that
# points into an older install is removed; the new install writes its own 'Noyce' entry. A choice made
# in Task Manager (StartupApproved) is respected: a disabled entry is not turned back on.
foreach ($name in 'Noyce', 'Gnomcode') {
  $runCommand = $null
  try { $runCommand = (Get-ItemProperty -Path $runKey -Name $name -ErrorAction Stop).$name } catch {}
  if (-not $runCommand) { continue }
  $program = Get-CommandProgram $runCommand
  if ($program -and ($legacyDirs | Where-Object { Test-Under $program $_ }).Count -gt 0) {
    $disabled = $false
    try {
      $flag = (Get-ItemProperty -Path $approvedKey -Name $name -ErrorAction Stop).$name
      if ($flag -and $flag.Length -gt 0 -and ($flag[0] -band 1)) { $disabled = $true }
    } catch {}
    if (-not $disabled) { Add-Result 'autostart=1' }
    Remove-ItemProperty -Path $runKey -Name $name -ErrorAction SilentlyContinue
  }
}

# ---- Shortcuts -----------------------------------------------------------------------------------
$shell = $null
try { $shell = New-Object -ComObject WScript.Shell } catch {}
function Get-ShortcutTarget([string]$lnk) {
  if (-not $shell) { return $null }
  try { return $shell.CreateShortcut($lnk).TargetPath } catch { return $null }
}
function Remove-LegacyShortcuts([string]$folder, [bool]$pruneEmpty) {
  if (-not $folder -or -not (Test-Path $folder)) { return }
  foreach ($lnk in Get-ChildItem -Path $folder -Filter '*.lnk' -File -ErrorAction SilentlyContinue) {
    $t = Get-ShortcutTarget $lnk.FullName
    if ($t -and ($legacyDirs | Where-Object { Test-Under $t $_ }).Count -gt 0) {
      Remove-Item -LiteralPath $lnk.FullName -Force -ErrorAction SilentlyContinue
      if (Test-Path -LiteralPath $lnk.FullName) { Add-Result "leftover=$($lnk.FullName)" }
    }
  }
  if ($pruneEmpty -and -not (Get-ChildItem -LiteralPath $folder -Force -ErrorAction SilentlyContinue)) {
    Remove-Item -LiteralPath $folder -Force -ErrorAction SilentlyContinue
  }
}

# ---- Squirrel installs ---------------------------------------------------------------------------
foreach ($dir in $squirrel) {
  $update = Join-Path $dir 'Update.exe'
  if (Test-Path $update) {
    try {
      $p = Start-Process -FilePath $update -ArgumentList '--uninstall', '-s' -WindowStyle Hidden -PassThru
      if (-not $p.WaitForExit($UninstallTimeoutSeconds * 1000)) { try { $p.Kill() } catch {} }
    } catch { }
    Stop-NoyceProcesses
  }
  # Squirrel removes the folder itself; clear only Squirrel-owned names if anything remains.
  if (Test-Path $dir) {
    $owned = @(Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue | Where-Object {
      $_.Name -match '^(?i)(Update\.exe|packages|app-\d.*|noyce-desktop\.exe|gnomcode-desktop\.exe|app\.ico|SquirrelSetup\.log|Squirrel-.*\.log|\.dead)$'
    })
    foreach ($item in $owned) { Remove-Item -LiteralPath $item.FullName -Recurse -Force -ErrorAction SilentlyContinue }
    foreach ($item in $owned) { if (Test-Path -LiteralPath $item.FullName) { Add-Result "leftover=$($item.FullName)" } }
    if (-not (Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue)) { Remove-Item -LiteralPath $dir -Force -ErrorAction SilentlyContinue }
  }
  Add-Result "removed=$dir"
}

# ---- Gnomcode 1.x native installs ----------------------------------------------------------------
$nativeNames = '^(?i)(noyce|gnomcode|noyce-hook|gnomcode-hook)\.exe$|^(?i)(Noyce|Gnomcode)-Uninstall\.exe$|^(?i)(noyce|gnomcode)(-tray)?\.ico$|^(?i)(noyce|gnomcode)-mark\.png$|^(?i)(tray\.ps1|open-folder\.ps1|run-tray\.vbs|open-console\.vbs|open-dashboard\.vbs|LICENSE|THIRD_PARTY_NOTICES\.html|desktop)$'
foreach ($dir in $native) {
  # Registry entries may name the folder by its 8.3 short name (C:\Users\RUNNER~1\...). Read it now: once
  # the folder is gone only the long name is left to compare against.
  $dirForms = @($dir)
  try { $short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($dir).ShortPath; if ($short) { $dirForms += $short } } catch {}
  if (Test-Path $dir) {
    $owned = @(Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue | Where-Object { $_.Name -match $nativeNames })
    foreach ($item in $owned) { Remove-Item -LiteralPath $item.FullName -Recurse -Force -ErrorAction SilentlyContinue }
    foreach ($item in $owned) { if (Test-Path -LiteralPath $item.FullName) { Add-Result "leftover=$($item.FullName)" } }
    if (-not (Get-ChildItem -LiteralPath $dir -Force -ErrorAction SilentlyContinue)) { Remove-Item -LiteralPath $dir -Force -ErrorAction SilentlyContinue }
  }
  # Explorer "Open with Noyce" entries ran a script from the removed folder.
  foreach ($menu in 'Classes\Directory\shell\Gnomcode', 'Classes\Directory\Background\shell\Gnomcode') {
    $menuKey = Join-Path $SoftwareKey $menu
    try {
      $command = (Get-ItemProperty -Path (Join-Path $menuKey 'command') -ErrorAction Stop).'(default)'
      if ($command -and ($dirForms | Where-Object { $command.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 })) { Remove-Item -Path $menuKey -Recurse -Force -ErrorAction SilentlyContinue }
    } catch {}
  }
  Add-Result "removed=$dir"
}

# ---- Entries that point into a removed install ---------------------------------------------------
foreach ($key in $legacyKeys) { Remove-Item -Path $key -Recurse -Force -ErrorAction SilentlyContinue }
if ($legacyDirs.Count -gt 0) {
  Remove-LegacyShortcuts $DesktopDir $false
  Remove-LegacyShortcuts $StartMenuDir $false
  if ($StartMenuDir -and (Test-Path $StartMenuDir)) {
    foreach ($sub in Get-ChildItem -LiteralPath $StartMenuDir -Directory -ErrorAction SilentlyContinue) { Remove-LegacyShortcuts $sub.FullName $true }
  }
}
# The 1.x installer added its folder to the user PATH for the noyce and gnomcode commands.
if ($native.Count -gt 0 -and (Test-Path $EnvironmentKey)) {
  $item = Get-Item -Path $EnvironmentKey
  $path = $item.GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
  if ($path) {
    $parts = @($path -split ';' | Where-Object { $_ -ne '' })
    $kept = @($parts | Where-Object { $part = $_; -not ($native | Where-Object { (Get-FullPath ([Environment]::ExpandEnvironmentVariables($part))) -eq $_ }) })
    if ($kept.Count -ne $parts.Count) {
      $kind = $item.GetValueKind('Path')
      Set-ItemProperty -Path $EnvironmentKey -Name 'Path' -Value ($kept -join ';') -Type $kind
    }
  }
}

if ($ResultFile) { Set-Content -LiteralPath $ResultFile -Value $results -Encoding ASCII }
else { $results }
exit 0
