# -*- mode: python ; coding: utf-8 -*-
# SPDX-License-Identifier: GPL-3.0-or-later
# Construction : pyinstaller lueur.spec --noconfirm  (ou scripts/build.ps1, qui fait tout)
from PyInstaller.utils.hooks import collect_all

datas = [('ui', 'ui'), ('effets', 'effets'), ('docs', 'docs'), ('LICENSE', '.'), ('NOTICE.md', '.')]
binaries, hidden = [], []
for pkg in ('webview', 'dxcam', 'openrgb', 'pystray'):
    d, b, h = collect_all(pkg)
    datas += d; binaries += b; hidden += h

a = Analysis(['lueur_main.pyw'], pathex=['.'], binaries=binaries, datas=datas, hiddenimports=hidden,
             excludes=['tkinter', 'unittest', 'pydoc', 'test', 'matplotlib', 'scipy', 'IPython'], noarchive=False)
pyz = PYZ(a.pure)
exe = EXE(pyz, a.scripts, [], exclude_binaries=True, name='Lueur', icon='ui/lueur.ico', console=False,
          version='installer/version.txt', upx=False)
coll = COLLECT(exe, a.binaries, a.datas, name='Lueur', upx=False)
