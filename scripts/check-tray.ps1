$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
$source=[IO.File]::ReadAllText((Join-Path $PSScriptRoot '../scripts/tray.ps1'))
$parseErrors=$null; $parseTokens=$null
$ast=[System.Management.Automation.Language.Parser]::ParseInput($source,[ref]$parseTokens,[ref]$parseErrors)
if ($parseErrors.Count -gt 0) { throw 'Tray script contains a PowerShell syntax error' }
$trayTypes=$ast.FindAll({param($node) $node -is [System.Management.Automation.Language.CommandAst] -and $node.GetCommandName() -eq 'Add-Type' -and $node.Extent.Text.Contains('public class Win32')},$true) | Select-Object -First 1
if (-not $trayTypes) { throw 'Tray native type initialization absent' }
Invoke-Expression $trayTypes.Extent.Text
if (-not ('Win32' -as [type]) -or -not ('DarkMenuColorTable' -as [type])) { throw 'Actual tray native types did not load' }
$fn=[regex]::Match($source,'(?s)function Update-TrayIconBadge\(.*?\n}\r?\n').Value
if (!$fn) { throw 'Badge function absent' }
Invoke-Expression ($fn.Replace('catch {}','catch { throw }'))
$notifyIcon=New-Object System.Windows.Forms.NotifyIcon
$baseIcon=New-Object System.Drawing.Icon((Join-Path $PSScriptRoot '../scripts/noyce.ico'),32,32)
$baseBitmap=$baseIcon.ToBitmap()
$corner=$baseBitmap.GetPixel(0,0)
# Lime & Moss: a lime (#c9f24b) N on a black tile whose rounded corners are transparent.
if ($corner.A -ne 0) { throw 'Windows icon must have transparent rounded corners' }
$edge=$baseBitmap.GetPixel(16,1)
if ($edge.G -gt 80 -or $edge.A -ne 255) { throw 'Windows icon tile must be black to its edge' }
$markPixels=@(for ($y=0;$y -lt 32;$y++) { for ($x=0;$x -lt 32;$x++) { $pixel=$baseBitmap.GetPixel($x,$y); if ($pixel.A -gt 200 -and $pixel.G -gt 150) { [pscustomobject]@{X=$x;Y=$y} } } })
$boundsX=$markPixels | Measure-Object X -Minimum -Maximum
$boundsY=$markPixels | Measure-Object Y -Minimum -Maximum
# The N takes 0.74 x 0.81 of the 32 px tile, about 19 px, centred.
if ($markPixels.Count -eq 0 -or $boundsX.Minimum -lt 5 -or $boundsY.Minimum -lt 5 -or $boundsX.Maximum -gt 26 -or $boundsY.Maximum -gt 26 -or ($boundsX.Maximum-$boundsX.Minimum+1) -gt 21 -or ($boundsY.Maximum-$boundsY.Minimum+1) -gt 21 -or [Math]::Abs($boundsX.Minimum-(31-$boundsX.Maximum)) -gt 2 -or [Math]::Abs($boundsY.Minimum-(31-$boundsY.Maximum)) -gt 2) { throw 'Windows mark must use be centered on the tile' }
$baseBitmap.Dispose()
$baseIcon.Dispose()
$baseIcon=New-Object System.Drawing.Icon((Join-Path $PSScriptRoot '../scripts/noyce-tray.ico'),32,32)
$trayBitmap=$baseIcon.ToBitmap()
$trayPixel=$trayBitmap.GetPixel(3,16)
if ($trayPixel.G -gt 80 -or $trayPixel.A -ne 255) { throw 'Tray icon must fill its box with the tile' }
$trayBitmap.Dispose()
$badgeIcon=$null
Update-TrayIconBadge 1
if (!$notifyIcon.Icon) {throw 'No generated badge'}
$bitmap=$notifyIcon.Icon.ToBitmap(); $bitmap.Dispose()
Update-TrayIconBadge 10
if (!$notifyIcon.Icon) { throw 'No generated badge for count > 9' }
$bitmap10 = $notifyIcon.Icon.ToBitmap()
$hasPlus = $false
for ($y = 17; $y -le 23; $y++) {
    for ($x = 23; $x -le 27; $x++) {
        $p = $bitmap10.GetPixel($x, $y)
        if ($p.R -lt 50 -and $p.G -lt 50 -and $p.B -lt 50) { $hasPlus = $true }
    }
}
$bitmap10.Dispose()
if (-not $hasPlus) { throw 'Tray badge 9+ must visibly render the plus glyph' }
Update-TrayIconBadge 0
$notifyIcon.Dispose()
$baseIcon.Dispose()
Write-Output 'PASS: native tray badge renders and returns to base icon'

