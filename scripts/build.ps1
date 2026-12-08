# SPDX-License-Identifier: GPL-3.0-or-later
# Construit Lueur : exe (PyInstaller), OpenRGB embarque, installateur (Inno Setup), SHA256SUMS.
# Usage : powershell -File scripts/build.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$v = (Select-String -Path lueur\__init__.py -Pattern 'VERSION\s*=\s*["'']([^"'']+)').Matches[0].Groups[1].Value
Write-Host "Lueur $v"

# fichier de version Windows (proprietes de l'exe)
$n = $v.Split('.') + @('0','0','0')
@"
VSVersionInfo(ffi=FixedFileInfo(filevers=($($n[0]),$($n[1]),$($n[2]),0), prodvers=($($n[0]),$($n[1]),$($n[2]),0)),
 kids=[StringFileInfo([StringTable('040C04B0', [StringStruct('CompanyName','Ayman'), StringStruct('FileDescription','Lueur'),
 StringStruct('FileVersion','$v'), StringStruct('ProductName','Lueur'), StringStruct('ProductVersion','$v'),
 StringStruct('LegalCopyright','GPL-3.0-or-later'), StringStruct('OriginalFilename','Lueur.exe')])]),
 VarFileInfo([VarStruct('Translation', [1036, 1200])])])
"@ | Set-Content installer\version.txt -Encoding utf8

# OpenRGB 1.1 (livre tel quel, empreinte verifiee)
$orgbSha = '63291726C6FC84EB479EF2EE752E97E1187F6CE9C49FD27EEE40DED588A8172A'
$orgbZip = Join-Path $root '.vendor\OpenRGB_1.1_Windows_64_8e16de2.zip'
if (-not (Test-Path $orgbZip)) {
  New-Item -ItemType Directory -Force .vendor | Out-Null
  if ($env:OPENRGB_ZIP) { Copy-Item $env:OPENRGB_ZIP $orgbZip }
  else { Invoke-WebRequest 'https://codeberg.org/OpenRGB/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.zip' -OutFile $orgbZip -UseBasicParsing }
}
if ((Get-FileHash $orgbZip -Algorithm SHA256).Hash -ne $orgbSha) { Remove-Item $orgbZip; throw 'OpenRGB : empreinte differente' }

$py = if ($env:PYTHON) { $env:PYTHON } else { 'python' }
& $py -m PyInstaller lueur.spec --noconfirm --clean --log-level WARN
if ($LASTEXITCODE) { throw 'PyInstaller a echoue' }

$dst = 'dist\Lueur\openrgb'
Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
$tmp = Join-Path $env:TEMP 'lueur_orgb'; Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive $orgbZip $tmp
$inner = (Get-ChildItem $tmp -Recurse -Filter OpenRGB.exe | Select-Object -First 1).DirectoryName
Copy-Item $inner $dst -Recurse
Remove-Item $tmp -Recurse -Force

# installateur
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup introuvable (winget install JRSoftware.InnoSetup)' }
& $iscc /Q "/DAppVersion=$v" installer\lueur.iss
if ($LASTEXITCODE) { throw 'Inno Setup a echoue' }

$setup = "dist\Lueur-Setup-$v.exe"
$h = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
"$h  Lueur-Setup-$v.exe" | Set-Content dist\SHA256SUMS.txt -Encoding ascii
Write-Host "OK : $setup  ($([math]::Round((Get-Item $setup).Length/1MB,1)) Mo)  sha256 $h"
