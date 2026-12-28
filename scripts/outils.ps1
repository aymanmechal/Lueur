# SPDX-License-Identifier: GPL-3.0-or-later
# Prepare la compilation : Rust (version « gnu », sans Visual Studio) et les outils que Rust ne fournit pas
# (assembleur, dlltool, windres), pris dans w64devkit et ranges dans .vendor. A charger avec : . scripts/outils.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'

function Get-Verified($url, $file, $sha) {
  if (-not (Test-Path $file)) {
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    [Net.ServicePointManager]::SecurityProtocol = 'Tls12'
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest $url -OutFile $file -UseBasicParsing
  }
  if ((Get-FileHash $file -Algorithm SHA256).Hash -ne $sha) { Remove-Item $file; throw "$file : empreinte differente" }
}

$kit = Join-Path $root '.vendor\w64devkit'
if (-not (Test-Path "$kit\lib\libgcc_eh.a")) {
  $z = Join-Path $root '.vendor\w64devkit.7z.exe'
  Get-Verified 'https://github.com/skeeto/w64devkit/releases/download/v2.12.1/w64devkit-x64-2.12.1.7z.exe' $z '4B83A2D99084CD47A63D7845CFCF6CB21423A2B941EF59F7B17D152D82E3333A'
  Start-Process $z -ArgumentList '-y', "-o`"$root\.vendor`"" -Wait
  # Rust demande libgcc_eh, que w64devkit range deja dans libgcc : une bibliotheque vide suffit
  & "$kit\bin\ar.exe" rcs "$kit\lib\libgcc_eh.a"
}
if ($env:PATH -notlike "*$kit*") { $env:PATH = "$env:PATH;$kit\bin" }
