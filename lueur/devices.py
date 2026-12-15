# SPDX-License-Identifier: GPL-3.0-or-later
"""Appareils RGB via OpenRGB : lancement du serveur OpenRGB, connexion, envoi des couleurs."""
import ipaddress, json, os, socket, subprocess, threading, time, logging
import numpy as np
from . import paths

log = logging.getLogger('devices')
TASK_NAME = 'Lueur OpenRGB'
CREATE_NO_WINDOW = 0x08000000
DETACHED = 0x00000008 | 0x00000200

MODE_MANUAL_SAVE = 1 << 8           # le mode peut etre enregistre dans l'appareil (OpenRGB)
SLOW_TYPES = {'mouse', 'keyboard', 'mousemat', 'headset', 'headset_stand', 'gamepad', 'keypad', 'microphone', 'speaker'}
MID_TYPES = {'motherboard', 'dram', 'gpu', 'cooler', 'case', 'storage'}


def default_fps(t, name=''):
    if t == 'light': return 4         # ampoules en Wi-Fi : au-dela, elles mettent en file et prennent du retard
    # les bandes Robobloq mettent en file ce qu'elles ne suivent pas : a 60 images/s, elles prennent du retard
    if name.startswith('Robobloq'): return 30
    return 20 if t in SLOW_TYPES else 30 if t in MID_TYPES else 60


def port_open(host, port, timeout=0.3):
    try:
        with socket.create_connection((host, port), timeout=timeout): return True
    except OSError:
        return False


def find_openrgb():
    cands = [os.path.join(paths.APP_DIR, 'openrgb', 'OpenRGB.exe'),
             os.path.join(os.environ.get('LOCALAPPDATA', ''), 'Programs', 'OpenRGB', 'OpenRGB.exe'),
             r'C:\Program Files\OpenRGB\OpenRGB.exe']
    for c in cands:
        if os.path.exists(c): return c
    return None


def task_exists():
    r = subprocess.run(['schtasks', '/query', '/tn', TASK_NAME], capture_output=True, creationflags=CREATE_NO_WINDOW)
    return r.returncode == 0


def start_openrgb(cfg):
    o = cfg['openrgb']
    if port_open(o['host'], o['port']): return 'deja lance'
    if not o.get('launch', True): return 'lancement desactive'
    if task_exists():
        subprocess.run(['schtasks', '/run', '/tn', TASK_NAME], capture_output=True, creationflags=CREATE_NO_WINDOW)
        return 'tache admin'
    exe = find_openrgb()
    if not exe: return 'OpenRGB introuvable'
    global LAUNCHED
    LAUNCHED = subprocess.Popen([exe, '--server', '--server-port', str(o['port'])], cwd=os.path.dirname(exe),
                     creationflags=DETACHED | CREATE_NO_WINDOW, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return 'lance'


LAUNCHED = None     # processus OpenRGB lance par Lueur (on peut le redemarrer sans gener personne)


def restart_ours():
    global LAUNCHED
    if LAUNCHED is None or LAUNCHED.poll() is not None: return False
    LAUNCHED.kill(); LAUNCHED.wait(5); LAUNCHED = None
    return True


def stop_openrgb_ours():
    if LAUNCHED is not None and LAUNCHED.poll() is None:
        LAUNCHED.kill(); return
    """Arrete seulement l'OpenRGB livre avec Lueur (pas celui que l'utilisateur aurait lance lui-meme)."""
    exe = find_openrgb()
    if not exe or not exe.lower().startswith(paths.APP_DIR.lower()): return
    subprocess.run(['powershell', '-NoProfile', '-Command',
                    f"Get-Process OpenRGB -ErrorAction SilentlyContinue | ? {{ $_.Path -eq '{exe}' }} | Stop-Process -Force"],
                   capture_output=True, creationflags=CREATE_NO_WINDOW)


class Dev:
    """Un appareil OpenRGB connecte."""

    def __init__(self, od, key):
        self.od = od; self.key = key
        self.name = od.name
        self.type = od.type.name.lower()
        self.vendor = od.metadata.vendor
        self.n = len(od.leds)
        self.zones = []
        for z in od.zones:
            mat = None
            try:
                if z.matrix_map is not None: mat = [list(r) for r in z.matrix_map]
            except Exception:
                pass
            self.zones.append((len(z.leds), mat))
        self.modes = [m.name for m in od.modes]
        self.last = None; self.last_t = 0.0; self.direct = False

    def ensure_direct(self):
        if self.direct: return
        for m in ('Direct', 'Custom'):
            if m in self.modes:
                try: self.od.set_mode(m)
                except Exception as e: log.warning('%s : mode %s refuse (%s)', self.name, m, e)
                break
        self.direct = True

    def send(self, cols, now, max_fps):
        if self.n == 0: return
        arr = np.clip(cols, 0, 255).astype(np.uint8)
        if self.last is not None:
            if now - self.last_t < 1.0 / max(max_fps, 1): return
            # rien de visible n'a change : on n'envoie rien (sauf un rappel toutes les 2 s)
            if np.abs(arr.astype(np.int16) - self.last).max() < 2 and now - self.last_t < 2.0: return
        self.write(arr)
        self.last = arr.astype(np.int16); self.last_t = now

    def write(self, arr):
        from openrgb.utils import RGBColor
        self.ensure_direct()
        self.od.set_colors([RGBColor(int(r), int(g), int(b)) for r, g, b in arr], fast=True)

    def off(self):
        """Eteint l'appareil pour l'arret du PC. Si l'appareil a un mode « Off », on le choisit, et on l'enregistre
        dans l'appareil quand c'est possible : beaucoup de souris et manettes reprennent leur effet interne quand le
        PC ne les pilote plus (port USB toujours alimente)."""
        if self.n: self.write(np.zeros((self.n, 3), np.uint8))
        m = next((m for m in self.od.modes if m.name.lower() == 'off'), None)
        if m is not None:
            self.od.set_mode(m, save=bool(int(m.flags) & MODE_MANUAL_SAVE))
            self.direct = False
        self.last = None


WIZ_PORT = 38899


class WizDev(Dev):
    """Ampoule WiZ (Philips, etc.) pilotee en direct sur le reseau local, sans OpenRGB.
    Mesure sur une BEK01 : son Wi-Fi dort et ne se reveille qu'environ toutes les 1,2 s (economie d'energie), donc une
    commande met 0 a 1,2 s a arriver, quoi qu'on fasse. Au-dela de 4 a 5 commandes par seconde, elle les met en file
    et en perd. On envoie donc la couleur la plus recente au plus 4 fois par seconde, et on la renvoie tant que
    l'ampoule ne l'a pas confirmee (sinon un paquet perdu laissait l'ampoule sur une ancienne couleur)."""
    od = None
    RESEND = 1.5              # pas de confirmation apres ce delai : on renvoie

    def __init__(self, mac, ip, name=''):
        self.mac, self.ip = mac, ip
        self.key = f'light|WiZ|{mac}'
        self.name = name or f'Ampoule WiZ {mac[-4:].upper()}'
        self.type = 'light'; self.vendor = 'WiZ'; self.n = 1; self.zones = [(1, None)]; self.modes = []
        self.last = None; self.last_t = 0.0
        self.locked = False       # l'ampoule refuse les commandes (reglage de securite de l'appli WiZ)
        self.done = None          # derniere commande confirmee par l'ampoule
        self.wait = None          # (numero, commande, heure d'envoi) : derniere commande envoyee
        self.seq = 0
        self.seen = time.time()   # derniere reponse de l'ampoule (on lui laisse le temps de repondre au debut)
        self.ping_t = 0.0
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); self.sock.setblocking(False)

    def pilot(self, params, now=None):
        self.seq += 1
        self.sock.sendto(json.dumps({"id": self.seq, "method": "setPilot", "params": params}).encode(), (self.ip, WIZ_PORT))
        self.wait = (self.seq, params, now if now is not None else time.time())

    def read_replies(self):
        """Lit les reponses deja arrivees, sans attendre. Les ampoules recentes refusent les commandes non signees
        (-32602 / -32605) tant que « Autoriser tous les controles » n'est pas active dans l'appli WiZ."""
        while True:
            try: data = self.sock.recv(4096)
            except OSError: return
            try: msg = json.loads(data)
            except ValueError: continue
            if not self.answering(time.time()): self.done = None    # elle revient (coupee a l'interrupteur) : on renvoie la couleur
            self.seen = time.time()
            err = msg.get('error')
            locked = bool(err) and err.get('code') in (-32602, -32605)
            if locked and not self.locked: log.warning('%s : commandes refusees par l\'ampoule (%s)', self.name, err)
            self.locked = locked
            if self.wait and msg.get('id') == self.wait[0] and not err: self.done = self.wait[1]

    @staticmethod
    def params(arr):
        r, g, b = (int(v) for v in arr[0]); m = max(r, g, b)
        if m < 8: return {"state": False}
        # couleur a pleine intensite + variateur : l'ampoule garde une vraie couleur quand c'est sombre
        k = 255.0 / m
        return {"state": True, "r": round(r * k), "g": round(g * k), "b": round(b * k), "dimming": max(10, round(m / 2.55))}

    def send(self, cols, now, max_fps):
        self.keepalive(now)
        want = self.params(np.clip(cols, 0, 255))
        if want == self.done or now - self.last_t < 1.0 / max(max_fps, 1): return
        if self.wait and self.wait[1] == want and now - self.wait[2] < self.RESEND: return
        self.pilot(want, now); self.last_t = now

    def keepalive(self, now):
        """Lit les reponses ; si rien n'a circule depuis 5 s, demande son etat a l'ampoule pour savoir si elle repond."""
        self.read_replies()
        if now - max(self.seen, self.ping_t) > 5 and now - self.last_t > 5:
            try: self.sock.sendto(b'{"method":"getPilot","params":{}}', (self.ip, WIZ_PORT))
            except OSError: pass
            self.ping_t = now

    def answering(self, now):
        """L'ampoule a-t-elle repondu recemment ? (eteinte a l'interrupteur, elle ne repond plus)"""
        return now - self.seen < 15

    def off(self):
        self.pilot({"state": False}); self.done = None


def wiz_can_control(ip):
    """Vrai si l'ampoule accepte les commandes. On renvoie son propre etat : rien ne change a l'ecran."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(1.0)
        try:
            s.sendto(b'{"method":"getPilot","params":{}}', (ip, WIZ_PORT))
            state = bool(json.loads(s.recv(4096)).get('result', {}).get('state'))
            s.sendto(json.dumps({"method": "setPilot", "params": {"state": state}}).encode(), (ip, WIZ_PORT))
            return 'error' not in json.loads(s.recv(4096))
        except (OSError, ValueError):
            return True           # pas de reponse : on ne peut pas savoir, on ne bloque pas


def local_ip():
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(('10.255.255.255', 1))      # aucun paquet envoye : donne juste l'adresse de la carte reseau
        return s.getsockname()[0]


def wiz_find(wait=2.5, ip=None):
    """Cherche les ampoules WiZ du reseau local (ou a une adresse precise). Renvoie {mac: ip}.
    Diffusion sur le reseau, plus une question a chaque adresse du reseau local (certaines box filtrent la diffusion)."""
    msg = json.dumps({"method": "getPilot", "params": {}}).encode()
    found = {}
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        s.bind(('', 0)); s.settimeout(0.2)
        if ip:
            targets = [ip]
        else:
            targets = ['255.255.255.255']
            try:
                net = ipaddress.ip_network(local_ip() + '/24', strict=False)
                if net.is_private: targets += [str(h) for h in net.hosts()]
            except OSError:
                pass
        end = time.time() + wait; nxt = 0.0
        while time.time() < end:
            if time.time() >= nxt:          # on repose la question chaque seconde (l'UDP peut perdre un paquet)
                for t in targets:
                    try: s.sendto(msg, (t, WIZ_PORT))
                    except OSError: pass
                nxt = time.time() + 1.0
            try:
                data, addr = s.recvfrom(4096)
                mac = (json.loads(data).get('result') or {}).get('mac')
                if mac: found[mac] = addr[0]
            except (OSError, ValueError):
                pass
    return found


def make_keys(ods):
    seen = {}
    keys = []
    for od in ods:
        s = (od.metadata.serial or '').strip()
        base = f'{od.type.name.lower()}|{od.name}'
        if s:
            keys.append(f'{base}|{s}')
        else:
            k = seen.get(base, 0); seen[base] = k + 1
            keys.append(f'{base}|#{k}')
    return keys


class Bus:
    def __init__(self, cfg):
        self.cfg = cfg
        self.client = None
        self.devs = []
        self.state = 'deconnecte'
        self.last_try = 0.0
        self.count_t = 0.0
        self.wiz = []             # ampoules WiZ (gardees d'une connexion a l'autre)
        self.finding = False

    def connect(self):
        from openrgb import OpenRGBClient
        o = self.cfg['openrgb']
        if not port_open(o['host'], o['port']):
            how = start_openrgb(self.cfg)
            self.state = f'demarrage OpenRGB ({how})'
            for _ in range(60):
                if port_open(o['host'], o['port']): break
                time.sleep(0.25)
            else:
                raise ConnectionError('OpenRGB ne repond pas')
        self.client = OpenRGBClient(o['host'], o['port'], 'Lueur')
        ods = list(self.client.devices)
        self.devs = [Dev(od, k) for od, k in zip(ods, make_keys(ods))]
        self.load_wiz()
        threading.Thread(target=self.find_moved_wiz, daemon=True).start()
        self.state = 'connecte'
        log.info('OpenRGB : %d appareils (%s)', len(self.devs), ', '.join(d.name for d in self.devs))

    def disconnect(self):
        try:
            if self.client: self.client.disconnect()
        except Exception:
            pass
        self.client = None; self.devs = []
        self.state = 'deconnecte'

    def load_wiz(self):
        """Ajoute les ampoules WiZ enregistrees. Une ampoule deja connue garde son objet (et sa derniere couleur
        confirmee) : une reconnexion a OpenRGB ne la fait pas repartir de zero."""
        have = {d.mac: d for d in self.wiz}
        self.wiz = [have.get(b['mac']) or WizDev(b['mac'], b['ip'], b.get('name', '')) for b in self.cfg['wiz']]
        self.devs = [d for d in self.devs if d.od is not None] + self.wiz

    def find_moved_wiz(self):
        """Retrouve l'adresse des ampoules, que la box peut changer. En fond : la recherche prend plus d'une seconde
        et bloquait le moteur (toutes les LED figees) a chaque reconnexion."""
        if not self.cfg['wiz'] or self.finding: return
        self.finding = True
        try: found = wiz_find(1.2)
        except OSError: found = {}
        finally: self.finding = False
        moved = False
        for b in self.cfg['wiz']:
            ip = found.get(b['mac'])
            if ip and ip != b['ip']: b['ip'] = ip; moved = True
        for d in self.wiz:
            d.ip = found.get(d.mac, d.ip)
        if moved: self.cfg.save()

    def changed(self):
        """Le nombre d'appareils a-t-il change cote OpenRGB ? (verifie toutes les 2 s : au demarrage du PC, OpenRGB
        trouve les appareils un par un pendant parfois une minute)"""
        now = time.time()
        if not self.client or now - self.count_t < 2: return False
        self.count_t = now
        self.client.comms.requestDeviceNum()
        return self.client.device_num != sum(d.od is not None for d in self.devs)

    def rescan(self):
        """Cherche les nouveaux appareils. Si c'est Lueur qui a lance OpenRGB, on le redemarre : c'est plus fiable
        (certains pilotes, comme Logitech sans fil, ne revoient pas l'appareil avec une simple recherche)."""
        if restart_ours():
            self.disconnect(); return
        if not self.client: return
        try:
            self.client.comms.send_header(0, 140, 0)   # NET_PACKET_ID_REQUEST_RESCAN_DEVICES (OpenRGB >= 0.9)
        except Exception as e:
            log.warning('rescan : %s', e)
