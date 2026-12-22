# SPDX-License-Identifier: GPL-3.0-or-later
"""Effets decrits en JSON (voir docs/API-LEDS.md). Un effet = des etapes, chaque etape = des calques."""
import json, math, os, re, time
import numpy as np
from . import paths

NAMED = {"rouge": "ff0000", "bleu": "0050ff", "vert": "00ff40", "jaune": "ffd000", "orange": "ff6a00",
         "violet": "9b30ff", "rose": "ff2a8a", "blanc": "ffffff", "cyan": "00e5ff", "or": "ffb000", "noir": "000000",
         "red": "ff0000", "blue": "0050ff", "green": "00ff40", "yellow": "ffd000", "purple": "9b30ff",
         "pink": "ff2a8a", "white": "ffffff", "gold": "ffb000", "black": "000000"}


def parse_color(v):
    if isinstance(v, (list, tuple)) and len(v) == 3:
        return np.array(v, np.float32)
    h = str(v or '').strip().lower()
    h = NAMED.get(h, h).lstrip('#')
    if len(h) == 3: h = ''.join(c * 2 for c in h)
    if not re.fullmatch(r'[0-9a-f]{6}', h):
        raise ValueError(f'couleur invalide : {v!r} (attendu "#ff6a00" ou un nom)')
    return np.array([int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16)], dtype=np.float32)


def to_hex(c):
    c = np.clip(np.asarray(c), 0, 255).astype(int)
    return '%02x%02x%02x' % tuple(c)


def clamp01(x): return np.clip(x, 0.0, 1.0)


EASE = {'linear': lambda u: u, 'in': lambda u: u * u, 'out': lambda u: 1 - (1 - u) ** 2,
        'inout': lambda u: u * u * (3 - 2 * u)}
LAYER_TYPES = ('solid', 'pulse', 'charge', 'fade', 'strobe', 'wave', 'chase', 'gradient', 'rainbow',
               'sparkle', 'fill', 'fire')
DEFAULT_AXIS = {'wave': 'around', 'chase': 'around', 'gradient': 'around', 'rainbow': 'around', 'fill': 'up', 'fire': 'up'}


def subst(o, v):
    if isinstance(o, str) and o.startswith('$') and o[1:] in v: return v[o[1:]]
    if isinstance(o, list): return [subst(x, v) for x in o]
    if isinstance(o, dict): return {k: subst(x, v) for k, x in o.items()}
    return o


def hsv_rgb(h):
    h = (h % 1.0) * 6; i = np.floor(h).astype(int) % 6; f = h - np.floor(h)
    q, t = 1 - f, f
    r = np.choose(i, [1, q, 0, 0, t, 1]); g = np.choose(i, [t, 1, 1, q, 0, 0]); b = np.choose(i, [0, 0, t, 1, 1, q])
    return np.stack([r, g, b], 1).astype(np.float32) * 255


def interp_colors(cols, q, wrap):
    cols = np.array(cols, np.float32); k = len(cols)
    if k == 1: return np.tile(cols[0], (len(q), 1))
    if wrap:
        pos = (q % 1.0) * k; i0 = np.floor(pos).astype(int) % k; i1 = (i0 + 1) % k
        f = (pos - np.floor(pos))[:, None]
    else:
        pos = clamp01(q) * (k - 1); i0 = np.clip(np.floor(pos).astype(int), 0, k - 2); i1 = i0 + 1
        f = (pos - i0)[:, None]
    return cols[i0] * (1 - f) + cols[i1] * f


class Layer:
    def __init__(self, s, lay):
        self.p = s
        self.type = s.get('type', 'solid')
        if self.type not in LAYER_TYPES:
            raise ValueError(f'type de calque inconnu : {self.type} ({", ".join(LAYER_TYPES)})')
        cols = s.get('colors') or [s.get('color', 'ffffff')]
        if self.type == 'fire' and 'colors' not in s and 'color' not in s:
            cols = ['ff1a00', 'ff6a00', 'ffc000']
        self.colors = [parse_color(c) for c in cols]
        sel = s.get('device', s.get('devices', s.get('strip', 'all')))
        self.mask = lay.zone(s.get('zone', 'all')) * lay.select(sel)
        self.opacity = float(s.get('opacity', 1.0))
        self.blend = s.get('blend', 'normal')
        if self.blend not in ('normal', 'add', 'multiply'): raise ValueError('blend : normal, add ou multiply')
        self.ax = lay.axis(s.get('axis', DEFAULT_AXIS.get(self.type, 'around')), bool(s.get('reverse', False)))
        self.ease = EASE.get(s.get('ease', 'linear'), EASE['linear'])
        self.n = lay.n
        self.seed = int(s.get('seed', np.random.randint(1 << 30)))

    def f(self, k, d): return float(self.p.get(k, d))

    def shape(self, tl, d):
        n, ty, P = self.n, self.type, self.f
        dur = P('duration', d * 1000) / 1000.0
        u = float(clamp01(tl / dur)) if dur > 0 else 1.0
        C = np.tile(self.colors[0], (n, 1)); M = np.ones(n, np.float32)
        if ty == 'pulse':
            per = max(P('period', 1000), 50) / 1000; lo = P('min', 0.15)
            M *= lo + (1 - lo) * (0.5 - 0.5 * math.cos(2 * math.pi * tl / per))
            if len(self.colors) > 1:
                ph = (tl / per) % 1; C = np.tile(interp_colors(self.colors, np.array([ph]), True)[0], (n, 1))
        elif ty == 'charge':
            lvl = P('from', 0.05) + (P('to', 1.0) - P('from', 0.05)) * self.ease(u)
            M *= lvl * (1 - P('flicker', 0.15) * np.random.random(n).astype(np.float32))
        elif ty == 'fade':
            M *= P('from', 1.0) + (P('to', 0.0) - P('from', 1.0)) * self.ease(u)
        elif ty == 'strobe':
            per = max(P('period', 120), 20) / 1000
            M *= 1.0 if int(tl / per) % 2 == 0 else P('min', 0.0)
        elif ty == 'wave':
            w = max(P('width', 0.25), 0.01)
            pos = ((tl * P('speed', 1.0)) % 1.0) * (1 + 2 * w) - w
            M = clamp01(1 - np.abs(self.ax - pos) / w) ** P('sharpness', 1.0)
            if len(self.colors) > 1:
                C = self.colors[1] + (self.colors[0] - self.colors[1]) * M[:, None]; M = np.ones(n, np.float32)
        elif ty == 'chase':
            sp = P('speed', 0.5); cnt = max(int(P('count', 1)), 1); tail = max(P('tail', 0.15), 0.01)
            M = np.zeros(n, np.float32)
            for c in range(cnt):
                dd = ((tl * sp + c / cnt) % 1.0 - self.ax) % 1.0
                M = np.maximum(M, np.where(dd < tail, 1 - dd / tail, 0))
        elif ty == 'gradient':
            C = interp_colors(self.colors, self.ax * P('spread', 1.0) + tl * P('speed', 0.0), bool(self.p.get('wrap', True)))
        elif ty == 'rainbow':
            C = hsv_rgb(self.ax * P('spread', 1.0) + tl * P('speed', 0.2))
        elif ty == 'sparkle':
            rate = max(P('rate', 12), 1); k = int(tl * rate); frac = tl * rate - k
            M = (np.random.default_rng(self.seed + k).random(n) < P('density', 0.15)).astype(np.float32) * (1 - frac)
            if len(self.colors) > 1:
                C = np.array(self.colors, np.float32)[np.random.default_rng(self.seed + k + 7).integers(0, len(self.colors), n)]
        elif ty == 'fill':
            lvl = P('from', 0.0) + (P('to', 1.0) - P('from', 0.0)) * self.ease(u)
            soft = max(P('soft', 0.06), 0.001)
            M = clamp01((lvl * (1 + soft) - self.ax) / soft)
            if len(self.colors) > 1: C = interp_colors(self.colors, self.ax, False)
        elif ty == 'fire':
            sp = P('speed', 1.0); s = self.seed % 1000
            nz = 0.5 + 0.25 * np.sin(self.ax * 17 + tl * 9 * sp + s) + 0.25 * np.sin(self.ax * 7.3 - tl * 13 * sp + s * 2)
            heat = clamp01(nz * (1.1 - 0.6 * self.ax))
            C = interp_colors(self.colors, heat, False); M = 0.35 + 0.65 * heat
        return C, M

    def apply(self, out, tl, d, level):
        C, M = self.shape(tl, d)
        m = (M * self.mask * self.opacity)[:, None]
        if self.blend == 'multiply': return out * (1 - m) + out * (C / 255.0) * m
        if self.blend == 'add': return out + C * level * m
        return out * (1 - m) + C * level * m


class Effect:
    def __init__(self, spec, lay, vars=None, channel='main'):
        if not isinstance(spec, dict): raise ValueError('un effet est un objet JSON')
        v = dict(spec.get('vars') or {}); v.update(vars or {})
        spec = subst({k: x for k, x in spec.items() if k != 'vars'}, v)
        self.spec = spec
        self.name = spec.get('name', 'sans-nom'); self.channel = channel
        self.priority = int(spec.get('priority', 0))
        self.base = spec.get('base', 'scene')
        if self.base not in ('scene', 'black', 'dim'): raise ValueError('base : scene, black ou dim')
        self.full = bool(spec.get('full', False))
        lp = spec.get('loop', False)
        self.loops = math.inf if lp is True else max(int(lp or 1), 1)
        self.fade_in = float(spec.get('fade_in', 0)) / 1000; self.fade_out = float(spec.get('fade_out', 0)) / 1000
        steps = spec.get('steps') or ([spec] if ('type' in spec or 'layers' in spec) else [])
        if not steps: raise ValueError('effet vide : ajoute "steps" (liste d\'etapes)')
        sel = spec.get('device', spec.get('devices'))
        self.steps = []
        for s in steps:
            layers = s.get('layers') or [s]
            if sel is not None:
                layers = [dict({'device': sel}, **l) for l in layers]
            self.steps.append((max(0.0, float(s.get('ms', 0))) / 1000.0, [Layer(l, lay) for l in layers]))
        self.region = np.clip(sum(l.mask for _, ls in self.steps for l in ls), 0, 1)[:, None]
        self.infinite = any(d == 0 for d, _ in self.steps) or self.loops == math.inf
        self.cycle = sum(d for d, _ in self.steps)
        self.end = None if self.infinite else self.cycle * self.loops
        self.t0 = time.time(); self.stop_t = None

    def locate(self, t):
        if self.end is not None and t >= self.end: return None
        tc = t
        if self.cycle > 0 and not any(d == 0 for d, _ in self.steps): tc = t % self.cycle
        acc = 0.0
        for d, layers in self.steps:
            if d == 0 or tc < acc + d: return d, layers, tc - acc
            acc += d
        d, layers = self.steps[-1]; return d, layers, d

    def render(self, now, scene, level):
        """scene : couleurs deja a la bonne luminosite. level : luminosite de chaque LED, ignoree si l'effet est « full »."""
        t = now - self.t0
        loc = self.locate(t)
        if loc is None: return None
        d, layers, tl = loc
        a = 1.0
        if self.fade_in > 0: a = min(a, t / self.fade_in)
        if self.end is not None and self.fade_out > 0: a = min(a, (self.end - t) / self.fade_out)
        if self.stop_t is not None:
            if self.fade_out <= 0: return None
            r = 1 - (now - self.stop_t) / self.fade_out
            if r <= 0: return None
            a = min(a, r)
        if self.base == 'scene': out = scene.copy()
        else:
            # la base noire / assombrie ne touche que les appareils vises par l'effet
            out = scene * (1 - self.region * (1.0 if self.base == 'black' else 0.75))
        for L in layers: out = L.apply(out, tl, d, 1.0 if self.full else level)
        a = max(0.0, min(1.0, a))
        return scene + (out - scene) * a


# ---------------- fichiers d'effets ----------------
def fx_name(s):
    s = re.sub(r'[^\w\-]+', '-', str(s or '').strip().lower(), flags=re.U).strip('-')
    if not s: raise ValueError("donne un nom a l'effet")
    return s[:60]


def fx_list():
    out = []
    if not os.path.isdir(paths.FX_DIR): return out
    for f in sorted(os.listdir(paths.FX_DIR)):
        if f.endswith('.json'):
            try:
                with open(os.path.join(paths.FX_DIR, f), encoding='utf-8') as fh: sp = json.load(fh)
                out.append({"name": f[:-5], "label": sp.get('label', f[:-5]), "description": sp.get('description', ''),
                            "vars": sp.get('vars', {})})
            except Exception as e:
                out.append({"name": f[:-5], "label": f[:-5], "description": f'Fichier illisible : {e}', "vars": {}})
    return out


def fx_load(name):
    p = os.path.join(paths.FX_DIR, fx_name(name) + '.json')
    if not os.path.exists(p): raise ValueError(f'effet introuvable : {name}')
    with open(p, encoding='utf-8') as f: return json.load(f)


def fx_save(spec, name, lay):
    name = fx_name(name or spec.get('name'))
    spec = dict(spec); spec['name'] = name
    Effect(spec, lay)                     # verifie avant d'ecrire
    os.makedirs(paths.FX_DIR, exist_ok=True)
    with open(os.path.join(paths.FX_DIR, name + '.json'), 'w', encoding='utf-8') as f:
        json.dump(spec, f, indent=2, ensure_ascii=False)
    return name


def fx_delete(name):
    p = os.path.join(paths.FX_DIR, fx_name(name) + '.json')
    if os.path.exists(p): os.remove(p)
    return fx_name(name)
