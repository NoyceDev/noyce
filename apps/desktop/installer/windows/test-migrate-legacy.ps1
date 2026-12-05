# Tests migrate-legacy.ps1 against fake older installs in a scratch folder and a scratch registry key.
# Never touches the real %LOCALAPPDATA%, Start menu, desktop, Run key or PATH.
#   powershell -NoProfile -ExecutionPolicy Bypass -File installer\windows\test-migrate-legacy.ps1 [-Scratch D:\x]
param([string]$Scratch = (Join-Path $env:TEMP ('noyce-migrate-test-' + [Guid]::NewGuid().ToString('N'))))
$ErrorActionPreference = 'Stop'
$script = Join-Path $PSScriptRoot 'migrate-legacy.ps1'
$regRoot = 'HKCU:\Software\NoyceMigrateTest' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$failures = New-Object System.Collections.Generic.List[string]
function Check([bool]$ok, [string]$what) { if ($ok) { Write-Output "ok   $what" } else { Write-Output "FAIL $what"; $failures.Add($what) } }

$local = Join-Path $Scratch 'LocalAppData'
$desktop = Join-Path $Scratch 'Desktop'
$startMenu = Join-Path $Scratch 'StartMenu'
$profileDir = Join-Path $Scratch 'Profile'
$newApp = Join-Path $Scratch 'Programs\Noyce'
$squirrelNoyce = Join-Path $local 'noyce'
$squirrelGnomcode = Join-Path $local 'gnomcode-squirrel-custom'
$native = Join-Path $local 'Gnomcode'
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'

try {
  foreach ($d in $local, $desktop, $startMenu, $profileDir, $newApp, (Join-Path $startMenu 'Gnomcode')) { New-Item -ItemType Directory -Force $d | Out-Null }

  # A sleeper that stands in for running Noyce processes, and a fake Squirrel Update.exe that records its
  # arguments and removes app-* folders the way Squirrel's uninstall does (it cannot delete itself).
  $sleeper = Join-Path $Scratch 'sleeper.exe'
  Set-Content (Join-Path $Scratch 'sleeper.cs') 'class P { static void Main() { System.Threading.Thread.Sleep(300000); } }'
  & $csc /nologo /target:winexe "/out:$sleeper" (Join-Path $Scratch 'sleeper.cs') | Out-Null
  $fakeUpdate = Join-Path $Scratch 'update.exe'
  Set-Content (Join-Path $Scratch 'update.cs') @'
using System.IO;
class P { static void Main(string[] a) {
  string dir = System.AppDomain.CurrentDomain.BaseDirectory;
  File.AppendAllText(Path.Combine(dir, "..", "update-args-" + new DirectoryInfo(dir).Name + ".txt"), string.Join(" ", a) + "\n");
  foreach (string d in Directory.GetDirectories(dir, "app-*")) Directory.Delete(d, true);
} }
'@
  & $csc /nologo "/out:$fakeUpdate" (Join-Path $Scratch 'update.cs') | Out-Null

  # Squirrel Noyce 2.0 test build.
  New-Item -ItemType Directory -Force (Join-Path $squirrelNoyce 'app-2.0.0\resources\bin'), (Join-Path $squirrelNoyce 'packages') | Out-Null
  Copy-Item $fakeUpdate (Join-Path $squirrelNoyce 'Update.exe')
  Copy-Item $sleeper (Join-Path $squirrelNoyce 'app-2.0.0\noyce-desktop.exe')
  Copy-Item $sleeper (Join-Path $squirrelNoyce 'app-2.0.0\resources\bin\noyce.exe')
  Copy-Item $sleeper (Join-Path $squirrelNoyce 'noyce-desktop.exe')
  Set-Content (Join-Path $squirrelNoyce 'app.ico') 'ico'
  # Squirrel Gnomcode in a folder found only through its Uninstall entry.
  New-Item -ItemType Directory -Force (Join-Path $squirrelGnomcode 'app-1.0.0') | Out-Null
  Copy-Item $fakeUpdate (Join-Path $squirrelGnomcode 'Update.exe')
  Copy-Item $sleeper (Join-Path $squirrelGnomcode 'app-1.0.0\gnomcode-desktop.exe')
  # Gnomcode 1.x native install, with a file it did not create.
  New-Item -ItemType Directory -Force (Join-Path $native 'desktop') | Out-Null
  Copy-Item $sleeper (Join-Path $native 'desktop\noyce-desktop.exe')
  Copy-Item $sleeper (Join-Path $native 'noyce.exe')
  foreach ($f in 'Noyce-Uninstall.exe', 'gnomcode.exe', 'noyce-hook.exe', 'noyce.ico', 'run-tray.vbs', 'tray.ps1', 'LICENSE') { Set-Content (Join-Path $native $f) 'x' }
  Set-Content (Join-Path $native 'my-notes.txt') 'keep me'
  # User data that must survive.
  New-Item -ItemType Directory -Force (Join-Path $profileDir '.noyce'), (Join-Path $profileDir '.gnomcode') | Out-Null
  Set-Content (Join-Path $profileDir '.noyce\noyce.db') 'data'
  Set-Content (Join-Path $profileDir '.gnomcode\gnomcode.db') 'data'
  # A copy of Noyce already in the new folder (reinstall), which must be stopped but not removed.
  New-Item -ItemType Directory -Force (Join-Path $newApp 'resources\bin') | Out-Null
  Copy-Item $sleeper (Join-Path $newApp 'resources\bin\noyce.exe')

  # Registry and shortcuts.
  $software = $regRoot
  $uninstall = "$software\Microsoft\Windows\CurrentVersion\Uninstall"
  $run = "$software\Microsoft\Windows\CurrentVersion\Run"
  $envKey = "$software\Environment"
  foreach ($k in "$uninstall\noyce", "$uninstall\gnomcode", "$uninstall\Gnomcode-native", "$uninstall\SomethingElse", $run, $envKey, "$software\Classes\Directory\shell\Gnomcode\command", "$software\Classes\Directory\Background\shell\Gnomcode\command") { New-Item -Force $k | Out-Null }
  Set-ItemProperty "$uninstall\noyce" DisplayName 'Noyce'
  Set-ItemProperty "$uninstall\noyce" UninstallString "`"$squirrelNoyce\Update.exe`" --uninstall"
  Set-ItemProperty "$uninstall\noyce" InstallLocation $squirrelNoyce
  Set-ItemProperty "$uninstall\gnomcode" DisplayName 'Gnomcode'
  Set-ItemProperty "$uninstall\gnomcode" UninstallString "`"$squirrelGnomcode\Update.exe`" --uninstall"
  Set-ItemProperty "$uninstall\Gnomcode-native" DisplayName 'Noyce'
  Set-ItemProperty "$uninstall\Gnomcode-native" UninstallString "`"$native\Noyce-Uninstall.exe`" --uninstall"
  Set-ItemProperty "$uninstall\Gnomcode-native" InstallLocation $native
  Set-ItemProperty "$uninstall\SomethingElse" DisplayName 'Another app'
  Set-ItemProperty "$uninstall\SomethingElse" UninstallString '"C:\Other\Update.exe" --uninstall'
  Set-ItemProperty $run Gnomcode "`"$squirrelNoyce\app-2.0.0\noyce-desktop.exe`" --background"
  Set-ItemProperty $run Noyce "`"$squirrelNoyce\app-2.0.0\noyce-desktop.exe`" --background"
  Set-ItemProperty $run Other '"C:\Other\other.exe"'
  # Explorer menus written with the folder's 8.3 short name where the drive has one, as on GitHub's runners.
  $nativeShort = $native
  try { $nativeShort = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($native).ShortPath } catch {}
  Write-Output "     explorer menus name the 1.x folder as $nativeShort"
  Set-ItemProperty "$software\Classes\Directory\shell\Gnomcode\command" '(default)' "powershell.exe -File `"$nativeShort\open-folder.ps1`" -Folder `"%1`""
  Set-ItemProperty "$software\Classes\Directory\Background\shell\Gnomcode\command" '(default)' "powershell.exe -File `"$nativeShort\open-folder.ps1`" -Folder `"%V`""
  New-ItemProperty $envKey Path -PropertyType ExpandString -Value "%USERPROFILE%\bin;$native;C:\Tools" -Force | Out-Null
  $shell = New-Object -ComObject WScript.Shell
  function New-Shortcut($lnk, $target) { $s = $shell.CreateShortcut($lnk); $s.TargetPath = $target; $s.Save() }
  New-Shortcut (Join-Path $desktop 'Noyce.lnk') "$squirrelNoyce\noyce-desktop.exe"
  New-Shortcut (Join-Path $desktop 'Notepad.lnk') "$env:WINDIR\notepad.exe"
  New-Shortcut (Join-Path $startMenu 'noyce.lnk') "$squirrelNoyce\noyce-desktop.exe"
  New-Shortcut (Join-Path $startMenu 'Gnomcode\Gnomcode.lnk') "$native\desktop\noyce-desktop.exe"
  New-Shortcut (Join-Path $startMenu 'Notepad.lnk') "$env:WINDIR\notepad.exe"

  # Running copies, plus one unrelated process with the same name outside every install.
  $outside = Join-Path $Scratch 'elsewhere'
  New-Item -ItemType Directory -Force $outside | Out-Null
  Copy-Item $sleeper (Join-Path $outside 'noyce.exe')
  $running = @(
    (Start-Process (Join-Path $squirrelNoyce 'app-2.0.0\noyce-desktop.exe') -PassThru),
    (Start-Process (Join-Path $squirrelNoyce 'app-2.0.0\resources\bin\noyce.exe') -PassThru),
    (Start-Process (Join-Path $native 'desktop\noyce-desktop.exe') -PassThru),
    (Start-Process (Join-Path $newApp 'resources\bin\noyce.exe') -PassThru)
  )
  $bystander = Start-Process (Join-Path $outside 'noyce.exe') -PassThru
  $realBefore = @(Get-Process noyce, noyce-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -and -not $_.Path.StartsWith($Scratch, [StringComparison]::OrdinalIgnoreCase) } | ForEach-Object Id)

  $resultFile = Join-Path $Scratch 'result.txt'
  & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $script -InstallDir $newApp -LocalAppData $local -DesktopDir $desktop -StartMenuDir $startMenu -SoftwareKey $software -EnvironmentKey $envKey -ResultFile $resultFile -UninstallTimeoutSeconds 20
  Check ($LASTEXITCODE -eq 0) 'script exits 0'
  $result = @(Get-Content $resultFile)
  Write-Output ($result | ForEach-Object { "     result: $_" })

  Start-Sleep -Milliseconds 500
  foreach ($p in $running) { Check ($null -eq (Get-Process -Id $p.Id -ErrorAction SilentlyContinue)) "stopped running copy $($p.Id)" }
  Check ($null -ne (Get-Process -Id $bystander.Id -ErrorAction SilentlyContinue)) 'left a same-named process outside every install running'
  $realAfter = @(Get-Process noyce, noyce-desktop -ErrorAction SilentlyContinue | Where-Object { $_.Path -and -not $_.Path.StartsWith($Scratch, [StringComparison]::OrdinalIgnoreCase) } | ForEach-Object Id)
  Check ((@($realBefore | Where-Object { $realAfter -notcontains $_ })).Count -eq 0) 'left every real Noyce process on this machine running'

  Check ((Get-Content (Join-Path $local 'update-args-noyce.txt')) -contains '--uninstall -s') 'ran Squirrel uninstall silently for Noyce 2.0'
  Check ((Get-Content (Join-Path $local 'update-args-gnomcode-squirrel-custom.txt')) -contains '--uninstall -s') 'ran Squirrel uninstall for the Gnomcode entry found in the registry'
  Check (-not (Test-Path $squirrelNoyce)) 'removed the Squirrel Noyce folder'
  Check (-not (Test-Path $squirrelGnomcode)) 'removed the Squirrel Gnomcode folder'
  Check (Test-Path (Join-Path $native 'my-notes.txt')) 'kept a file the old installer did not create'
  Check (-not (Test-Path (Join-Path $native 'desktop'))) 'removed the 1.x desktop folder'
  Check (-not (Test-Path (Join-Path $native 'noyce.exe'))) 'removed the 1.x programs'
  Check (-not (Test-Path (Join-Path $native 'Noyce-Uninstall.exe'))) 'removed the 1.x uninstaller'
  Check (Test-Path (Join-Path $newApp 'resources\bin\noyce.exe')) 'kept the files in the new install folder'
  Check ((Get-Content (Join-Path $profileDir '.noyce\noyce.db')) -eq 'data') 'kept ~/.noyce'
  Check ((Get-Content (Join-Path $profileDir '.gnomcode\gnomcode.db')) -eq 'data') 'kept ~/.gnomcode'

  Check ($result -contains 'autostart=1') 'reported that sign-in start was on'
  $runValues = Get-ItemProperty $run
  Check ($null -eq $runValues.Gnomcode) 'removed the Run entry that pointed at the old install'
  Check ($null -eq $runValues.Noyce) 'removed the Noyce Run entry that pointed at the old install'
  Check ($runValues.Other -eq '"C:\Other\other.exe"') 'kept other Run entries'
  Check (-not (Test-Path "$uninstall\noyce")) 'removed the Squirrel Noyce Apps entry'
  Check (-not (Test-Path "$uninstall\gnomcode")) 'removed the Squirrel Gnomcode Apps entry'
  Check (-not (Test-Path "$uninstall\Gnomcode-native")) 'removed the 1.x Apps entry'
  Check (Test-Path "$uninstall\SomethingElse") 'kept another app''s Apps entry'
  Check (-not (Test-Path "$software\Classes\Directory\shell\Gnomcode")) 'removed the 1.x Explorer menu'
  Check (-not (Test-Path "$software\Classes\Directory\Background\shell\Gnomcode")) 'removed the 1.x Explorer background menu'
  $path = (Get-Item $envKey).GetValue('Path', $null, 'DoNotExpandEnvironmentNames')
  Check ($path -eq '%USERPROFILE%\bin;C:\Tools') "removed only the 1.x PATH entry (now: $path)"
  Check ((Get-Item $envKey).GetValueKind('Path') -eq 'ExpandString') 'kept PATH as an expandable string'
  Check (-not (Test-Path (Join-Path $desktop 'Noyce.lnk'))) 'removed the old desktop shortcut'
  Check (Test-Path (Join-Path $desktop 'Notepad.lnk')) 'kept other desktop shortcuts'
  Check (-not (Test-Path (Join-Path $startMenu 'noyce.lnk'))) 'removed the old Start menu shortcut'
  Check (-not (Test-Path (Join-Path $startMenu 'Gnomcode'))) 'removed the old Start menu folder once empty'
  Check (Test-Path (Join-Path $startMenu 'Notepad.lnk')) 'kept other Start menu shortcuts'

  # Running it again finds nothing to do.
  & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $script -InstallDir $newApp -LocalAppData $local -DesktopDir $desktop -StartMenuDir $startMenu -SoftwareKey $software -EnvironmentKey $envKey -ResultFile $resultFile
  Check (@(Get-Content $resultFile | Where-Object { $_ }).Count -eq 0) 'second run finds nothing to remove'
} finally {
  Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($Scratch, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force -ErrorAction SilentlyContinue
  Start-Sleep -Milliseconds 300
  Remove-Item -Recurse -Force $regRoot -ErrorAction SilentlyContinue
  Remove-Item -Recurse -Force $Scratch -ErrorAction SilentlyContinue
}
if ($failures.Count -gt 0) { Write-Output "$($failures.Count) check(s) failed"; exit 1 }
Write-Output 'All migration checks passed.'
