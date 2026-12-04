$ErrorActionPreference = 'Stop'
$InstallDir = Join-Path $env:LOCALAPPDATA 'Gnomcode'  # install folder keeps its Gnomcode-era name (see docs/noyce-cutover.md)
Write-Host "Installing fresh Noyce to $InstallDir..."

if (Test-Path $InstallDir) {
    Remove-Item -Path $InstallDir -Recurse -Force
}
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null

Copy-Item "target/release/noyce.exe" (Join-Path $InstallDir "noyce.exe") -Force
Copy-Item "target/release/noyce-hook.exe" (Join-Path $InstallDir "noyce-hook.exe") -Force
Copy-Item "web/public/downloads/Noyce-Setup.exe" (Join-Path $InstallDir "Noyce-Uninstall.exe") -Force
Copy-Item "LICENSE" (Join-Path $InstallDir "LICENSE") -Force
Copy-Item "web/public/downloads/THIRD_PARTY_NOTICES.html" (Join-Path $InstallDir "THIRD_PARTY_NOTICES.html") -Force

foreach ($file in @('tray.ps1', 'noyce.ico', 'noyce-tray.ico', 'run-tray.vbs', 'open-console.vbs', 'open-dashboard.vbs', 'open-folder.ps1')) {
    Copy-Item (Join-Path "scripts" $file) (Join-Path $InstallDir $file) -Force
}

$DesktopDest = Join-Path $InstallDir "desktop"
New-Item -ItemType Directory -Path $DesktopDest -Force | Out-Null
Copy-Item "apps/desktop/out/Noyce-win32-x64/*" $DesktopDest -Recurse -Force

# Register AppUserModelId
$AppModelKey = "HKCU:\Software\Classes\AppUserModelId\app.gnomcode.desktop"
if (-not (Test-Path $AppModelKey)) { New-Item -Path $AppModelKey -Force | Out-Null }
Set-ItemProperty -Path $AppModelKey -Name "DisplayName" -Value "Noyce"
Set-ItemProperty -Path $AppModelKey -Name "IconUri" -Value (Join-Path $InstallDir "noyce.ico")

# Register Uninstall entry
$UninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Noyce"
if (-not (Test-Path $UninstallKey)) { New-Item -Path $UninstallKey -Force | Out-Null }
Set-ItemProperty -Path $UninstallKey -Name "DisplayName" -Value "noyce"
Set-ItemProperty -Path $UninstallKey -Name "DisplayVersion" -Value "1.0.0"
Set-ItemProperty -Path $UninstallKey -Name "Publisher" -Value "noyce"
Set-ItemProperty -Path $UninstallKey -Name "DisplayIcon" -Value ((Join-Path $InstallDir "noyce.ico") + ",0")
Set-ItemProperty -Path $UninstallKey -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $UninstallKey -Name "UninstallString" -Value ('"' + (Join-Path $InstallDir "Noyce-Uninstall.exe") + '" --uninstall')
Set-ItemProperty -Path $UninstallKey -Name "QuietUninstallString" -Value ('"' + (Join-Path $InstallDir "Noyce-Uninstall.exe") + '" --uninstall --quiet')
Set-ItemProperty -Path $UninstallKey -Name "EstimatedSize" -Value 16500 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name "NoRepair" -Value 1 -Type DWord
Set-ItemProperty -Path $UninstallKey -Name "URLInfoAbout" -Value "https://noyce.dev"
Set-ItemProperty -Path $UninstallKey -Name "HelpLink" -Value "https://noyce.dev/docs"

# Create Shortcuts
$WshShell = New-Object -ComObject WScript.Shell
$Ico = Join-Path $InstallDir "noyce.ico"
$DesktopExe = Join-Path $InstallDir "desktop\noyce-desktop.exe"

$DesktopDir = [Environment]::GetFolderPath('DesktopDirectory')
$DesktopLnk = Join-Path $DesktopDir "noyce.lnk"
$Shortcut = $WshShell.CreateShortcut($DesktopLnk)
$Shortcut.TargetPath = $DesktopExe
$Shortcut.IconLocation = "$Ico,0"
$Shortcut.Description = "noyce"
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Save()

$StartMenuDir = Join-Path ([Environment]::GetFolderPath('ApplicationData')) 'Microsoft\Windows\Start Menu\Programs'
$StartLnk = Join-Path $StartMenuDir "noyce.lnk"
$Shortcut = $WshShell.CreateShortcut($StartLnk)
$Shortcut.TargetPath = $DesktopExe
$Shortcut.IconLocation = "$Ico,0"
$Shortcut.Description = "noyce"
$Shortcut.WorkingDirectory = $InstallDir
$Shortcut.Save()

# User PATH
$CurPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($CurPath -notlike "*$InstallDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$CurPath;$InstallDir", "User")
}

# Preserve existing Run autostart entry if enabled, updating its target to the desktop app
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
if ((Test-Path $RunKey) -and ($null -ne (Get-ItemProperty -Path $RunKey -Name "Noyce" -ErrorAction SilentlyContinue).Noyce)) {
    Set-ItemProperty -Path $RunKey -Name "Noyce" -Value "`"$DesktopExe`" --background"
}

Write-Host "Noyce v1.0.0 installed successfully to $InstallDir!"
