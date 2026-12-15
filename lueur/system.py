# SPDX-License-Identifier: GPL-3.0-or-later
"""Integration Windows : lancement au demarrage, composants du PC (droits admin), lancement des processus."""
import json, os, sys, subprocess, tempfile, threading, time, ctypes, winreg, logging
from . import paths

log = logging.getLogger('system')
RUN_KEY = r'Software\Microsoft\Windows\CurrentVersion\Run'
DETACHED = 0x00000008 | 0x00000200


def self_cmd(*args):
    """Commande pour relancer Lueur (exe installe, ou python en developpement)."""
    if paths.FROZEN:
        return [sys.executable, *args]
    pyw = os.path.join(os.path.dirname(sys.executable), 'pythonw.exe')
    return [pyw if os.path.exists(pyw) else sys.executable, os.path.join(paths.RES, 'lueur_main.pyw'), *args]


def spawn(*args):
    subprocess.Popen(self_cmd(*args), cwd=paths.APP_DIR, creationflags=DETACHED, close_fds=True)


def set_autostart(on):
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as k:
        if on:
            winreg.SetValueEx(k, 'Lueur', 0, winreg.REG_SZ, subprocess.list2cmdline(self_cmd('--background')))
        else:
            try: winreg.DeleteValue(k, 'Lueur')
            except FileNotFoundError: pass


def autostart_enabled():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as k:
            winreg.QueryValueEx(k, 'Lueur'); return True
    except OSError:
        return False


def autostart_ok():
    """L'entree de demarrage existe et, pour la version installee, pointe bien vers cet exe.
    (La version de dev ne prend jamais la place de la version installee.)"""
    if not paths.FROZEN: return autostart_enabled()
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as k:
            return winreg.QueryValueEx(k, 'Lueur')[0] == subprocess.list2cmdline(self_cmd('--background'))
    except OSError:
        return False


def windows_light(key='AppsUseLightTheme'):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r'Software\Microsoft\Windows\CurrentVersion\Themes\Personalize') as k:
            return winreg.QueryValueEx(k, key)[0] == 1
    except OSError:
        return True


def aybar_light():
    """Mode clair / sombre d'AyBar, d'apres ses reglages. None si AyBar n'est pas installe.
    « Soleil » sans calcul de position : on prend ses heures de jour et de nuit."""
    try:
        with open(os.path.join(os.environ.get('APPDATA', ''), 'AyBar', 'config.json'), encoding='utf-8') as f:
            c = json.load(f)
    except (OSError, ValueError):
        return None
    mode = c.get('mode', 'auto')
    if mode in ('light', 'dark'): return mode == 'light'
    if mode in ('hours', 'sun'):
        try:
            mins = lambda s: int(s[:2]) * 60 + int(s[3:5])
            day, night = mins(c.get('dayStart', '07:00')), mins(c.get('nightStart', '20:00'))
        except (TypeError, ValueError):
            day, night = 420, 1200
        t = time.localtime(); now = t.tm_hour * 60 + t.tm_min
        return day <= now < night if day <= night else not (night <= now < day)
    return windows_light('SystemUsesLightTheme')      # Auto d'AyBar : le mode systeme de Windows


def color_scheme(choice):
    """'light' ou 'dark' pour l'interface : choix fixe, comme Windows (auto) ou comme AyBar."""
    if choice in ('light', 'dark'): return choice
    light = aybar_light() if choice == 'aybar' else None
    if light is None: light = windows_light()
    return 'light' if light else 'dark'


PC_SCRIPT = r"""
$ErrorActionPreference = 'Stop'
$log = '{log}'
function L($m) {{ Add-Content -Path $log -Value ((Get-Date -Format s) + ' ' + $m) }}
try {{
  if (-not (Get-Service PawnIO -ErrorAction SilentlyContinue)) {{
    $f = Join-Path $env:TEMP 'PawnIO_setup.exe'
    Invoke-WebRequest 'https://github.com/namazso/PawnIO.Setup/releases/latest/download/PawnIO_setup.exe' -OutFile $f -UseBasicParsing
    $s = Get-AuthenticodeSignature $f
    if ($s.Status -ne 'Valid' -or $s.SignerCertificate.Subject -notmatch 'namazso') {{ throw 'signature PawnIO invalide' }}
    Start-Process $f -ArgumentList '-install','-silent' -Wait
    L 'PawnIO installe'
  }}
  $exe = '{exe}'
  $a = New-ScheduledTaskAction -Execute $exe -Argument '--server --server-port {port}' -WorkingDirectory (Split-Path $exe)
  $p = New-ScheduledTaskPrincipal -UserId '{user}' -LogonType Interactive -RunLevel Highest
  $st = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0 -MultipleInstances IgnoreNew
  Register-ScheduledTask -TaskName '{task}' -Action $a -Principal $p -Settings $st -Force | Out-Null
  Get-Process OpenRGB -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq $exe }} | Stop-Process -Force
  Start-Sleep 1
  Start-ScheduledTask -TaskName '{task}'
  L 'tache OpenRGB admin creee'
}} catch {{ L ('erreur : ' + $_) }}
"""


def enable_pc_components():
    """Active la detection carte mere / RAM / carte graphique : pilote PawnIO + OpenRGB en admin (une fenetre UAC)."""
    from .devices import find_openrgb, TASK_NAME
    from . import OPENRGB_PORT
    exe = find_openrgb()
    if not exe: raise ValueError('OpenRGB introuvable')
    user = os.environ.get('USERDOMAIN', '') + '\\' + os.environ.get('USERNAME', '')
    ps1 = os.path.join(tempfile.gettempdir(), 'lueur_pc.ps1')
    with open(ps1, 'w', encoding='utf-8-sig') as f:
        f.write(PC_SCRIPT.format(log=os.path.join(paths.DATA, 'pc-components.log').replace("'", "''"),
                                 exe=exe.replace("'", "''"), port=OPENRGB_PORT, user=user.replace("'", "''"), task=TASK_NAME))
    r = ctypes.windll.shell32.ShellExecuteW(None, 'runas', 'powershell.exe',
                                            f'-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File "{ps1}"', None, 0)
    return r > 32


# logiciels RGB qui pilotent les memes LED : ils se battent avec Lueur (scintillement, LED qui ne suivent pas)
RIVALS = {"icue.exe": "iCUE", "razer synapse 3.exe": "Razer Synapse", "razer synapse service.exe": "Razer Synapse",
          "armourycrate.exe": "Armoury Crate", "lightingservice.exe": "Armoury Crate (Aura)", "mysticlight.exe": "Mystic Light",
          "signalrgb.exe": "SignalRGB", "govee desktop.exe": "Govee Desktop", "lghub.exe": "G HUB",
          "nzxt cam.exe": "NZXT CAM", "rgbfusion.exe": "RGB Fusion", "polychrome rgb.exe": "Polychrome RGB",
          "steelseriesgg.exe": "SteelSeries GG", "dsx.exe": "DSX", "ds4windows.exe": "DS4Windows"}
_rivals = {"t": 0.0, "names": []}


def _scan_rivals():
    try:
        out = subprocess.run(['tasklist', '/fo', 'csv', '/nh'], capture_output=True, text=True, timeout=10,
                             creationflags=0x08000000).stdout.lower()
        _rivals["names"] = sorted({v for k, v in RIVALS.items() if f'"{k}"' in out})
    except (OSError, subprocess.SubprocessError):
        pass


def rival_apps():
    """Logiciels RGB concurrents lances. La liste est mise a jour en fond toutes les 60 s (tasklist prend
    environ 100 ms : le moteur ne doit pas l'attendre)."""
    if time.time() - _rivals["t"] >= 60:
        _rivals["t"] = time.time()
        threading.Thread(target=_scan_rivals, daemon=True).start()
    return _rivals["names"]
