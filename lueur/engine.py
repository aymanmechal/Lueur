# SPDX-License-Identifier: GPL-3.0-or-later
"""Le moteur : construit la scene (ambilight, couleur, effets, flux), l'envoie a chaque appareil."""
import ctypes, logging, os, sqlite3, threading, time, traceback
import numpy as np
from . import VERSION
from .config import Config, PROFILES_DEFAULT, SPEEDS, warmth_gain
from .layout import Layout, list_screens
from .capture import Grabber, sample
from .devices import Bus, default_fps
from .effects import Effect, parse_color
from .system import color_scheme, rival_apps

# identifiants Windows d'AyBar (installe, lance depuis les sources)
AYBAR_IDS = ('com.aymanmechal.aybar', 'AyBar')

log = logging.getLogger('engine')
ROLES = ('sync', 'color', 'effects', 'off')


class _MI(ctypes.Structure):
    _fields_ = [('cbSize', ctypes.c_ulong), ('rcMonitor', ctypes.c_long * 4), ('rcWork', ctypes.c_long * 4), ('dwFlags', ctypes.c_ulong)]


def foreground_fullscreen_exe():
    """Nom de l'exe au premier plan s'il est en plein ecran sur l'ecran principal, sinon None."""
    u = ctypes.windll.user32; k = ctypes.windll.kernel32
    hwnd = u.GetForegroundWindow()
    if not hwnd: return None
    r = (ctypes.c_long * 4)()
    if not u.GetWindowRect(hwnd, ctypes.byref(r)): return None
    mi = _MI(); mi.cbSize = ctypes.sizeof(_MI)
    if not u.GetMonitorInfoW(u.MonitorFromWindow(hwnd, 2), ctypes.byref(mi)): return None
    if not (mi.dwFlags & 1) or tuple(r) != tuple(mi.rcMonitor): return None
    pid = ctypes.c_ulong(); u.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    h = k.OpenProcess(0x1000, False, pid.value)
    if not h: return None
    try:
        buf = ctypes.create_unicode_buffer(520); sz = ctypes.c_ulong(520)
        if not k.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(sz)): return None
        return os.path.basename(buf.value).lower()
    finally:
        k.CloseHandle(h)


def minutes(hhmm):
    h, m = hhmm.split(':')
    return int(h) * 60 + int(m)


def dark_now(c, m):
    """c : reglages de l'appareil ; m : minutes depuis minuit. Les heures peuvent passer minuit (20:00 a 07:00)."""
    if not c['on']: return True
    hr = c['hours']
    if not hr: return False
    a, b = minutes(hr['from']), minutes(hr['to'])
    return not (a <= m < b if a <= b else m >= a or m < b)


class Hub:
    def __init__(self, cfg=None):
        self.cfg = cfg or Config()
        self.lock = threading.RLock()
        self.bus = Bus(self.cfg)
        self.grab = Grabber()
        self.screens = list_screens()
        self.effects = {}
        self.frame = None                 # (tableau (N,3), expiration, masque)
        self.video_fs = False; self.video_exe = None
        self.pending = []                 # actions a faire dans le fil du moteur (OpenRGB n'est pas thread-safe)
        self.stats = {"fps": 0.0, "cpu": 0.0, "last_notif": None}
        self.seen_apps = {}; self.seen_labels = {}   # applis qui ont deja notifie (liste « Ajouter une appli »)
        self.notif_src = None; self.aybar_seen = 0.0
        self.running = True
        self.dark_t = 0.0
        self.wake_t = 0.0
        self.asleep = False               # PC en veille ou qui s'eteint : plus rien n'est envoye
        self.updater = None
        self.rebuild()

    # ---------------- disposition ----------------
    def fix_screens(self):
        """Windows renumerote parfois les ecrans (DISPLAY1 et DISPLAY2 s'echangent quand un ecran se rallume) :
        chaque bande retrouve son ecran par l'identifiant du moniteur, qui, lui, ne change pas."""
        by_id = {s.id: s.name for s in self.screens if s.id}
        ids = {s.name: s.id for s in self.screens}
        changed = False
        for c in self.cfg['devices'].values():
            pl = c.get('place')
            if not pl or pl.get('kind') != 'frame': continue
            sid = pl.get('screen_id')
            if sid in by_id:
                if pl.get('screen') != by_id[sid]: pl['screen'] = by_id[sid]; changed = True
            elif not sid and ids.get(pl.get('screen')):
                pl['screen_id'] = ids[pl['screen']]; changed = True
        if changed: self.cfg.save()

    def rebuild(self):
        self.fix_screens()
        devs = []
        for d in self.bus.devs:
            c = self.cfg.device(d.key)
            devs.append({"key": d.key, "name": d.name, "type": d.type, "alias": c['alias'], "n": d.n,
                         "zones": d.zones, "place": c['place']})
        self.lay = Layout(self.screens, devs)
        N = self.lay.n
        self.amb_state = np.zeros((N, 3), np.float32); self.amb_raw = np.zeros((N, 3), np.float32)
        self.out = np.zeros((N, 3), np.float32)
        self.role = np.zeros(N, np.int8); self.warm = np.ones((N, 3), np.float32); self.bright = np.ones((N, 1), np.float32); self.speed = np.ones((N, 1), np.float32); self.dcolor = np.zeros((N, 3), np.float32)
        self.dev_fps = []
        self.tails = []          # LED annoncees par OpenRGB mais absentes de la bande (apres la derniere placee)
        self.notif_ok = np.ones(N, bool); self.dark = np.zeros(N, bool); self.dark_t = 0.0
        for di, d in enumerate(self.bus.devs):
            c = self.cfg.device(d.key)
            o, n = self.lay.offsets[di], d.n
            self.notif_ok[o:o + n] = c['notifs_when_off']
            self.role[o:o + n] = ROLES.index(c['role']) if c['role'] in ROLES else 0
            self.speed[o:o + n] = SPEEDS.get(c['speed'], 1.0)
            self.warm[o:o + n] = warmth_gain(c['warmth'])
            self.bright[o:o + n] = max(0, min(100, float(c['brightness'] or 0))) / 100
            try: self.dcolor[o:o + n] = parse_color(c['color'])
            except ValueError: self.dcolor[o:o + n] = parse_color('ff6b45')
            fps = int(c['max_fps'] or default_fps(d.type, d.name))
            self.dev_fps.append(min(fps, 4) if d.vendor == 'WiZ' else fps)    # au-dela, l'ampoule prend du retard
            used = int(self.lay.placed[o:o + n].sum())
            if (c['place'] or {}).get('kind') == 'frame' and 0 < used < n: self.tails.append((o + used, o + n))
        # groupes d'echantillonnage par ecran (seulement les LED qui suivent l'ecran)
        L = self.lay; sync = self.role == 0
        self.groups = {}
        for si in range(len(self.screens)):
            g = []
            for e in (-1, 0, 1, 2, 3):
                idx = np.where(sync & (L.s_screen == si) & (L.s_edge == e))[0]
                if len(idx): g.append((idx, e, L.s_a[idx], L.s_b[idx]))
            if g: self.groups[si] = g
        self.effects.clear(); self.frame = None

    # ---------------- profils ----------------
    def active_profile(self):
        if self.cfg['auto_cine'] and self.video_fs: return 'cine'
        p = self.cfg['profile']
        return p if p in self.cfg['profiles'] else 'equilibre'

    def prof(self):
        n = self.active_profile()
        return dict(PROFILES_DEFAULT.get(n, {}), **self.cfg['profiles'].get(n, {}))

    # ---------------- ambilight ----------------
    def ambilight(self, P):
        a = self.cfg['ambilight']; step = max(int(P['step']), 1)
        zone = a['tiktok_zone'] if a.get('source') == 'tiktok' else None
        new = False
        for si, groups in self.groups.items():
            img, fresh = self.grab.grab(self.screens[si], step)
            if img is None: continue
            if fresh:
                sample(img, groups, P['depth'], a.get('auto_black_bars', True), self.amb_raw, zone)
                new = True
        if new:
            raw = self.amb_raw
            gray = raw.mean(axis=1, keepdims=True)
            raw = np.clip(gray + (raw - gray) * P['saturation'], 0, 255)
            self.amb_target = np.where(raw.max(axis=1, keepdims=True) < a['black_threshold'], 0, raw)
        tgt = getattr(self, 'amb_target', None)
        if tgt is None or tgt.shape != self.amb_state.shape: return self.amb_state
        diff = np.abs(tgt - self.amb_state).mean()
        if not new and diff < 0.3: return self.amb_state
        k = P['smoothing'] ** (30.0 / max(P['fps'], 1) * self.speed)      # chaque appareil a sa reactivite
        alpha = 1.0 - k if diff < 40 else 1.0 - k * 0.3
        self.amb_state = self.amb_state + (tgt - self.amb_state) * alpha
        return self.amb_state

    def finish_amb(self, c, P):
        c = c * np.array(self.cfg['ambilight'].get('white_balance', [1, 1, 1]), np.float32)
        return 255.0 * np.power(np.clip(c, 0, 255) / 255.0, P['gamma'])

    # ---------------- une image ----------------
    def update_dark(self, now):
        """LED eteintes en ce moment : interrupteur de l'appareil ou en dehors de ses heures."""
        t = time.localtime(now); m = t.tm_hour * 60 + t.tm_min
        for di, d in enumerate(self.bus.devs):
            o = self.lay.offsets[di]
            self.dark[o:o + d.n] = dark_now(self.cfg.device(d.key), m)

    def tick(self, now):
        N = self.lay.n
        if now - self.dark_t >= 1: self.update_dark(now); self.dark_t = now
        dark = self.dark
        mode = self.cfg['mode']
        scene = np.zeros((N, 3), np.float32)
        sync = self.role == 0
        if mode == 'ambilight' and self.groups and (sync & ~dark).any():    # personne ne suit l'ecran : pas de capture
            P = self.prof()
            scene[sync] = self.finish_amb(self.ambilight(P), P)[sync]
        else:
            if self.grab.cams: self.grab.release()
            if mode == 'static': scene[sync] = parse_color(self.cfg['static_color'])
        col = (self.role == 1) & (mode != 'off')          # « Eteint » eteint aussi les appareils a couleur fixe
        scene[col] = self.dcolor[col]
        scene[dark] = 0
        busy = False
        if self.frame is not None:
            arr, exp, m = self.frame
            if now < exp and arr.shape[0] == N: scene = scene * (1 - m) + arr * m; busy = True
            else: self.frame = None
        # luminosite appliquee ici, puis par chaque effet : un effet « full » s'en passe sans eclaircir l'ambiance dessous
        level = self.bright * (self.cfg['brightness'] / 100.0)
        scene = scene * level
        for ch, fx in sorted(self.effects.items(), key=lambda kv: kv[1].priority):
            r = fx.render(now, scene, level)
            if r is None: self.effects.pop(ch, None)
            else: scene = r; busy = True
        if busy: scene[dark & ~self.notif_ok] = 0
        if mode == 'manual' and not busy and not col.any():
            return False
        out = scene * self.warm
        # les bandes Robobloq n'affichent que 34 plages de couleur par image : les LED absentes copient la derniere
        # vraie LED, sinon elles prennent ces plages et les vraies LED se retrouvent fusionnees en gros blocs
        for a, b in self.tails: out[a:b] = out[a - 1]
        self.out = out
        for di, d in enumerate(self.bus.devs):
            o = self.lay.offsets[di]
            if self.role[o] == 3 if d.n else True:
                if hasattr(d, 'keepalive'): d.keepalive(now)       # « Lueur n'y touche pas » : on sait quand meme si elle repond
                continue
            d.send(out[o:o + d.n], now, self.dev_fps[di])
        return True

    def loop_fps(self):
        if self.effects or self.frame is not None: return max(self.cfg['effects_fps'], 10)
        if self.cfg['mode'] == 'ambilight' and self.groups: return self.prof()['fps']
        return 5

    def run(self):
        frames = 0; t_fps = time.time(); cpu0 = time.process_time(); ncpu = os.cpu_count() or 1
        while self.running:
            try:
                if self.bus.client is None:
                    try:
                        self.bus.connect()
                        with self.lock: self.rebuild()
                    except Exception as e:
                        self.bus.state = f'OpenRGB indisponible : {e}'
                        self.bus.disconnect(); time.sleep(3); continue
                if self.bus.changed():
                    log.info('liste des appareils changee : reconnexion')
                    self.bus.disconnect(); continue
                t = time.perf_counter()
                with self.lock:
                    while self.pending: self.pending.pop(0)()
                    active = not self.asleep and self.tick(time.time())
                    fps = self.loop_fps()
                frames += 1
                el = time.time() - t_fps
                if el >= 2:
                    c = time.process_time()
                    self.stats['fps'] = round(frames / el, 1)
                    self.stats['cpu'] = round((c - cpu0) / el / ncpu * 100, 1)
                    frames = 0; t_fps = time.time(); cpu0 = c
                time.sleep(max(0.0, 1.0 / fps - (time.perf_counter() - t)) if active else 0.2)
            except (ConnectionError, OSError, BrokenPipeError) as e:
                log.warning('connexion perdue : %s', e)
                self.bus.disconnect(); time.sleep(2)
            except Exception:
                log.error(traceback.format_exc())
                self.grab.release(); time.sleep(1)
        self.grab.release(); self.bus.disconnect()

    # ---------------- arret et veille du PC ----------------
    def lights_off(self):
        """Eteint les appareils choisis dans les reglages (fil du moteur)."""
        for d in self.bus.devs:
            if not self.cfg.device(d.key)['off_with_pc']: continue
            try: d.off()
            except Exception as e: log.warning('%s : extinction impossible (%s)', d.name, e)

    def power_down(self, why):
        """Le PC s'eteint ou se met en veille. Appele par le veilleur d'alimentation : on attend que le moteur
        ait tout eteint (Windows laisse quelques secondes)."""
        if not self.cfg['power_off'] or self.asleep: return
        log.info('%s : extinction des LED', why)
        done = threading.Event()

        def off():
            self.asleep = True
            try: self.lights_off()
            finally: done.set()
        with self.lock: self.pending.append(off)
        done.wait(4)

    def power_up(self, why):
        """Sortie de veille, ou arret annule : on reconnecte tout (les appareils ont pu etre reinitialises)."""
        if time.time() - self.wake_t < 5: return       # Windows annonce souvent la sortie de veille deux fois
        self.wake_t = time.time()
        log.info('%s : on rallume', why)

        def on():
            self.asleep = False; self.bus.disconnect()
        with self.lock: self.pending.append(on)

    # ---------------- effets ----------------
    def play(self, spec, vars=None, channel=None, force=False):
        ch = str(channel or spec.get('channel') or 'main')
        fx = Effect(spec, self.lay, vars, ch)
        cur = self.effects.get(ch)
        if cur and not force and cur.priority > fx.priority and cur.stop_t is None: return False
        self.effects[ch] = fx
        return True

    def stop(self, channel=None):
        now = time.time()
        for ch, fx in list(self.effects.items()):
            if channel in (None, '', ch):
                if fx.fade_out > 0 and fx.stop_t is None: fx.stop_t = now
                elif fx.fade_out <= 0: self.effects.pop(ch, None)

    # ---------------- notifications relayees par AyBar ----------------
    # Les notifications montrees par AyBar (dont WhatsApp Web, ouvert dans AyBar) arrivent toutes sous l'identifiant
    # d'AyBar. AyBar dit d'ou vient chacune (/notif/from) : sa couleur est celle de l'appli d'origine (regle de WhatsApp,
    # par exemple), ou a defaut la couleur proposee par AyBar avec le rythme de la regle d'AyBar. Sans regle pour l'une
    # ni pour l'autre, rien ne s'allume (comme avant). L'annonce et la notification arrivent a quelques ms d'ecart,
    # dans un ordre ou dans l'autre : chacune attend l'autre 3 s au plus.
    def aybar_rule(self, src):
        apps = self.cfg['notifications']['apps']
        base = next((apps[a] for a in AYBAR_IDS if a in apps), None)
        if src:
            if src['app'] in apps: return apps[src['app']]
            if base and src.get('color'): return {**base, "color": src['color'], "label": src.get('label') or base.get('label')}
        return base

    def aybar_show(self, src):
        rule = self.aybar_rule(src)
        if rule:
            with self.lock: self.notif_flash(rule)
            self.stats['last_notif'] = rule.get('label', 'AyBar')

    def aybar_notif(self):
        """Notification d'AyBar vue dans Windows."""
        src = self.notif_src
        if src and time.time() - src['t'] < 3:
            self.notif_src = None
            return self.aybar_show(src)
        self.aybar_seen = time.time()
        self.aybar_show(None)

    def notif_from(self, app, label='', color=''):
        """AyBar annonce l'origine de sa notification (avant ou juste apres l'avoir montree)."""
        src = {"app": app, "label": label, "color": color, "t": time.time()}
        self.seen_apps[app] = src['t']
        if label: self.seen_labels[app] = label
        if time.time() - self.aybar_seen < 3:   # deja montree (en couleur d'AyBar ou eteinte) : la bonne couleur prend la place
            self.aybar_seen = 0
            return self.aybar_show(src)
        self.notif_src = src

    def notif_flash(self, rule):
        times = int(rule.get('times', 2))
        if times <= 0: return
        per = float(rule.get('ms', 500))
        self.play({"name": "notification", "base": "black", "priority": -10, "fade_out": 250,
                   "steps": [{"type": "pulse", "color": rule['color'], "period": per, "min": 0.12, "ms": per * times}]},
                  channel='notif', force=True)

    # ---------------- flux direct ----------------
    def set_frame(self, body, ms):
        L = self.lay; N = L.n
        arr = np.zeros((N, 3), np.float32); m = np.zeros((N, 1), np.float32)
        frames = L.frame_devices()

        def put_dev(di, cols):
            o, n = L.offsets[di], L.devices[di]['n']
            if isinstance(cols, (str, list)) and (isinstance(cols, str) or (len(cols) == 3 and not isinstance(cols[0], (str, list)))):
                arr[o:o + n] = parse_color(cols)
            else:
                for i, c in enumerate(cols[:n]): arr[o + i] = parse_color(c)
            m[o:o + n] = 1

        if 'devices' in body:
            for sel, cols in body['devices'].items():
                for di in np.unique(L.dev[L.select(sel) > 0]): put_dev(int(di), cols)
        if 'colors' in body:
            cols = body['colors']
            if cols and isinstance(cols[0], list) and not (len(cols[0]) == 3 and isinstance(cols[0][0], (int, float))):
                for k, lst in enumerate(cols):
                    if k < len(frames): put_dev(frames[k], lst)
            elif len(cols) == N and N not in [L.devices[f]['n'] for f in frames]:
                for i, c in enumerate(cols): arr[i] = parse_color(c)
                m[:] = 1
            else:
                for f in frames: put_dev(f, cols)
        if 'zones' in body:
            for z, c in body['zones'].items():
                zm = L.zone(z)[:, None]; arr = arr * (1 - zm) + parse_color(c) * zm; m = np.maximum(m, zm)
        if 'color' in body:
            sel = L.select(body.get('device', body.get('strip', 'all')))[:, None]
            arr = arr * (1 - sel) + parse_color(body['color']) * sel; m = np.maximum(m, sel)
        if not m.any(): raise ValueError('frame : donne "colors", "devices", "zones" ou "color"')
        if 'strip' in body and 'color' not in body:
            sel = L.select(body['strip'])[:, None]; m = m * sel
        self.frame = (arr, time.time() + ms / 1000.0, m)

    def udp_frame(self, data):
        L = self.lay; N = L.n
        px = np.frombuffer(data, np.uint8)
        frames = L.frame_devices()
        arr = np.zeros((N, 3), np.float32); m = np.zeros((N, 1), np.float32)
        if px.size == N * 3:
            arr[:] = px.reshape(N, 3); m[:] = 1
        elif frames:
            n0 = L.devices[frames[0]]['n']
            # OpenRGB annonce parfois plus de LED que la bande n'en a : on accepte aussi le nombre reparti sur le plan
            used = sum(int(c) for _, c in (L.devices[frames[0]].get('place') or {}).get('segments') or [])
            if used and px.size in (used * 3, used * 6): n0 = min(used, n0)
            if px.size == n0 * 3:
                for f in frames:
                    o, n = L.offsets[f], L.devices[f]['n']; k = min(n, n0)
                    arr[o:o + k] = px.reshape(n0, 3)[:k]; m[o:o + k] = 1
            elif px.size == n0 * 3 * 2 and len(frames) >= 2:
                two = px.reshape(2, n0, 3)
                for j, f in enumerate(frames[:2]):
                    o, n = L.offsets[f], L.devices[f]['n']; k = min(n, n0)
                    arr[o:o + k] = two[j][:k]; m[o:o + k] = 1
            else:
                return
        else:
            return
        with self.lock: self.frame = (arr, time.time() + 0.5, m)

    # ---------------- etat ----------------
    def layout_info(self):
        L = self.lay; out = []; now = time.time()

        def conf(key, c):
            return {"alias": c['alias'], "role": c['role'], "color": c['color'], "brightness": c['brightness'],
                    "max_fps_set": c['max_fps'], "place": c['place'], "off_with_pc": c['off_with_pc'],
                    "on": c['on'], "hours": c['hours'], "notifs_when_off": c['notifs_when_off'], "warmth": c['warmth'], "speed": c['speed']}
        for di, d in enumerate(self.bus.devs):
            c = self.cfg.device(d.key); o = L.offsets[di]
            out.append(dict(conf(d.key, c), key=d.key, name=d.name, type=d.type, vendor=d.vendor, n=d.n, offset=o,
                            connected=d.answering(now) if hasattr(d, 'answering') else True,
                            max_fps=self.dev_fps[di] if di < len(self.dev_fps) else None, locked=getattr(d, 'locked', False),
                            dark_now=bool(self.dark[o]) if d.n and o < len(self.dark) else not c['on'],
                            leds=np.round(L.pos[o:o + d.n]).astype(int).tolist() if L.placed[o:o + d.n].any() else []))
        # appareils deja vus mais absents (debranches, eteints, ou pas encore trouves par OpenRGB) : on les montre
        here = {d.key for d in self.bus.devs}
        for key in self.cfg['devices']:
            if key in here or key.startswith('light|WiZ|'): continue
            typ, _, rest = key.partition('|'); name = rest.rpartition('|')[0] or rest
            c = self.cfg.device(key)
            out.append(dict(conf(key, c), key=key, name=c['name'] or name, type=typ, vendor='', n=0, offset=None,
                            connected=False, max_fps=None, locked=False, dark_now=not c['on'], leds=[]))
        return {"screens": [s.as_dict() for s in self.screens], "devices": out, "leds": L.n}

    def status(self):
        st = dict(self.stats)
        st.update(version=VERSION, connected=self.bus.client is not None, openrgb=self.bus.state,
                  devices=len(self.bus.devs), leds=self.lay.n, strips=len(self.bus.devs),
                  mode=self.cfg['mode'], profile=self.cfg['profile'], active_profile=self.active_profile(),
                  auto_cine=bool(self.cfg['auto_cine']), video_fullscreen=self.video_fs, video_app=self.video_exe,
                  brightness=self.cfg['brightness'], static_color=self.cfg['static_color'],
                  profiles={k: dict(PROFILES_DEFAULT.get(k, {}), **v) for k, v in self.cfg['profiles'].items()},
                  black_threshold=self.cfg['ambilight']['black_threshold'],
                  source=self.cfg['ambilight']['source'], tiktok_zone=self.cfg['ambilight']['tiktok_zone'],
                  theme=self.cfg['theme'], scheme=color_scheme(self.cfg['theme']), rivals=rival_apps(),
                  playing=[{"channel": ch, "name": fx.name} for ch, fx in self.effects.items()],
                  streaming=self.frame is not None, notifications=self.cfg['notifications'],
                  autostart=bool(self.cfg['autostart']), power_off=bool(self.cfg['power_off']),
                  favorite_colors=self.cfg['favorite_colors'], auto_update=bool(self.cfg['updates'].get('auto_check', True)),
                  update=(self.updater.info() if self.updater else None))
        return st

    # ---------------- veilleurs ----------------
    def watch_video(self):
        while self.running:
            try:
                if self.cfg['auto_cine'] and self.cfg['mode'] == 'ambilight':
                    exe = foreground_fullscreen_exe()
                    fs = exe is not None and exe in [a.lower() for a in self.cfg['video_apps']]
                    if fs != self.video_fs: log.info('video plein ecran : %s (%s)', fs, exe)
                    self.video_fs, self.video_exe = fs, (exe if fs else None)
                else:
                    self.video_fs = False; self.video_exe = None
            except Exception as e:
                log.warning('video : %s', e)
            time.sleep(1.5)

    def watch_screens(self):
        while self.running:
            time.sleep(5)
            try:
                s = list_screens()
                if [x.as_dict() for x in s] != [x.as_dict() for x in self.screens]:
                    log.info('ecrans changes : %s', [x.name for x in s])
                    with self.lock:
                        self.screens = s; self.grab.release(); self.grab.map = None; self.rebuild()
            except Exception as e:
                log.warning('ecrans : %s', e)

    def watch_notifs(self):
        p = os.path.join(os.environ.get('LOCALAPPDATA', ''), r'Microsoft\Windows\Notifications\wpndatabase.db')
        last = None
        while self.running:
            try:
                nc = self.cfg['notifications']
                if nc.get('enabled') and os.path.exists(p):
                    con = sqlite3.connect(f'file:{p}?mode=ro', uri=True, timeout=2)
                    try:
                        if last is None:
                            last = con.execute("select coalesce(max(Id),0) from Notification").fetchone()[0]; rows = []
                        else:
                            rows = con.execute("select n.Id, h.PrimaryId from Notification n join NotificationHandler h "
                                               "on h.RecordId=n.HandlerId where n.Type='toast' and n.Id > ? order by n.Id",
                                               (last,)).fetchall()
                    finally:
                        con.close()
                    for nid, app in rows:
                        last = max(last, nid)
                        self.seen_apps[app] = time.time()
                        if app in AYBAR_IDS:
                            self.aybar_notif()
                            continue
                        rule = nc['apps'].get(app)
                        if rule:
                            with self.lock: self.notif_flash(rule)
                            self.stats['last_notif'] = rule.get('label', app)
            except Exception as e:
                log.warning('notif : %s', e)
            time.sleep(0.7)
