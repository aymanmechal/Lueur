# SPDX-License-Identifier: GPL-3.0-or-later
# Construit Lueur : exe (Rust), OpenRGB livre, installateur (Inno Setup), SHA256SUMS.
# Usage : powershell -File scripts/build.ps1
. "$PSScriptRoot\outils.ps1"
$v = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)').Matches[0].Groups[1].Value
Write-Host "Lueur $v"

cargo build --release --locked
if ($LASTEXITCODE) { throw 'la compilation a echoue' }

# OpenRGB 1.1, livre tel quel
$orgb = Join-Path $root '.vendor\OpenRGB_1.1_Windows_64_8e16de2.zip'
Get-Verified 'https://codeberg.org/OpenRGB/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.zip' $orgb '63291726C6FC84EB479EF2EE752E97E1187F6CE9C49FD27EEE40DED588A8172A'

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
$dst = 'dist\Lueur'
Remove-Item $dst -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dst | Out-Null
$loader = Get-ChildItem "$target\release\build" -Recurse -Filter WebView2Loader.dll | Where-Object { $_.Directory.Name -eq 'x64' } | Select-Object -First 1
if (-not $loader) { throw 'WebView2Loader.dll introuvable' }
Copy-Item "$target\release\Lueur.exe", $loader.FullName, LICENSE, NOTICE.md $dst
$tmp = Join-Path $env:TEMP 'lueur_orgb'
Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive $orgb $tmp
Copy-Item (Get-ChildItem $tmp -Recurse -Filter OpenRGB.exe | Select-Object -First 1).DirectoryName "$dst\openrgb" -Recurse
Remove-Item $tmp -Recurse -Force

$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "$env:USERPROFILE\AppData\Local\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($env:ISCC) { $iscc = $env:ISCC }
if (-not $iscc) { throw 'Inno Setup introuvable (winget install JRSoftware.InnoSetup)' }
& $iscc /Q "/DAppVersion=$v" installer\lueur.iss
if ($LASTEXITCODE) { throw 'Inno Setup a echoue' }

$setup = "dist\Lueur-Setup-$v.exe"
$h = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLower()
"$h  Lueur-Setup-$v.exe" | Set-Content dist\SHA256SUMS.txt -Encoding ascii
Write-Host "OK : $setup  ($([math]::Round((Get-Item $setup).Length/1MB,1)) Mo)  sha256 $h"
