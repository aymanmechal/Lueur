# SPDX-License-Identifier: GPL-3.0-or-later
"""Capture d'ecran (DXGI via dxcam) et lecture des bords pour l'ambilight.

Optimise : on ne capture que les ecrans qui ont des LED, on lit une image reduite (1 pixel sur `step`),
et chaque LED se calcule par sommes cumulees le long du bord (quelques microsecondes pour toutes les LED).
"""
import logging
import numpy as np

log = logging.getLogger('capture')


class Grabber:
    def __init__(self):
        self.cams = {}        # nom d'ecran -> camera dxcam
        self.last = {}        # nom d'ecran -> derniere image (vue reduite RGB)
        self.map = None

    def _outputs(self):
        if self.map is None:
            import dxcam
            f = getattr(dxcam, '__factory')
            m = {}
            for di, outs in enumerate(f.outputs):
                for oi, o in enumerate(outs):
                    m[o.desc.DeviceName] = (di, oi)
            self.map = m
        return self.map

    def grab(self, screen, step):
        """Renvoie (image, nouvelle?) ou (None, False)."""
        cam = self.cams.get(screen.name)
        if cam is None:
            import dxcam
            di, oi = self._outputs().get(screen.name, (0, 0))
            cam = dxcam.create(device_idx=di, output_idx=oi, output_color='BGRA')
            self.cams[screen.name] = cam
            log.info('capture %s demarree', screen.name)
        f = cam.grab()
        if f is not None:
            self.last[screen.name] = f[::step, ::step, 2::-1]
            return self.last[screen.name], True
        return self.last.get(screen.name), False

    def release(self, keep=()):
        for name in list(self.cams):
            if name in keep: continue
            try: self.cams[name].release()
            except Exception: pass
            self.cams.pop(name, None); self.last.pop(name, None)
        if not self.cams: self.map = None


def black_bars(img):
    H, W, _ = img.shape
    lr, lc = int(H * .25), int(W * .25)
    rows = img[:, ::4].mean(axis=(1, 2)); cols = img[::4, :].mean(axis=(0, 2))
    t = s = 0
    while t < lr and rows[t] < 6 and rows[H - 1 - t] < 6: t += 1
    while s < lc and cols[s] < 6 and cols[W - 1 - s] < 6: s += 1
    return (0 if t >= lr else t), (0 if s >= lc else s)


def find_video(img, dark=20):
    """Cadre de la video dans l'image (video verticale type TikTok, film) : (gauche, haut, droite, bas) en fractions.

    Chaque cote est cherche a part, sur la mediane de chaque colonne puis de chaque ligne : le texte et les
    boutons d'une interface sombre ne cassent pas la detection. Rien de clair : None.
    """
    s = img[::2, ::2]
    lum = np.maximum(np.maximum(s[..., 0], s[..., 1]), s[..., 2])
    h, w = lum.shape
    x0, x1, y0, y1 = 0, w, 0, h
    for _ in range(2):          # colonnes sur les lignes retenues, puis lignes sur les colonnes retenues
        part = lum[y0:y1]
        cols = np.flatnonzero(np.median(part, axis=0) >= dark)
        if not len(cols): return None
        x0, x1 = cols[0], cols[-1] + 1
        rows = np.flatnonzero(np.median(lum[:, x0:x1], axis=1) >= dark)
        if not len(rows): return None
        y0, y1 = rows[0], rows[-1] + 1
    return [round(float(v), 4) for v in (x0 / w, y0 / h, x1 / w, y1 / h)]


def sample(img, groups, depth, auto_bars, out, zone=None):
    """groups : liste de (indices_led, bord, a, b) pour cet ecran. Ecrit les couleurs moyennes dans out.
    zone : (gauche, haut, droite, bas) en fractions de l'ecran ; seule cette partie est lue (mode TikTok)."""
    H, W, _ = img.shape
    if zone:
        x0, y0, x1, y1 = (int(round(v * n)) for v, n in zip(zone, (W, H, W, H)))
    else:
        top, side = black_bars(img) if auto_bars else (0, 0)
        y0, y1, x0, x1 = top, H - top, side, W - side
    h, w = max(y1 - y0, 1), max(x1 - x0, 1)
    dx, dy = max(int(w * depth), 1), max(int(h * depth), 1)
    for idx, edge, a, b in groups:
        if edge < 0:
            out[idx] = img[y0:y1:4, x0:x1:4].reshape(-1, 3).mean(axis=0)
            continue
        if edge == 0:   band, L, o, span = img[y0:y1, x0:x0 + dx], h, 1, dx
        elif edge == 2: band, L, o, span = img[y0:y1, x1 - dx:x1], h, 1, dx
        elif edge == 1: band, L, o, span = img[y0:y0 + dy, x0:x1], w, 0, dy
        else:           band, L, o, span = img[y1 - dy:y1, x0:x1], w, 0, dy
        prof = np.zeros((L + 1, 3), np.float64)
        np.cumsum(band.sum(axis=o, dtype=np.float64), 0, out=prof[1:])
        ia = np.clip((a * L).astype(np.int64), 0, L - 1)
        ib = np.maximum(np.clip(np.round(b * L).astype(np.int64), 1, L), ia + 1)
        out[idx] = (prof[ib] - prof[ia]) / ((ib - ia) * span)[:, None]
