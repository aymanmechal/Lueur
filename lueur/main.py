# SPDX-License-Identifier: GPL-3.0-or-later
"""Point d'entree.
  Lueur.exe               ouvre la fenetre (et demarre le moteur s'il ne tourne pas)
  Lueur.exe --background  moteur seul, avec l'icone dans la zone de notification (demarrage de Windows)
  Lueur.exe --quit        arrete le moteur
  Lueur.exe --window effets   ouvre la fenetre sur un onglet
"""
import sys, os, time, json, socket, threading, urllib.request, ctypes, logging
from . import paths, API_PORT, VERSION


def engine_up():
    try:
        with socket.create_connection(('127.0.0.1', API_PORT), timeout=0.3): return True
    except OSError:
        return False


def call(path, body=None, timeout=3):
    req = urllib.request.Request(f'http://127.0.0.1:{API_PORT}{path}', method='POST' if body is not None else 'GET',
                                 data=None if body is None else json.dumps(body).encode(),
                                 headers={'Content-Type': 'application/json'})
    return json.loads(urllib.request.urlopen(req, timeout=timeout).read() or b'{}')


def run_engine():
    log = paths.setup_logging('lueur')
    paths.ensure_data()
    from .engine import Hub
    from .api import serve, udp_listener
    from .updater import Updater
    from . import system
    H = Hub()
    try:
        srv = serve(H)
    except OSError:
        return 0                      # deja lance
    log.info('Lueur %s demarre (port %d)', VERSION, H.cfg['api_port'])
    if H.cfg['autostart'] and not system.autostart_ok():
        try: system.set_autostart(True)
        except OSError: pass
    H.updater = Updater(H)
    for fn in (H.watch_video, H.watch_notifs, H.watch_screens, lambda: udp_listener(H), H.updater.loop):
        threading.Thread(target=fn, daemon=True).start()
    eng = threading.Thread(target=H.run, daemon=True, name='engine')
    eng.start()
    from .tray import Tray
    tray = Tray(H)
    threading.Thread(target=lambda: (eng.join(), tray.stop()), daemon=True).start()
    tray.run()                        # bloque jusqu'a "Quitter"
    H.running = False
    eng.join(timeout=3)
    srv.shutdown()
    if not (H.updater and H.updater.st['status'] == 'installing'):
        from .devices import stop_openrgb_ours
        stop_openrgb_ours()
    log.info('Lueur arrete')
    return 0


def run_window(tab=''):
    u = ctypes.windll.user32
    h = u.FindWindowW(None, 'Lueur')
    if h:
        u.ShowWindow(h, 9); u.SetForegroundWindow(h); return 0
    if not engine_up():
        from . import system
        system.spawn('--background')
        for _ in range(60):
            if engine_up(): break
            time.sleep(0.2)
    from .window import open_window
    open_window(tab)
    return 0


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if '--background' in argv: return run_engine()
    if '--quit' in argv:
        try: call('/quit', {})
        except Exception: pass
        return 0
    tab = ''
    if '--window' in argv:
        i = argv.index('--window')
        tab = argv[i + 1] if i + 1 < len(argv) else ''
    return run_window(tab)
