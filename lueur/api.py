# SPDX-License-Identifier: GPL-3.0-or-later
"""API HTTP locale (127.0.0.1 seulement) + recepteur UDP."""
import base64, ipaddress, json, os, re, socket, threading, logging
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
from urllib.parse import urlparse, parse_qs
import numpy as np
from . import paths, system
from .config import PROFILES_DEFAULT, PROFILE_KEYS, SPEEDS
from .effects import LAYER_TYPES, parse_color, to_hex, fx_list, fx_load, fx_save, fx_delete
from .devices import wiz_can_control, wiz_find
from .engine import ROLES
from .layout import default_frame
from .capture import find_video

log = logging.getLogger('api')
STATIC = {'.html': 'text/html', '.woff2': 'font/woff2', '.json': 'application/json', '.svg': 'image/svg+xml',
          '.md': 'text/markdown', '.png': 'image/png', '.ico': 'image/x-icon', '.js': 'text/javascript', '.css': 'text/css'}
POST_ONLY = {'/quit', '/pc-components', '/update/install', '/open-data', '/effects/save', '/effects/delete',
             '/device/set', '/device/forget', '/settings', '/theme', '/tiktok/zone', '/tiktok/detect', '/capture/thumb',
             '/favorites', '/wiz/find', '/wiz/add', '/wiz/remove'}
WIZ_LOCKED = ("Ampoule ajoutée, mais elle refuse les commandes de Lueur. Dans l'appli WiZ, ouvre Paramètres, "
              "puis Sécurité, et active « Autoriser tous les contrôles ».")
WIZ_HELP = ("Aucune ampoule n'a répondu. Vérifie qu'elle est allumée, sur la même box que le PC, et que "
            "« Autoriser la communication locale » et « Autoriser tous les contrôles » sont activés dans l'appli WiZ (Paramètres, puis Sécurité).")
ALLOWED_ORIGINS = re.compile(r'^(null|https?://(127\.0\.0\.1|localhost)(:\d+)?)$')


def truthy(v): return str(v).lower() in ('1', 'true', 'on', 'oui', 'yes')


def screen_image(H):
    """Derniere image captee de l'ecran qui a des LED (reduite)."""
    for si in H.groups:
        img = H.grab.last.get(H.screens[si].name)
        if img is not None: return img
    raise ValueError("Pas d'image de l'ecran : mets la source sur Ecran et place une bande autour de l'ecran.")


def act(H, path, q, body):
    """Execute une route. Renvoie (code, dict)."""
    def g(k, d=None):
        if k in body: return body[k]
        return (q.get(k) or [d])[0]

    def num(k, d=None):
        v = g(k, d); return None if v is None else float(v)
    cfg = H.cfg; save = True; relayout = False
    path = path.rstrip('/') or '/'
    # ampoules WiZ : on attend leur reponse sur le reseau, donc hors du verrou (le moteur continue)
    if path == '/wiz/find':
        have = {b['mac'] for b in cfg['wiz']}
        found = wiz_find()
        if not found: raise ValueError(WIZ_HELP)
        return 200, {"bulbs": [{"mac": m, "ip": ip, "added": m in have} for m, ip in sorted(found.items())]}
    if path == '/wiz/add':
        ip, mac = str(g('ip') or '').strip(), g('mac')
        if not mac:
            try: ipaddress.IPv4Address(ip)
            except ValueError: raise ValueError("Adresse IP invalide. Écris-la comme 192.168.1.20.")
            mac = next(iter(wiz_find(1.5, ip=ip)), None)
            if not mac: raise ValueError(WIZ_HELP)
        locked = not wiz_can_control(ip)
        with H.lock:
            cfg['wiz'] = [b for b in cfg['wiz'] if b['mac'] != mac] + [{"mac": mac, "ip": ip, "name": ""}]
            cfg.save()
            H.pending.append(lambda: (H.bus.load_wiz(), H.rebuild()))
            return 200, {"added": mac, "locked": locked, "message": WIZ_LOCKED if locked else ''}
    with H.lock:
        if path == '/mode':
            m = g('name') or g('m')
            m = {'ecran': 'ambilight', 'couleur': 'static', 'eteint': 'off'}.get(m, m)
            if m not in ('ambilight', 'static', 'off', 'manual'): raise ValueError('mode : ambilight, static, off ou manual')
            cfg['mode'] = m
        elif path == '/profile':
            p = g('name')
            if p not in cfg['profiles']: raise ValueError('profil : leger, equilibre ou cine')
            cfg['profile'] = p; cfg['mode'] = 'ambilight'
        elif path == '/auto':
            cfg['auto_cine'] = truthy(g('on', '1'))
        elif path == '/toggle':
            cfg['mode'] = 'off' if cfg['mode'] != 'off' else cfg.get('_last_mode', 'ambilight')
        elif path == '/color':
            cfg['static_color'] = to_hex(parse_color(g('hex') or g('c') or g('color')))
            if not truthy(g('keep_mode', '0')): cfg['mode'] = 'static'
        elif path == '/brightness':
            cfg['brightness'] = max(0, min(100, int(num('v', 100))))
        elif path == '/set':
            name = g('profile') or H.active_profile()
            if name not in cfg['profiles']: raise ValueError('profil inconnu')
            pr = cfg['profiles'][name]
            for k in PROFILE_KEYS:
                if g(k) is not None: pr[k] = int(num(k)) if k in ('fps', 'step') else num(k)
            if g('black_threshold') is not None: cfg['ambilight']['black_threshold'] = num('black_threshold')
        elif path == '/theme':
            if g('name') not in ('auto', 'aybar', 'light', 'dark'): raise ValueError('theme : auto, aybar, light ou dark')
            cfg['theme'] = g('name')
        elif path == '/source':
            if g('name') not in ('pc', 'tiktok'): raise ValueError('source : pc ou tiktok')
            cfg['ambilight']['source'] = g('name'); cfg['mode'] = 'ambilight'
        elif path == '/tiktok/zone':
            z = [max(0.0, min(1.0, float(v))) for v in (g('zone') or [])]
            if len(z) != 4 or z[2] - z[0] < .05 or z[3] - z[1] < .05: raise ValueError('zone : [gauche, haut, droite, bas] entre 0 et 1')
            cfg['ambilight']['tiktok_zone'] = [round(v, 4) for v in z]
        elif path == '/tiktok/detect':
            z = find_video(screen_image(H))
            if z is None: raise ValueError("Aucune video trouvee a l'ecran. Lance ta video puis recommence.")
            if z[2] - z[0] < .05 or z[3] - z[1] < .05: raise ValueError('La zone trouvee est trop petite.')
            cfg['ambilight']['tiktok_zone'] = z
        elif path == '/capture/thumb':
            img = screen_image(H); k = max(1, img.shape[1] // 320); t = np.ascontiguousarray(img[::k, ::k])
            return 200, {"w": t.shape[1], "h": t.shape[0], "rgb": base64.b64encode(t.tobytes()).decode()}
        elif path == '/reset_profile':
            name = g('name') or H.active_profile()
            cfg['profiles'][name] = dict(PROFILES_DEFAULT.get(name, {}))
        # ---------- appareils ----------
        elif path == '/layout':
            return 200, H.layout_info()
        elif path == '/device/set':
            key = g('key')
            if key not in [d.key for d in H.bus.devs] and key not in cfg['devices']: raise ValueError('appareil inconnu')
            kw = {}
            if g('role') is not None:
                if g('role') not in ROLES: raise ValueError('role : sync, color, effects ou off')
                kw['role'] = g('role')
            if g('alias') is not None: kw['alias'] = str(g('alias'))[:40]
            if g('color') is not None: kw['color'] = to_hex(parse_color(g('color')))
            if g('brightness') is not None: kw['brightness'] = max(0, min(100, int(num('brightness'))))
            if g('off_with_pc') is not None: kw['off_with_pc'] = truthy(g('off_with_pc'))
            if g('on') is not None: kw['on'] = truthy(g('on'))
            if g('speed') is not None:
                if g('speed') not in SPEEDS: raise ValueError('speed : doux, normal ou vif')
                kw['speed'] = g('speed')
            if g('warmth') is not None: kw['warmth'] = max(-100, min(100, int(num('warmth'))))
            if g('notifs_when_off') is not None: kw['notifs_when_off'] = truthy(g('notifs_when_off'))
            if 'hours' in body or g('hours') is not None:
                hr = body.get('hours') if 'hours' in body else g('hours')
                if hr in (None, '', 'none'): kw['hours'] = None
                else:
                    hr = {"from": str(hr.get('from', '')), "to": str(hr.get('to', ''))} if isinstance(hr, dict) else None
                    if not hr or not all(re.fullmatch(r'([01]\d|2[0-3]):[0-5]\d', v) for v in hr.values()):
                        raise ValueError('heures : {"from": "20:00", "to": "07:00"}')
                    kw['hours'] = hr
            if g('max_fps') is not None: kw['max_fps'] = max(1, min(60, int(num('max_fps')))) if g('max_fps') not in ('', 'auto') else None
            if 'place' in body or g('place') is not None:
                pl = body['place'] if 'place' in body else g('place')
                if pl == 'auto-frame':
                    dev = next((d for d in H.bus.devs if d.key == key), None)
                    kw['place'] = default_frame(g('screen') or H.lay.primary.name, dev.n if dev else 54)
                elif pl in (None, '', 'none'):
                    kw['place'] = None
                elif isinstance(pl, dict):
                    if pl.get('kind') == 'frame':
                        for sd in pl.get('segments') or []:
                            if sd[0] not in ('left', 'top', 'right', 'bottom') or int(sd[1]) < 0: raise ValueError('segment invalide')
                        dev = next((d for d in H.bus.devs if d.key == key), None)
                        if dev and sum(int(sd[1]) for sd in pl.get('segments') or []) > dev.n:
                            raise ValueError(f"trop de LED reparties : l'appareil en a {dev.n}")
                    elif pl.get('kind') == 'spot':
                        for k2 in ('x', 'y', 'w', 'h'): float(pl.get(k2, 0))
                    else:
                        raise ValueError('place.kind : frame ou spot')
                    kw['place'] = pl
                else:
                    raise ValueError('placement invalide')
            cfg.set_device(key, **kw); relayout = True
        elif path == '/device/forget':
            cfg['devices'].pop(g('key'), None); relayout = True
        elif path == '/device/identify':
            key = g('key')
            H.play({"name": "identifier", "base": "black", "priority": 50, "device": key,
                    "steps": [{"type": "solid", "color": "ffffff", "ms": 4000} if truthy(g('white', '')) else
                              {"type": "pulse", "color": g('color', 'ff6b45'), "period": 500, "min": 0.05, "ms": 2000}]},
                   channel='identify', force=True); save = False
        elif path == '/devices/rescan':
            H.pending.append(H.bus.rescan)
            H.pending.append(lambda: setattr(H.bus, 'count_t', 0))
            save = False
        elif path == '/wiz/remove':
            key = g('key')
            cfg['wiz'] = [b for b in cfg['wiz'] if f"light|WiZ|{b['mac']}" != key]
            cfg['devices'].pop(key, None)
            H.pending.append(lambda: (H.bus.load_wiz(), H.rebuild()))
        # ---------- effets ----------
        elif path == '/play':
            spec = body.get('effect') if isinstance(body.get('effect'), dict) else None
            if spec is None and ('steps' in body or 'type' in body or 'layers' in body): spec = body
            if spec is None: spec = fx_load(g('name'))
            vars = dict(body.get('vars') or {})
            for k, v in q.items():
                if k not in ('name', 'channel', 'force'): vars[k] = v[0]
            ok = H.play(spec, vars, g('channel'), truthy(g('force', '0')))
            save = False
            if not ok: return 409, {"error": "un effet plus prioritaire joue deja sur ce canal", "played": False}
        elif path == '/stop':
            H.stop(g('channel')); save = False
        elif path == '/effects':
            return 200, {"effects": fx_list()}
        elif path == '/effects/get':
            return 200, fx_load(g('name'))
        elif path == '/effects/save':
            spec = body.get('effect') if isinstance(body.get('effect'), dict) else body
            return 200, {"saved": fx_save(spec, g('name') or spec.get('name'), H.lay)}
        elif path == '/effects/delete':
            return 200, {"deleted": fx_delete(g('name'))}
        elif path == '/frame':
            H.set_frame(body if body else {k: v[0] for k, v in q.items()}, float(g('ms', 1000))); save = False
        elif path == '/flash':
            c = g('hex') or g('c') or g('color') or 'ff0000'; ms = float(g('ms', 150)); times = int(num('times', 3))
            H.play({"name": "flash", "base": "black", "priority": 1, "device": g('device', 'all'),
                    "steps": [{"type": "strobe", "color": c, "period": ms, "min": 0.15, "ms": ms * 2 * times}]},
                   channel=g('channel', 'flash'), force=True); save = False
        elif path == '/hold':
            c = g('hex') or g('c') or g('color') or 'ffffff'; anim = g('anim', 'solid')
            lay = {"type": anim if anim in LAYER_TYPES else 'solid', "color": c, "period": num('period', 800),
                   "duration": num('period', 2000) if anim == 'charge' else 0, "ms": num('ms', 0)}
            H.play({"name": "hold", "device": g('device', 'all'), "steps": [lay]}, channel=g('channel', 'main'), force=True); save = False
        elif path == '/clear':
            H.effects.clear(); H.frame = None; save = False
        # ---------- notifications ----------
        elif path == '/notif/enable':
            cfg['notifications']['enabled'] = truthy(g('on', '1'))
        elif path == '/notif/set':
            app = g('app')
            if not app: raise ValueError('app manquante')
            rule = cfg['notifications']['apps'].setdefault(app, {"label": g('label') or app, "times": 2, "color": "ff6b45"})
            if g('color'): rule['color'] = to_hex(parse_color(g('color')))
            if g('times') is not None: rule['times'] = max(0, min(10, int(num('times'))))
            if g('label'): rule['label'] = str(g('label'))[:40]
        elif path == '/notif/remove':
            cfg['notifications']['apps'].pop(g('app'), None)
        elif path == '/notif/test':
            rule = cfg['notifications']['apps'].get(g('app')) or {"color": "ff6b45", "times": 2}
            H.notif_flash(rule); save = False
        elif path == '/notif/from':
            app = str(g('app') or '')[:120]
            if not app: raise ValueError('app manquante')
            c = g('color')
            H.notif_from(app, str(g('label') or '')[:40], to_hex(parse_color(c)) if c else ''); save = False
        elif path == '/notif/seen':
            seen = H.seen_apps
            return 200, {"apps": sorted(seen, key=lambda a: -seen[a]), "labels": H.seen_labels}
        # ---------- systeme ----------
        elif path == '/preview':
            o = np.clip(H.out, 0, 255).astype(np.uint8)
            hexs = o.tobytes().hex()
            fr = H.lay.frame_devices()
            seg = lambda k: (hexs[H.lay.offsets[fr[k]] * 6:(H.lay.offsets[fr[k]] + H.lay.devices[fr[k]]['n']) * 6] if len(fr) > k else '')
            return 200, {"colors": hexs, "outer": seg(0), "inner": seg(1)}
        elif path == '/settings':
            if g('autostart') is not None:
                cfg['autostart'] = truthy(g('autostart')); system.set_autostart(cfg['autostart'])
            if g('auto_update') is not None: cfg['updates']['auto_check'] = truthy(g('auto_update'))
            if g('power_off') is not None: cfg['power_off'] = truthy(g('power_off'))
        elif path == '/favorites':
            fav = cfg['favorite_colors']
            if g('add'):
                c = to_hex(parse_color(g('add')))
                if c not in fav: fav.append(c); del fav[:-24]
            if g('remove'):
                c = to_hex(parse_color(g('remove')))
                if c in fav: fav.remove(c)
        elif path == '/pc-components':
            save = False
            return 200, {"started": system.enable_pc_components()}
        elif path == '/update/check':
            if not H.updater: raise ValueError('mises a jour indisponibles')
            return 200, H.updater.check(force=True)
        elif path == '/update/install':
            if not H.updater: raise ValueError('mises a jour indisponibles')
            return 200, H.updater.install()
        elif path == '/open-data':
            os.startfile(paths.DATA); save = False
        elif path == '/quit':
            H.running = False; save = False
            return 200, {"quit": True}
        elif path in ('/status', '/'):
            save = False
        else:
            return 404, {"error": f"route inconnue : {path} (voir /doc)"}
        if cfg['mode'] != 'off': cfg['_last_mode'] = cfg['mode']
        if relayout: H.rebuild()
        if save: cfg.save()
        return 200, H.status()


def make_handler(H):
    class Handler(BaseHTTPRequestHandler):
        server_version = 'Lueur'

        def log_message(self, *a): pass

        def _cors(self):
            o = self.headers.get('Origin')
            if o and ALLOWED_ORIGINS.match(o):
                self.send_header('Access-Control-Allow-Origin', o)
                self.send_header('Access-Control-Allow-Headers', 'Content-Type')

        def _send(self, code, body, ctype='application/json'):
            b = body.encode('utf-8') if isinstance(body, str) else body
            self.send_response(code)
            self.send_header('Content-Type', ctype + ('; charset=utf-8' if ctype.startswith(('text', 'application/json')) else ''))
            self._cors()
            self.send_header('Cache-Control', 'no-store'); self.send_header('Content-Length', str(len(b)))
            self.send_header('X-Content-Type-Options', 'nosniff')
            self.end_headers(); self.wfile.write(b)

        def do_OPTIONS(self): self._send(204, b'')

        def _static(self, path):
            if path == '/doc': p = paths.DOC_PATH
            else:
                rel = 'index.html' if path in ('/', '/index.html') else path.lstrip('/')
                if not re.fullmatch(r'(index\.html|icons\.json|logo\.svg|lueur\.png|fonts/[\w\-]+\.woff2)', rel): return False
                p = os.path.join(paths.UI_DIR, rel)
            if not os.path.exists(p): return False
            with open(p, 'rb') as f: data = f.read()
            self._send(200, data, STATIC.get(os.path.splitext(p)[1], 'application/octet-stream')); return True

        def _api(self, body):
            u = urlparse(self.path)
            # protection : une page web ouverte dans le navigateur ne peut pas piloter Lueur en douce
            o = self.headers.get('Origin')
            if (o and not ALLOWED_ORIGINS.match(o)) or self.headers.get('Sec-Fetch-Site') in ('cross-site', 'same-site'):
                return self._send(403, json.dumps({"error": "origine refusee"}))
            if self.command == 'GET' and u.path.rstrip('/') in POST_ONLY:
                return self._send(405, json.dumps({"error": "cette route demande un POST"}))
            if self.command == 'GET' and self._static(u.path): return
            try:
                code, data = act(H, u.path, parse_qs(u.query), body)
            except Exception as e:
                code, data = 400, {"error": str(e)}
            self._send(code, json.dumps(data, ensure_ascii=False, default=lambda o: o.tolist() if hasattr(o, 'tolist') else str(o)))

        def do_GET(self): self._api({})

        def do_POST(self):
            n = int(self.headers.get('Content-Length') or 0)
            if n > 1_000_000: return self._send(413, json.dumps({"error": "corps trop gros"}))
            body = {}
            if n:
                raw = self.rfile.read(n)
                try: body = json.loads(raw or b'{}')
                except Exception as e: return self._send(400, json.dumps({"error": f"JSON invalide : {e}"}))
                if not isinstance(body, dict): body = {"colors": body} if isinstance(body, list) else {}
            self._api(body)
    return Handler


def serve(H):
    srv = ThreadingHTTPServer(('127.0.0.1', H.cfg['api_port']), make_handler(H))
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True, name='http').start()
    return srv


def udp_listener(H):
    """Paquet : 'L' + RGB (taille d'une bande, de 2 bandes, ou de toutes les LED). Reste affiche 500 ms."""
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(('127.0.0.1', H.cfg['udp_port']))
    while H.running:
        try:
            data, _ = s.recvfrom(65535)
            if data[:1] == b'L': H.udp_frame(data[1:])
        except Exception as e:
            log.warning('udp : %s', e)
