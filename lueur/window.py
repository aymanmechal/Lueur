# SPDX-License-Identifier: GPL-3.0-or-later
"""Fenetre de l'app (WebView2 via pywebview). Elle affiche l'interface servie par le moteur."""
import os, sys, time, ctypes, winreg
from . import paths, API_PORT


def open_window(tab=''):
    u = ctypes.windll.user32
    ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID('Ayman.Lueur')
    try:
        k = winreg.OpenKey(winreg.HKEY_CURRENT_USER, r'Software\Microsoft\Windows\CurrentVersion\Themes\Personalize')
        light = winreg.QueryValueEx(k, 'AppsUseLightTheme')[0] == 1
    except OSError:
        light = True
    import webview

    def set_icon():
        ico = paths.res('ui', 'lueur.ico')
        for _ in range(50):
            hw = u.FindWindowW(None, 'Lueur')
            if hw:
                for size, which in ((16, 0), (32, 1)):
                    u.SendMessageW(hw, 0x80, which, u.LoadImageW(None, ico, 1, size, size, 0x10))
                return
            time.sleep(0.1)

    url = f'http://127.0.0.1:{API_PORT}/' + ('#' + tab if tab else '')
    win = webview.create_window('Lueur', url, width=1180, height=860, min_size=(420, 560),
                                background_color='#FBE2D3' if light else '#1C1512')
    win.events.shown += set_icon
    webview.start(private_mode=False, storage_path=os.path.join(paths.DATA, 'webview'))
