# SPDX-License-Identifier: GPL-3.0-or-later
"""Configuration (%APPDATA%/Lueur/config.json) : valeurs par defaut, fusion, ecriture atomique."""
import json, os, copy, threading
from . import paths, API_PORT, UDP_PORT, OPENRGB_PORT

PROFILES_DEFAULT = {
    "leger":     {"fps": 20, "step": 8, "smoothing": 0.55, "saturation": 1.6, "depth": 0.14, "gamma": 2.2},
    "equilibre": {"fps": 30, "step": 5, "smoothing": 0.40, "saturation": 2.0, "depth": 0.13, "gamma": 2.2},
    "cine":      {"fps": 60, "step": 3, "smoothing": 0.30, "saturation": 2.4, "depth": 0.12, "gamma": 2.0},
}
PROFILE_KEYS = ("fps", "step", "smoothing", "saturation", "depth", "gamma")

DEFAULT = {
    "api_port": API_PORT,
    "udp_port": UDP_PORT,
    "openrgb": {"host": "127.0.0.1", "port": OPENRGB_PORT, "launch": True},
    "mode": "ambilight",
    "profile": "equilibre",
    "auto_cine": True,
    "profiles": PROFILES_DEFAULT,
    "video_apps": ["chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe",
                   "vlc.exe", "mpc-hc64.exe", "mpc-be64.exe", "potplayermini64.exe", "mpv.exe", "wwahost.exe",
                   "applicationframehost.exe", "stremio.exe", "plex.exe", "kodi.exe", "netflix.exe"],
    "static_color": "ff6b45",
    "brightness": 100,
    "effects_fps": 50,
    "ambilight": {"black_threshold": 10, "white_balance": [1.0, 0.95, 0.85], "auto_black_bars": True,
                  "source": "pc", "tiktok_zone": [0.3418, 0.0, 0.6582, 1.0]},   # tiktok : seule la zone de la video est lue
    "theme": "auto",          # auto (Windows), aybar, light, dark
    "devices": {},
    "notifications": {"enabled": True, "apps": {
        "com.squirrel.Discord.Discord": {"color": "5865f2", "times": 2, "label": "Discord"},
        "com.squirrel.DiscordPtb.DiscordPtb": {"color": "5865f2", "times": 2, "label": "Discord PTB"},
        "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App": {"color": "25d366", "times": 2, "label": "WhatsApp"},
    }},
    "updates": {"auto_check": True},
    "autostart": True,
    "power_off": True,        # eteindre les LED quand le PC s'eteint ou se met en veille
    "favorite_colors": [],
    "wiz": [],                # ampoules WiZ ajoutees : {"mac", "ip", "name"}
}

# reglages d'un appareil (cle = identifiant stable de l'appareil)
DEVICE_DEFAULT = {"name": "", "alias": "", "role": "sync", "color": "ff6b45", "brightness": 100,
                  "max_fps": None, "place": None, "off_with_pc": True,
                  "on": True,                  # interrupteur de l'appareil
                  "hours": None,               # {"from": "20:00", "to": "07:00"} : allume seulement a ces heures
                  "notifs_when_off": True,     # eteint, il s'allume quand meme pour les notifications et les effets
                  "warmth": 0,                 # teinte du blanc : -100 (plus froid) a 100 (plus chaud)
                  "speed": "normal"}           # reactivite a l'ecran : doux, normal ou vif

SPEEDS = {"doux": 0.4, "normal": 1.0, "vif": 3.0}     # puissance appliquee au lissage du profil


def warmth_gain(w):
    """Gain rouge, vert, bleu pour corriger la teinte du blanc d'un appareil (beaucoup de bandes tirent sur le bleu)."""
    t = max(-100, min(100, float(w or 0))) / 100
    if t >= 0: return (1.0, 1 - 0.18 * t, 1 - 0.55 * t)
    return (1 + 0.45 * t, 1 + 0.12 * t, 1.0)


def deep_merge(a, b):
    out = dict(a)
    for k, v in b.items():
        out[k] = deep_merge(a[k], v) if isinstance(v, dict) and isinstance(a.get(k), dict) else v
    return out


class Config:
    def __init__(self, path=None):
        self.path = path or paths.CFG_PATH
        self.lock = threading.RLock()
        self.data = self.load()

    def load(self):
        try:
            with open(self.path, encoding='utf-8') as f:
                raw = json.load(f)
        except FileNotFoundError:
            raw = {}
        except Exception:
            # fichier abime : on le garde de cote et on repart des valeurs par defaut
            try: os.replace(self.path, self.path + '.abime')
            except OSError: pass
            raw = {}
        cfg = deep_merge(copy.deepcopy(DEFAULT), raw)
        for k in list(cfg['profiles']):
            cfg['profiles'][k] = dict(PROFILES_DEFAULT.get(k, {}), **cfg['profiles'][k])
        return cfg

    def save(self):
        with self.lock:
            os.makedirs(os.path.dirname(self.path), exist_ok=True)
            tmp = self.path + '.tmp'
            with open(tmp, 'w', encoding='utf-8') as f:
                json.dump(self.data, f, indent=2, ensure_ascii=False)
            os.replace(tmp, self.path)

    def __getitem__(self, k): return self.data[k]
    def __setitem__(self, k, v): self.data[k] = v
    def get(self, k, d=None): return self.data.get(k, d)

    def device(self, key):
        d = self.data['devices'].get(key)
        return dict(DEVICE_DEFAULT, **(d or {}))

    def set_device(self, key, **kw):
        d = self.data['devices'].setdefault(key, {})
        d.update(kw)
        return dict(DEVICE_DEFAULT, **d)
