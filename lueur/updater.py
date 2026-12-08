# SPDX-License-Identifier: GPL-3.0-or-later
"""Mises a jour depuis GitHub Releases : verification, telechargement, controle SHA-256, installation silencieuse."""
import hashlib, json, os, re, subprocess, tempfile, threading, time, urllib.request, urllib.error, logging
from . import VERSION, REPO, paths

log = logging.getLogger('update')
API = f'https://api.github.com/repos/{REPO}/releases/latest'
UA = {'User-Agent': f'Lueur/{VERSION}', 'Accept': 'application/vnd.github+json'}


def vtuple(v):
    return tuple(int(x) for x in re.findall(r'\d+', str(v))[:3]) or (0,)


class Updater:
    def __init__(self, hub):
        self.hub = hub
        self.st = {"current": VERSION, "latest": None, "status": "idle", "notes": "", "progress": 0, "error": None,
                   "checked": None, "can_install": paths.FROZEN}
        self.asset = None
        self.lock = threading.Lock()

    def info(self):
        return dict(self.st)

    def check(self, force=False):
        with self.lock:
            if self.st['status'] in ('downloading', 'installing'): return self.info()
            self.st.update(status='checking', error=None)
        try:
            data = json.loads(urllib.request.urlopen(urllib.request.Request(API, headers=UA), timeout=15).read())
            tag = data.get('tag_name', '')
            exe = next((a for a in data.get('assets', []) if re.fullmatch(r'Lueur-Setup-[\d.]+\.exe', a['name'])), None)
            sums = next((a for a in data.get('assets', []) if a['name'].upper().startswith('SHA256SUMS')), None)
            self.asset = (exe, sums)
            newer = vtuple(tag) > vtuple(VERSION) and exe is not None
            self.st.update(latest=tag.lstrip('v'), notes=(data.get('body') or '')[:4000], checked=time.time(),
                           status='available' if newer else 'uptodate', url=data.get('html_url'))
        except urllib.error.HTTPError as e:
            log.warning('verification : %s', e)
            if e.code == 404: self.st.update(status='uptodate', checked=time.time(), latest=VERSION)
            else: self.st.update(status='error', error='GitHub ne repond pas pour le moment. Reessaie plus tard.')
        except Exception as e:
            log.warning('verification : %s', e)
            self.st.update(status='error', error='Impossible de joindre GitHub. Verifie ta connexion.')
        return self.info()

    def expected_sha(self, exe, sums):
        d = exe.get('digest') or ''
        if d.startswith('sha256:'): return d[7:].lower()
        if sums:
            txt = urllib.request.urlopen(urllib.request.Request(sums['browser_download_url'], headers=UA), timeout=15).read().decode()
            for line in txt.splitlines():
                parts = line.split()
                if len(parts) >= 2 and parts[-1].lstrip('*') == exe['name']: return parts[0].lower()
        return None

    def install(self):
        if not paths.FROZEN:
            raise ValueError("version de developpement : pas d'installation automatique")
        if self.st['status'] != 'available' or not self.asset or not self.asset[0]:
            raise ValueError('aucune mise a jour a installer')
        self.st.update(status='downloading', progress=0, error=None)
        threading.Thread(target=self._run, daemon=True, name='update').start()
        return self.info()

    def _run(self):
        exe, sums = self.asset
        try:
            want = self.expected_sha(exe, sums)
            if not want: raise RuntimeError('empreinte SHA-256 absente de la version publiee')
            dst = os.path.join(tempfile.gettempdir(), exe['name'])
            h = hashlib.sha256()
            with urllib.request.urlopen(urllib.request.Request(exe['browser_download_url'], headers=UA), timeout=30) as r, \
                    open(dst, 'wb') as f:
                total = int(r.headers.get('Content-Length') or exe.get('size') or 0); done = 0
                while True:
                    b = r.read(256 * 1024)
                    if not b: break
                    f.write(b); h.update(b); done += len(b)
                    if total: self.st['progress'] = int(done * 100 / total)
            if h.hexdigest().lower() != want:
                os.remove(dst); raise RuntimeError("le fichier telecharge est abime (empreinte differente). Reessaie.")
            self.st.update(status='installing', progress=100)
            log.info('installation de %s', exe['name'])
            subprocess.Popen([dst, '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/UPDATE'],
                             creationflags=0x00000008 | 0x00000200, close_fds=True)
            time.sleep(1)
            self.hub.running = False            # l'installateur relance Lueur a la fin
        except Exception as e:
            log.error('mise a jour : %s', e)
            self.st.update(status='error', error=str(e))

    def loop(self):
        time.sleep(30)
        while self.hub.running:
            if self.hub.cfg['updates'].get('auto_check', True):
                self.check()
            for _ in range(6 * 3600 // 5):
                if not self.hub.running: return
                time.sleep(5)
