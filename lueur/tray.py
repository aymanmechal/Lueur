# SPDX-License-Identifier: GPL-3.0-or-later
"""Icone dans la zone de notification."""
import os, pystray
from PIL import Image
from . import paths, system


class Tray:
    def __init__(self, H):
        self.H = H
        img = Image.open(paths.res('ui', 'lueur.png'))
        M, I = pystray.Menu, pystray.MenuItem
        cfg = H.cfg

        def mode(m):
            def f(icon, item):
                with H.lock: cfg['mode'] = m; cfg['_last_mode'] = m if m != 'off' else cfg.get('_last_mode', 'ambilight'); cfg.save()
            return f

        def prof(p):
            def f(icon, item):
                with H.lock: cfg['profile'] = p; cfg['mode'] = 'ambilight'; cfg.save()
            return f
        is_mode = lambda m: (lambda item: cfg['mode'] == m)
        is_prof = lambda p: (lambda item: cfg['profile'] == p and cfg['mode'] == 'ambilight')
        self.icon = pystray.Icon('Lueur', img, 'Lueur', M(
            I('Ouvrir Lueur', lambda i, it: system.spawn('--window'), default=True),
            M.SEPARATOR,
            I('Suivre l\'écran', mode('ambilight'), checked=is_mode('ambilight'), radio=True),
            I('Couleur fixe', mode('static'), checked=is_mode('static'), radio=True),
            I('Éteindre', mode('off'), checked=is_mode('off'), radio=True),
            M.SEPARATOR,
            I('Léger', prof('leger'), checked=is_prof('leger'), radio=True),
            I('Équilibré', prof('equilibre'), checked=is_prof('equilibre'), radio=True),
            I('Ciné', prof('cine'), checked=is_prof('cine'), radio=True),
            M.SEPARATOR,
            I('Quitter Lueur', self.quit),
        ))

    def quit(self, icon=None, item=None):
        H = self.H
        with H.lock:
            H.cfg['mode'] = 'off'
        import time; time.sleep(0.4)          # laisse le moteur eteindre les LED
        with H.lock:
            H.cfg['mode'] = H.cfg.get('_last_mode', 'ambilight')   # au prochain lancement, on reprend
            H.cfg.save()
        H.running = False
        self.icon.stop()

    def run(self): self.icon.run()

    def stop(self):
        try: self.icon.stop()
        except Exception: pass
