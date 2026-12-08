# SPDX-License-Identifier: GPL-3.0-or-later
"""Appareils RGB via OpenRGB : lancement du serveur OpenRGB, connexion, envoi des couleurs."""
import os, socket, subprocess, time, logging, glob
import numpy as np
from . import paths

log = logging.getLogger('devices')
TASK_NAME = 'Lueur OpenRGB'
CREATE_NO_WINDOW = 0x08000000
DETACHED = 0x00000008 | 0x00000200

SLOW_TYPES = {'mouse', 'keyboard', 'mousemat', 'headset', 'headset_stand', 'gamepad', 'keypad', 'microphone', 'speaker'}
MID_TYPES = {'motherboard', 'dram', 'gpu', 'cooler', 'case', 'storage'}


def default_fps(t):
    return 20 if t in SLOW_TYPES else 30 if t in MID_TYPES else 60


def port_open(host, port, timeout=0.3):
    try:
        with socket.create_connection((host, port), timeout=timeout): return True
    except OSError:
        return False


def find_openrgb():
    cands = [os.path.join(paths.APP_DIR, 'openrgb', 'OpenRGB.exe'),
             os.path.join(os.environ.get('LOCALAPPDATA', ''), 'Programs', 'OpenRGB', 'OpenRGB.exe'),
             r'C:\Program Files\OpenRGB\OpenRGB.exe']
    for c in cands:
        if os.path.exists(c): return c
    return None


def task_exists():
    r = subprocess.run(['schtasks', '/query', '/tn', TASK_NAME], capture_output=True, creationflags=CREATE_NO_WINDOW)
    return r.returncode == 0


def start_openrgb(cfg):
    o = cfg['openrgb']
    if port_open(o['host'], o['port']): return 'deja lance'
    if not o.get('launch', True): return 'lancement desactive'
    if task_exists():
        subprocess.run(['schtasks', '/run', '/tn', TASK_NAME], capture_output=True, creationflags=CREATE_NO_WINDOW)
        return 'tache admin'
    exe = find_openrgb()
    if not exe: return 'OpenRGB introuvable'
    global LAUNCHED
    LAUNCHED = subprocess.Popen([exe, '--server', '--server-port', str(o['port'])], cwd=os.path.dirname(exe),
                     creationflags=DETACHED | CREATE_NO_WINDOW, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return 'lance'


LAUNCHED = None     # processus OpenRGB lance par Lueur (on peut le redemarrer sans gener personne)


def restart_ours():
    global LAUNCHED
    if LAUNCHED is None or LAUNCHED.poll() is not None: return False
    LAUNCHED.kill(); LAUNCHED.wait(5); LAUNCHED = None
    return True


def stop_openrgb_ours():
    if LAUNCHED is not None and LAUNCHED.poll() is None:
        LAUNCHED.kill(); return
    """Arrete seulement l'OpenRGB livre avec Lueur (pas celui que l'utilisateur aurait lance lui-meme)."""
    exe = find_openrgb()
    if not exe or not exe.lower().startswith(paths.APP_DIR.lower()): return
    subprocess.run(['powershell', '-NoProfile', '-Command',
                    f"Get-Process OpenRGB -ErrorAction SilentlyContinue | ? {{ $_.Path -eq '{exe}' }} | Stop-Process -Force"],
                   capture_output=True, creationflags=CREATE_NO_WINDOW)


class Dev:
    """Un appareil OpenRGB connecte."""

    def __init__(self, od, key):
        self.od = od; self.key = key
        self.name = od.name
        self.type = od.type.name.lower()
        self.vendor = od.metadata.vendor
        self.n = len(od.leds)
        self.zones = []
        for z in od.zones:
            mat = None
            try:
                if z.matrix_map is not None: mat = [list(r) for r in z.matrix_map]
            except Exception:
                pass
            self.zones.append((len(z.leds), mat))
        self.modes = [m.name for m in od.modes]
        self.last = None; self.last_t = 0.0; self.direct = False

    def ensure_direct(self):
        if self.direct: return
        for m in ('Direct', 'Custom'):
            if m in self.modes:
                try: self.od.set_mode(m)
                except Exception as e: log.warning('%s : mode %s refuse (%s)', self.name, m, e)
                break
        self.direct = True

    def send(self, cols, now, max_fps):
        from openrgb.utils import RGBColor
        if self.n == 0: return
        arr = np.clip(cols, 0, 255).astype(np.uint8)
        if self.last is not None:
            if now - self.last_t < 1.0 / max(max_fps, 1): return
            # rien de visible n'a change : on n'envoie rien (sauf un rappel toutes les 2 s)
            if np.abs(arr.astype(np.int16) - self.last).max() < 2 and now - self.last_t < 2.0: return
        self.ensure_direct()
        self.od.set_colors([RGBColor(int(r), int(g), int(b)) for r, g, b in arr], fast=True)
        self.last = arr.astype(np.int16); self.last_t = now


def make_keys(ods):
    seen = {}
    keys = []
    for od in ods:
        s = (od.metadata.serial or '').strip()
        base = f'{od.type.name.lower()}|{od.name}'
        if s:
            keys.append(f'{base}|{s}')
        else:
            k = seen.get(base, 0); seen[base] = k + 1
            keys.append(f'{base}|#{k}')
    return keys


class Bus:
    def __init__(self, cfg):
        self.cfg = cfg
        self.client = None
        self.devs = []
        self.state = 'deconnecte'
        self.last_try = 0.0
        self.count_t = 0.0

    def connect(self):
        from openrgb import OpenRGBClient
        o = self.cfg['openrgb']
        if not port_open(o['host'], o['port']):
            how = start_openrgb(self.cfg)
            self.state = f'demarrage OpenRGB ({how})'
            for _ in range(60):
                if port_open(o['host'], o['port']): break
                time.sleep(0.25)
            else:
                raise ConnectionError('OpenRGB ne repond pas')
        self.client = OpenRGBClient(o['host'], o['port'], 'Lueur')
        ods = list(self.client.devices)
        self.devs = [Dev(od, k) for od, k in zip(ods, make_keys(ods))]
        self.state = 'connecte'
        log.info('OpenRGB : %d appareils (%s)', len(self.devs), ', '.join(d.name for d in self.devs))

    def disconnect(self):
        try:
            if self.client: self.client.disconnect()
        except Exception:
            pass
        self.client = None; self.devs = []
        self.state = 'deconnecte'

    def changed(self):
        """Le nombre d'appareils a-t-il change cote OpenRGB ? (verifie toutes les 5 s)"""
        now = time.time()
        if not self.client or now - self.count_t < 5: return False
        self.count_t = now
        self.client.comms.requestDeviceNum()
        return self.client.device_num != len(self.devs)

    def rescan(self):
        """Cherche les nouveaux appareils. Si c'est Lueur qui a lance OpenRGB, on le redemarre : c'est plus fiable
        (certains pilotes, comme Logitech sans fil, ne revoient pas l'appareil avec une simple recherche)."""
        if restart_ours():
            self.disconnect(); return
        if not self.client: return
        try:
            self.client.comms.send_header(0, 140, 0)   # NET_PACKET_ID_REQUEST_RESCAN_DEVICES (OpenRGB >= 0.9)
        except Exception as e:
            log.warning('rescan : %s', e)
