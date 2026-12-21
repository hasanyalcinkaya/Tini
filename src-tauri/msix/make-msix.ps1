# Builds the Microsoft Store package from the release build of tini.exe.
#
#   pwsh src-tauri/msix/make-msix.ps1 -Version 0.3.5
#
# Writes src-tauri/target/msix/Tini_<version>_x64.msix, for upload to Partner
# Center (the Store signs it), and the unpacked folder next to it, which a
# Windows PC in developer mode can install to try the package:
#   Add-AppxPackage -Register .\layout\AppxManifest.xml
param([Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = "Stop"

$here = $PSScriptRoot
$tauri = Split-Path $here
$out = Join-Path $tauri "target/msix"
$layout = Join-Path $out "layout"

# The newest Windows SDK tools.
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" |
  Sort-Object { [version]($_.Directory.Parent.Name) } | Select-Object -Last 1
if (-not $sdk) { throw "The Windows SDK (makeappx.exe) isn't installed." }
$bin = $sdk.Directory.FullName

Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $layout | Out-Null
Copy-Item (Join-Path $tauri "target/release/tini.exe") $layout
Copy-Item (Join-Path $here "Assets") $layout -Recurse

# The Store wants four-part versions with 0 at the end.
$manifest = (Get-Content (Join-Path $here "AppxManifest.xml") -Raw).Replace("{VERSION}", "$Version.0")
Set-Content (Join-Path $layout "AppxManifest.xml") $manifest -Encoding utf8

# resources.pri lets Windows pick the right icon size for each place.
Push-Location $out
& "$bin\makepri.exe" createconfig /cf priconfig.xml /dq en-US /o
if ($LASTEXITCODE) { throw "makepri createconfig failed" }
# One resources.pri for every scale: drop the split into per-scale files,
# which only resource packs use.
$config = [xml](Get-Content priconfig.xml)
$packaging = $config.SelectSingleNode("//packaging")
if ($packaging) { [void]$packaging.ParentNode.RemoveChild($packaging) }
$config.Save((Join-Path $out "priconfig.xml"))
& "$bin\makepri.exe" new /pr $layout /cf priconfig.xml /mn (Join-Path $layout "AppxManifest.xml") /of (Join-Path $layout "resources.pri") /o
if ($LASTEXITCODE) { throw "makepri new failed" }
Pop-Location

$msix = Join-Path $out "Tini_${Version}_x64.msix"
& "$bin\makeappx.exe" pack /d $layout /p $msix /o
if ($LASTEXITCODE) { throw "makeappx pack failed" }
Write-Host "Made $msix"
