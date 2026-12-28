# SPDX-License-Identifier: GPL-3.0-or-later
# Verifie tout : tests, avertissements de Rust, syntaxe de l'interface. A lancer avant chaque commit.
. "$PSScriptRoot\outils.ps1"
cargo test --locked
if ($LASTEXITCODE) { throw 'un test echoue' }
cargo clippy --locked --all-targets -- -D warnings
if ($LASTEXITCODE) { throw 'clippy a trouve quelque chose' }
if (Get-Command node -ErrorAction SilentlyContinue) {
  foreach ($f in Get-ChildItem ui\js\*.js) {
    Get-Content $f.FullName -Raw -Encoding utf8 | node --check --input-type=module
    if ($LASTEXITCODE) { throw "$($f.Name) : erreur de syntaxe" }
  }
}
Write-Host 'Tout est bon.'
