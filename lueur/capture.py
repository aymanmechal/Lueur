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


def sample(img, groups, depth, auto_bars, out):
    """groups : liste de (indices_led, bord, a, b) pour cet ecran. Ecrit les couleurs moyennes dans out."""
    H, W, _ = img.shape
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
