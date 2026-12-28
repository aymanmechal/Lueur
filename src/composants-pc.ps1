$ErrorActionPreference = 'Stop'
$log = '@LOG@'
function L($m) { Add-Content -Path $log -Value ((Get-Date -Format s) + ' ' + $m) }
try {
  if (-not (Get-Service PawnIO -ErrorAction SilentlyContinue)) {
    $f = Join-Path $env:TEMP 'PawnIO_setup.exe'
    Invoke-WebRequest 'https://github.com/namazso/PawnIO.Setup/releases/latest/download/PawnIO_setup.exe' -OutFile $f -UseBasicParsing
    $s = Get-AuthenticodeSignature $f
    if ($s.Status -ne 'Valid' -or $s.SignerCertificate.Subject -notmatch 'namazso') { throw 'signature PawnIO invalide' }
    Start-Process $f -ArgumentList '-install','-silent' -Wait
    L 'PawnIO installe'
  }
  $exe = '@EXE@'
  $a = New-ScheduledTaskAction -Execute $exe -Argument '--server --server-port @PORT@' -WorkingDirectory (Split-Path $exe)
  $p = New-ScheduledTaskPrincipal -UserId '@USER@' -LogonType Interactive -RunLevel Highest
  $st = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0 -MultipleInstances IgnoreNew
  Register-ScheduledTask -TaskName '@TASK@' -Action $a -Principal $p -Settings $st -Force | Out-Null
  Get-Process OpenRGB -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
  Start-Sleep 1
  Start-ScheduledTask -TaskName '@TASK@'
  L 'tache OpenRGB admin creee'
} catch { L ('erreur : ' + $_) }
