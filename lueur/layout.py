# SPDX-License-Identifier: GPL-3.0-or-later
"""Ou sont les LED ?

Tout est exprime dans le repere du bureau Windows (pixels, l'ecran principal commence en 0,0, y vers le bas).
Chaque appareil a un placement :
  - "frame" : bande collee autour d'un ecran, decrite par des segments ([["left",14],["top",26],["right",14]]),
              parcourus dans le sens des aiguilles d'une montre (cw) ou l'inverse (ccw).
  - "spot"  : rectangle pose quelque part (souris, clavier, tour, manette...). Ses LED sont reparties dedans.
  - None    : pas place. L'appareil prend la couleur moyenne de l'ecran principal.
Pour l'ambilight, chaque LED lit le bord d'ecran le plus proche d'elle.
"""
import ctypes, math
from ctypes import wintypes
import numpy as np

SIDES = ('left', 'top', 'right', 'bottom')
SIDE_ID = {s: i for i, s in enumerate(SIDES)}


class Screen:
    def __init__(self, name, x, y, w, h, primary, id=''):
        self.name, self.x, self.y, self.w, self.h, self.primary = name, x, y, w, h, primary
        self.id = id          # identifiant du moniteur : stable, contrairement au nom DISPLAYn

    @property
    def rect(self): return (self.x, self.y, self.x + self.w, self.y + self.h)

    def as_dict(self):
        return {"name": self.name, "label": self.name.replace('\\\\.\\', '').replace('DISPLAY', 'Écran '),
                "x": self.x, "y": self.y, "w": self.w, "h": self.h, "primary": self.primary, "id": self.id}


class _DD(ctypes.Structure):
    _fields_ = [('cb', wintypes.DWORD), ('DeviceName', wintypes.WCHAR * 32), ('DeviceString', wintypes.WCHAR * 128),
                ('StateFlags', wintypes.DWORD), ('DeviceID', wintypes.WCHAR * 128), ('DeviceKey', wintypes.WCHAR * 128)]


def monitor_id(name):
    """Identifiant du moniteur branche sur la sortie `name` (DISPLAY#HKC2496#...), ou ''."""
    dd = _DD(); dd.cb = ctypes.sizeof(_DD)
    if ctypes.windll.user32.EnumDisplayDevicesW(name, 0, ctypes.byref(dd), 1):    # 1 : EDD_GET_DEVICE_INTERFACE_NAME
        return dd.DeviceID
    return ''


def list_screens():
    out = []
    u = ctypes.windll.user32

    class MI(ctypes.Structure):
        _fields_ = [('cbSize', wintypes.DWORD), ('rcMonitor', wintypes.RECT), ('rcWork', wintypes.RECT),
                    ('dwFlags', wintypes.DWORD), ('szDevice', wintypes.WCHAR * 32)]

    CB = ctypes.WINFUNCTYPE(ctypes.c_int, wintypes.HMONITOR, wintypes.HDC, ctypes.POINTER(wintypes.RECT), wintypes.LPARAM)

    def cb(hmon, hdc, rc, lp):
        mi = MI(); mi.cbSize = ctypes.sizeof(MI)
        if u.GetMonitorInfoW(hmon, ctypes.byref(mi)):
            r = mi.rcMonitor
            out.append(Screen(mi.szDevice, r.left, r.top, r.right - r.left, r.bottom - r.top, bool(mi.dwFlags & 1),
                              monitor_id(mi.szDevice)))
        return 1
    try:
        u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    except Exception:
        pass
    u.EnumDisplayMonitors(None, None, CB(cb), 0)
    out.sort(key=lambda s: (not s.primary, s.x, s.y))
    return out


def default_frame(screen_name, n):
    """Repartition par defaut d'une bande de n LED : gauche, haut, droite (en U inverse), proportionnelle 16:9."""
    side = max(1, round(n * 9 / (9 * 2 + 16)))
    top = max(1, n - 2 * side)
    return {"kind": "frame", "screen": screen_name, "segments": [["left", side], ["top", top], ["right", n - side - top]],
            "dir": "cw", "gap": 0}


class Layout:
    """Construit les tableaux par LED (positions, axes d'effets, plan d'echantillonnage) pour tous les appareils."""

    def __init__(self, screens, devices):
        # devices : liste de dict {key, name, type, alias, n, zones:[(count, matrix|None)], place}
        self.screens = screens
        self.primary = next((s for s in screens if s.primary), screens[0] if screens else Screen('none', 0, 0, 1920, 1080, True))
        self.devices = devices
        self.offsets = []
        N = 0
        for d in devices:
            self.offsets.append(N); N += d['n']
        self.n = N
        self.dev = np.zeros(N, np.int32)
        self.local = np.zeros(N, np.float32)
        self.pos = np.zeros((N, 2), np.float32)
        self.side = np.full(N, -1, np.int8)
        self.around = np.zeros(N, np.float32)
        self.placed = np.zeros(N, bool)
        # echantillonnage : ecran, bord (-1 = moyenne de l'ecran), debut et fin le long du bord (0..1)
        self.s_screen = np.zeros(N, np.int32)
        self.s_edge = np.full(N, -1, np.int8)
        self.s_a = np.zeros(N, np.float32)
        self.s_b = np.ones(N, np.float32)
        pi = self.screens.index(self.primary) if self.primary in self.screens else 0
        self.s_screen[:] = pi
        for di, d in enumerate(devices):
            o = self.offsets[di]
            self.dev[o:o + d['n']] = di
            self.local[o:o + d['n']] = np.arange(d['n'])
            pl = d.get('place')
            try:
                if pl and pl.get('kind') == 'frame': self._frame(o, d, pl)
                elif pl and pl.get('kind') == 'spot': self._spot(o, d, pl)
            except Exception:
                pass
            if not self.placed[o:o + d['n']].any():
                self.around[o:o + d['n']] = (np.arange(d['n']) / max(d['n'] - 1, 1))
        self._axes()

    # ---------------- placements ----------------
    def screen_by_name(self, name):
        for i, s in enumerate(self.screens):
            if s.name == name: return i, s
        i = self.screens.index(self.primary) if self.primary in self.screens else 0
        return i, self.primary

    def _frame(self, o, d, pl):
        si, s = self.screen_by_name(pl.get('screen'))
        x0, y0, x1, y1 = s.rect
        gap = float(pl.get('gap', 0)) * max(s.w, s.h) / 1000.0 + max(s.w, s.h) * 0.012
        cw = pl.get('dir', 'cw') != 'ccw'
        segs = pl.get('segments') or []
        k0 = 0; n = d['n']
        for side, cnt in segs:
            cnt = int(cnt)
            if side not in SIDE_ID or cnt <= 0: continue
            for k in range(cnt):
                if k0 >= n: break
                f0, f1 = k / cnt, (k + 1) / cnt
                if not cw: f0, f1 = 1 - f1, 1 - f0
                fm = (f0 + f1) / 2
                # sens horaire : gauche bas->haut, haut gauche->droite, droite haut->bas, bas droite->gauche
                if side == 'left':   p = (x0 - gap, y1 - fm * s.h); t0, t1 = 1 - f1, 1 - f0
                elif side == 'top':  p = (x0 + fm * s.w, y0 - gap); t0, t1 = f0, f1
                elif side == 'right': p = (x1 + gap, y0 + fm * s.h); t0, t1 = f0, f1
                else:                p = (x1 - fm * s.w, y1 + gap); t0, t1 = 1 - f1, 1 - f0
                i = o + k0
                self.pos[i] = p; self.side[i] = SIDE_ID[side]; self.placed[i] = True
                self.s_screen[i] = si; self.s_edge[i] = SIDE_ID[side]; self.s_a[i] = t0; self.s_b[i] = t1
                k0 += 1
        used = max(k0, 1)
        self.around[o:o + used] = np.arange(used) / max(used - 1, 1)

    def _spot(self, o, d, pl):
        x, y = float(pl.get('x', 0)), float(pl.get('y', 0))
        w, h = max(float(pl.get('w', 80)), 1), max(float(pl.get('h', 40)), 1)
        spread = float(pl.get('spread', 0.25))
        n = d['n']
        pts = []
        for cnt, mat in d.get('zones') or [(n, None)]:
            if mat is not None and len(mat) and len(mat[0]):
                H, Wm = len(mat), len(mat[0])
                cells = {}
                for r in range(H):
                    for c in range(Wm):
                        v = mat[r][c]
                        if v is not None and v != 0xFFFFFFFF: cells[v] = ((c + .5) / Wm, (r + .5) / H)
                base = len(pts)
                for j in range(cnt):
                    pts.append(cells.get(j, cells.get(base + j, ((j + .5) / max(cnt, 1), .5))))
            else:
                pts.extend([None] * cnt)
        free = [i for i, p in enumerate(pts) if p is None]
        horiz = w >= h
        for j, i in enumerate(free):
            f = (j + .5) / len(free)
            pts[i] = (f, .5) if horiz else (.5, 1 - f)
        for j in range(min(n, len(pts))):
            fx, fy = pts[j]
            px, py = x + fx * w, y + fy * h
            i = o + j
            self.pos[i] = (px, py); self.placed[i] = True
            si, edge, t = self.nearest_edge(px, py)
            self.s_screen[i] = si; self.s_edge[i] = edge; self.side[i] = edge
            a = min(max(t - spread / 2, 0.0), max(1.0 - spread, 0.0)); self.s_a[i] = a; self.s_b[i] = min(a + spread, 1.0)

    def nearest_edge(self, px, py):
        best = None
        for si, s in enumerate(self.screens):
            x0, y0, x1, y1 = s.rect
            dx = max(x0 - px, 0, px - x1); dy = max(y0 - py, 0, py - y1)
            dist = math.hypot(dx, dy)
            if best is None or dist < best[0]: best = (dist, si, s, dx, dy)
        if best is None: return 0, -1, .5
        _, si, s, dx, dy = best
        x0, y0, x1, y1 = s.rect
        if dx == 0 and dy == 0:   # dedans : bord le plus proche
            dl, dr, dt, db = px - x0, x1 - px, py - y0, y1 - py
            edge = int(np.argmin([dl, dt, dr, db]))
        elif dx >= dy:
            edge = 0 if px < x0 else 2
        else:
            edge = 1 if py < y0 else 3
        if edge in (0, 2): t = (min(max(py, y0), y1) - y0) / s.h
        else: t = (min(max(px, x0), x1) - x0) / s.w
        return si, edge, float(t)

    # ---------------- axes pour les effets ----------------
    def _axes(self):
        N = self.n
        p = self.primary
        xs = [s.x for s in self.screens] + [s.x + s.w for s in self.screens]
        ys = [s.y for s in self.screens] + [s.y + s.h for s in self.screens]
        if self.placed.any():
            xs += list(self.pos[self.placed, 0]); ys += list(self.pos[self.placed, 1])
        bx0, bx1, by0, by1 = min(xs), max(xs), min(ys), max(ys)
        bw, bh = max(bx1 - bx0, 1), max(by1 - by0, 1)
        x = np.where(self.placed, (self.pos[:, 0] - bx0) / bw, 0.5)
        y = np.where(self.placed, 1 - (self.pos[:, 1] - by0) / bh, 0.5)
        # appareils non places, non bandes : position "autour" par l'angle vu du centre de l'ecran principal
        cx, cy = p.x + p.w / 2, p.y + p.h / 2
        ang = (-90 - np.degrees(np.arctan2(-(self.pos[:, 1] - cy), self.pos[:, 0] - cx))) % 360 / 360
        frame_mask = np.zeros(N, bool)
        for di, d in enumerate(self.devices):
            pl = d.get('place')
            if pl and pl.get('kind') == 'frame':
                o = self.offsets[di]; frame_mask[o:o + d['n']] = True
        spot = self.placed & ~frame_mask
        self.around = np.where(spot, ang, self.around).astype(np.float32)
        side = self.side.copy()
        self.axes = {
            "around": self.around,
            "up": (1 - np.abs(2 * self.around - 1)).astype(np.float32),
            "x": x.astype(np.float32), "y": y.astype(np.float32),
            "center": np.abs(x - .5).astype(np.float32) * 2,
        }
        z = lambda i: (side == i).astype(np.float32)
        self.zones = {"all": np.ones(N, np.float32), "left": z(0), "top": z(1), "right": z(2), "bottom": z(3),
                      "sides": np.clip(z(0) + z(2), 0, 1)}

    def axis(self, name, reverse=False):
        a = self.axes.get(str(name))
        if a is None: raise ValueError(f'axe inconnu : {name} (around, up, x, y, center)')
        return 1 - a if reverse else a

    def zone(self, z):
        if isinstance(z, (list, tuple)) and len(z) == 2:
            return ((self.local >= int(z[0])) & (self.local <= int(z[1]))).astype(np.float32)
        if isinstance(z, str) and '+' in z:
            return np.clip(sum(self.zone(p) for p in z.split('+')), 0, 1)
        m = self.zones.get(str(z))
        if m is None: raise ValueError(f'zone inconnue : {z} (all, left, top, right, bottom, sides, [debut, fin])')
        return m

    TYPE_ALIASES = {"bande": "ledstrip", "bandes": "ledstrip", "strip": "ledstrip", "souris": "mouse",
                    "clavier": "keyboard", "manette": "gamepad", "casque": "headset", "tapis": "mousemat",
                    "ram": "dram", "carte-mere": "motherboard", "carte-graphique": "gpu", "ventilateur": "cooler",
                    "boitier": "case", "tour": "case", "lumiere": "light", "enceinte": "speaker"}

    def select(self, sel):
        """Masque des LED d'un ou plusieurs appareils : 'all', type ('souris', 'mouse'...), alias, cle, ou liste."""
        if sel in (None, '', 'all', 'both', 'tout'): return np.ones(self.n, np.float32)
        if isinstance(sel, (list, tuple)):
            return np.clip(sum(self.select(s) for s in sel), 0, 1)
        s = str(sel).strip().lower()
        frames = [i for i, d in enumerate(self.devices) if (d.get('place') or {}).get('kind') == 'frame']
        idx = []
        if s in ('outer', 'exterieure', '0') and frames: idx = [frames[0]]
        elif s in ('inner', 'interieure', '1') and len(frames) > 1: idx = [frames[1]]
        else:
            t = self.TYPE_ALIASES.get(s, s)
            idx = [i for i, d in enumerate(self.devices)
                   if s in (str(d.get('alias', '')).lower(), d['key'].lower(), d['name'].lower()) or d['type'] == t]
        if not idx:
            raise ValueError(f'appareil inconnu : {sel} (all, un type comme souris/clavier/bande/manette, ou un alias)')
        return np.isin(self.dev, idx).astype(np.float32)

    def frame_devices(self):
        return [i for i, d in enumerate(self.devices) if (d.get('place') or {}).get('kind') == 'frame'] or \
               [i for i, d in enumerate(self.devices) if d['type'] == 'ledstrip']
