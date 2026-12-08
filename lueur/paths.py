# SPDX-License-Identifier: GPL-3.0-or-later
"""Chemins : ressources (dans l'exe ou le depot) et donnees utilisateur (%APPDATA%/Lueur)."""
import os, sys, shutil, logging
from logging.handlers import RotatingFileHandler

FROZEN = getattr(sys, 'frozen', False)
RES = getattr(sys, '_MEIPASS', os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
APP_DIR = os.path.dirname(sys.executable) if FROZEN else RES
DATA = os.path.join(os.environ.get('APPDATA', os.path.expanduser('~')), 'Lueur')
FX_DIR = os.path.join(DATA, 'effets')
CFG_PATH = os.path.join(DATA, 'config.json')
LOG_PATH = os.path.join(DATA, 'lueur.log')
UI_DIR = os.path.join(RES, 'ui')
DOC_PATH = os.path.join(RES, 'docs', 'API-LEDS.md')


def res(*p):
    return os.path.join(RES, *p)


def ensure_data():
    os.makedirs(FX_DIR, exist_ok=True)
    src = res('effets')
    marker = os.path.join(DATA, '.effets-installes')
    done = set(open(marker, encoding='utf-8').read().split()) if os.path.exists(marker) else set()
    if os.path.isdir(src):
        for f in os.listdir(src):
            # un effet livre n'est copie qu'une fois : si l'utilisateur le supprime, il ne revient pas
            if f.endswith('.json') and f not in done:
                if not os.path.exists(os.path.join(FX_DIR, f)):
                    shutil.copy(os.path.join(src, f), os.path.join(FX_DIR, f))
                done.add(f)
        with open(marker, 'w', encoding='utf-8') as fh:
            fh.write('\n'.join(sorted(done)))


def setup_logging(name='lueur'):
    os.makedirs(DATA, exist_ok=True)
    h = RotatingFileHandler(LOG_PATH, maxBytes=512_000, backupCount=1, encoding='utf-8')
    h.setFormatter(logging.Formatter('%(asctime)s %(levelname)s [%(name)s] %(message)s'))
    root = logging.getLogger()
    root.handlers[:] = [h]
    root.setLevel(logging.INFO)
    return logging.getLogger(name)
