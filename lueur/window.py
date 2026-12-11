# SPDX-License-Identifier: GPL-3.0-or-later
"""Fenetre de l'app (WebView2 via pywebview). Elle affiche l'interface servie par le moteur."""
import json, os, sys, time, ctypes, urllib.request
from . import paths, system, API_PORT


def find_window():
    """Fenetre « Lueur » ouverte par cet exe. D'autres applis peuvent porter le meme titre
    (un editeur ouvert sur un dossier Lueur, par exemple) : on verifie le programme proprietaire."""
    u = ctypes.windll.user32; k = ctypes.windll.kernel32
    me = os.path.normcase(sys.executable)
    hw = None
    while True:
        hw = u.FindWindowExW(None, hw, None, 'Lueur')
        if not hw: return None
        pid = ctypes.c_ulong(); u.GetWindowThreadProcessId(hw, ctypes.byref(pid))
        h = k.OpenProcess(0x1000, False, pid.value)
        if not h: continue
        try:
            buf = ctypes.create_unicode_buffer(520); sz = ctypes.c_ulong(520)
            if k.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(sz)) and os.path.normcase(buf.value) == me:
                return hw
        finally:
            k.CloseHandle(h)


def open_window(tab=''):
    u = ctypes.windll.user32
    ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID('Ayman.Lueur')
    try:
        light = json.loads(urllib.request.urlopen(f'http://127.0.0.1:{API_PORT}/status', timeout=2).read())['scheme'] == 'light'
    except Exception:
        light = system.windows_light()
    import webview

    def set_icon():
        ico = paths.res('ui', 'lueur.ico')
        for _ in range(50):
            hw = find_window()
            if hw:
                for size, which in ((16, 0), (32, 1)):
                    u.SendMessageW(hw, 0x80, which, u.LoadImageW(None, ico, 1, size, size, 0x10))
                return
            time.sleep(0.1)

    url = f'http://127.0.0.1:{API_PORT}/' + ('#' + tab if tab else '')
    win = webview.create_window('Lueur', url, width=1180, height=860, min_size=(420, 560),
                                background_color='#FBE2D3' if light else '#1C1512')
    win.events.shown += set_icon

    def repaint():
        # WebView2 reste parfois vide a l'ouverture jusqu'a ce que la fenetre change de taille : on la change d'un pixel
        w, h = win.width, win.height
        win.resize(w + 1, h); win.resize(w, h)
    win.events.loaded += repaint
    webview.start(private_mode=False, storage_path=os.path.join(paths.DATA, 'webview'))
