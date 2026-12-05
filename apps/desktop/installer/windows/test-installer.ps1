# Installs, reinstalls and uninstalls Noyce-Setup.exe silently into a scratch folder and checks the result.
#   -Sandbox  keeps shortcuts, the sign-in entry, PATH and the search for older installs inside the scratch
#             folder and a scratch registry key (use this on a machine with a real Noyce install).
#             Without it the test uses the real per-user locations, which is right for a clean CI runner.
# The Apps entry (HKCU Uninstall) is always real: it is the thing under test, and it is removed at the end.
param(
  [Parameter(Mandatory = $true)][string]$Installer,
  [string]$Scratch = (Join-Path $env:TEMP ('noyce-installer-test-' + [Guid]::NewGuid().ToString('N'))),
  [switch]$Sandbox
)
$ErrorActionPreference = 'Stop'
$failures = New-Object System.Collections.Generic.List[string]
function Check([bool]$ok, [string]$what) { if ($ok) { Write-Output "ok   $what" } else { Write-Output "FAIL $what"; $failures.Add($what) } }

$appId = '{6F1D2C1E-5B0A-4C8E-9C1E-3A7D9B2E4F10}_is1'
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$appId"
$dir = Join-Path $Scratch 'Noyce App'
$sandboxDir = Join-Path $Scratch 'sandbox'
if ($Sandbox) {
  $startMenu = Join-Path $sandboxDir 'StartMenu'; $desktop = Join-Path $sandboxDir 'Desktop'
  $runKey = 'HKCU:\Software\NoyceSandbox\Microsoft\Windows\CurrentVersion\Run'; $envKey = 'HKCU:\Software\NoyceSandbox\Environment'
} else {
  $startMenu = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'Microsoft\Windows\Start Menu\Programs'
  $desktop = [Environment]::GetFolderPath('Desktop')
  $runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; $envKey = 'HKCU:\Environment'
}
if (Test-Path $uninstallKey) { throw "Noyce is already installed with this installer on this machine ($uninstallKey). Uninstall it first, or run the test on a clean machine." }
$bin = Join-Path $dir 'resources\bin'
# Start-Process does not quote arguments, and the folder name has a space on purpose.
$common = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/DIR=`"$dir`"")
if ($Sandbox) { $common += "/SANDBOX=`"$sandboxDir`"" }

function Install([string[]]$extra, [string]$log) {
  $p = Start-Process $Installer -ArgumentList ($common + $extra + "/LOG=`"$(Join-Path $Scratch $log)`"") -Wait -PassThru
  return $p.ExitCode
}
function PathEntries { $v = (Get-Item $envKey -ErrorAction SilentlyContinue); if ($v) { @(($v.GetValue('Path', '', 'DoNotExpandEnvironmentNames')) -split ';' | Where-Object { $_ }) } else { @() } }
function RunValue { try { (Get-ItemProperty $runKey -Name Noyce -ErrorAction Stop).Noyce } catch { $null } }
function ShortcutTarget($lnk) { (New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath }
# A shortcut records the long path; $Scratch may use the 8.3 short form (C:\Users\RUNNER~1\... on GitHub's
# runners). Windows PowerShell expands short names of existing paths, so compare the expanded forms.
function SamePath($a, $b) { if (-not $a -or -not $b) { return $false }; [IO.Path]::GetFullPath($a).Equals([IO.Path]::GetFullPath($b), [StringComparison]::OrdinalIgnoreCase) }

New-Item -ItemType Directory -Force $Scratch | Out-Null
$exe = Join-Path $dir 'noyce-desktop.exe'
try {
  # Fresh install with every option.
  Check ((Install @('/TASKS=desktopicon,autostart,addtopath') 'install.log') -eq 0) 'fresh install exits 0'
  Check (Test-Path $exe) 'installed noyce-desktop.exe'
  Check (Test-Path (Join-Path $bin 'noyce.exe')) 'installed the noyce engine'
  $entry = Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue
  Check ($null -ne $entry) 'created the Apps entry'
  if ($entry) {
    Check ($entry.DisplayName -eq 'Noyce') "Apps entry name ($($entry.DisplayName))"
    Check ($entry.Publisher -eq 'Noyce') "Apps entry publisher ($($entry.Publisher))"
    Check ($entry.DisplayVersion -match '^\d+\.\d+\.\d+$') "Apps entry version ($($entry.DisplayVersion))"
    Check ($entry.DisplayIcon -like "$exe*") "Apps entry icon ($($entry.DisplayIcon))"
    Check ($entry.UninstallString -like '*unins000.exe*') 'Apps entry uninstaller'
  }
  Check (SamePath (ShortcutTarget (Join-Path $startMenu 'Noyce.lnk')) $exe) 'Start menu shortcut'
  Check (SamePath (ShortcutTarget (Join-Path $desktop 'Noyce.lnk')) $exe) 'desktop shortcut'
  Check ((RunValue) -eq "`"$exe`" --background") "sign-in entry ($(RunValue))"
  Check ((PathEntries) -contains $bin) 'PATH entry for the noyce command'

  # Reinstall over itself, as a silent update does with no options given: keeps every choice.
  Set-Content (Join-Path $dir 'resources\stale-from-old-version.txt') 'old'
  Check ((Install @() 'reinstall.log') -eq 0) 'reinstall exits 0'
  Check (Test-Path $exe) 'reinstall keeps the app'
  Check (-not (Test-Path (Join-Path $dir 'resources\stale-from-old-version.txt'))) 'reinstall clears files an older version left'
  Check (@(Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' | Where-Object { (Get-ItemProperty $_.PSPath).DisplayName -eq 'Noyce' -and $_.PSChildName -eq $appId }).Count -eq 1) 'still one Apps entry'
  Check ((RunValue) -eq "`"$exe`" --background") 'reinstall keeps the sign-in entry'
  Check (@(PathEntries | Where-Object { $_ -eq $bin }).Count -eq 1) 'reinstall does not duplicate the PATH entry'

  # Uninstall. The uninstaller hands over to a copy in %TEMP%, so wait for its work to finish.
  $uninstaller = Join-Path $dir 'unins000.exe'
  Start-Process $uninstaller -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$(Join-Path $Scratch 'uninstall.log')`"" -Wait | Out-Null
  $deadline = (Get-Date).AddSeconds(120)
  while (((Test-Path $uninstallKey) -or (Test-Path $exe)) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
  Check (-not (Test-Path $uninstallKey)) 'uninstall removes the Apps entry'
  Check (-not (Test-Path $dir)) 'uninstall removes the app folder'
  Check (-not (Test-Path (Join-Path $startMenu 'Noyce.lnk'))) 'uninstall removes the Start menu shortcut'
  Check (-not (Test-Path (Join-Path $desktop 'Noyce.lnk'))) 'uninstall removes the desktop shortcut'
  Check ($null -eq (RunValue)) 'uninstall removes the sign-in entry'
  Check (-not ((PathEntries) -contains $bin)) 'uninstall removes the PATH entry'
  $logs = (Get-ChildItem $Scratch -Filter '*.log' | Get-Content -Raw) -join "`n"
  Check ($logs -notmatch '(?i)\\\.noyce\\|\\\.gnomcode\\') 'never touched ~/.noyce or ~/.gnomcode'
} finally {
  # Whatever happened above, leave no install behind.
  $left = (Get-ItemProperty $uninstallKey -ErrorAction SilentlyContinue).InstallLocation
  if ($left -and (Test-Path (Join-Path $left 'unins000.exe'))) {
    Start-Process (Join-Path $left 'unins000.exe') -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
    $deadline = (Get-Date).AddSeconds(60)
    while ((Test-Path $uninstallKey) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
  }
  Remove-Item -Recurse -Force $uninstallKey -ErrorAction SilentlyContinue
  if ($Sandbox) { Remove-Item -Recurse -Force 'HKCU:\Software\NoyceSandbox' -ErrorAction SilentlyContinue }
  Start-Sleep -Seconds 2
  Remove-Item -Recurse -Force $Scratch -ErrorAction SilentlyContinue
}
if ($failures.Count -gt 0) { Write-Output "$($failures.Count) check(s) failed"; exit 1 }
Write-Output 'All installer checks passed.'
