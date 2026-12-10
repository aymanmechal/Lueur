# SPDX-License-Identifier: GPL-3.0-or-later
"""Point d'entree.
  Lueur.exe               ouvre la fenetre (et demarre le moteur s'il ne tourne pas)
  Lueur.exe --background  moteur seul, avec l'icone dans la zone de notification (demarrage de Windows)
  Lueur.exe --quit        arrete le moteur
  Lueur.exe --window effets   ouvre la fenetre sur un onglet
"""
import sys, time, json, socket, threading, urllib.request, ctypes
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
    from .power import watch_power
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
    for fn in (H.watch_video, H.watch_notifs, H.watch_screens, lambda: udp_listener(H), H.updater.loop, lambda: watch_power(H)):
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


def show_existing(find_window, wait=0.0):
    """Ramene la fenetre deja ouverte au premier plan ; attend jusqu'a `wait` s qu'elle apparaisse."""
    end = time.time() + wait
    while True:
        h = find_window()
        if h:
            u = ctypes.windll.user32
            u.ShowWindow(h, 9); u.SetForegroundWindow(h); return True
        if time.time() >= end: return False
        time.sleep(0.2)


def run_window(tab=''):
    from .window import find_window, open_window
    if show_existing(find_window): return 0
    # plusieurs clics rapides lancent plusieurs Lueur.exe avant que la 1re fenetre existe : un verrou nomme
    # (garde ouvert jusqu'a la fin du processus) laisse une seule fenetre, les autres la ramenent puis s'arretent
    k = ctypes.windll.kernel32
    k.CreateMutexW.restype = ctypes.c_void_p
    k.CreateMutexW(None, False, 'Local\\LueurFenetre')
    if k.GetLastError() == 183:       # ERROR_ALREADY_EXISTS
        show_existing(find_window, wait=10)
        return 0
    if not engine_up():
        from . import system
        system.spawn('--background')
        for _ in range(60):
            if engine_up(): break
            time.sleep(0.2)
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
