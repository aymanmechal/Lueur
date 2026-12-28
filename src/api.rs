// SPDX-License-Identifier: GPL-3.0-or-later
//! API locale : HTTP sur 127.0.0.1:6743 et images UDP sur 127.0.0.1:6744. Voir docs/API-LEDS.md.
use crate::{
    ambilight,
    color::{self, to_hex},
    config::{Hours, Place, Profile, ROLES, Rule, WizBulb},
    devices::wiz,
    effects::{self, number},
    engine::{Command, Hub, State},
    layout::SIDES,
    paths, system, updater,
};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    io::Read,
    net::{Ipv4Addr, UdpSocket},
    sync::Arc,
    thread,
};
use tiny_http::{Header, Method, Request, Response, Server};

const MAX_BODY: u64 = 1_000_000;

/// Routes refusees en GET : elles modifient, effacent, ou lisent l'ecran.
const POST_ONLY: [&str; 19] = [
    "/quit", "/pc-components", "/update/install", "/open-data", "/effects/save", "/effects/delete", "/device/set", "/device/forget",
    "/settings", "/theme", "/tiktok/zone", "/tiktok/detect", "/capture/thumb", "/capture/image", "/favorites", "/wiz/find", "/wiz/add",
    "/wiz/remove", "/devices/all",
];

const WIZ_LOCKED: &str = "Ampoule ajoutée, mais elle refuse les commandes de Lueur. Dans l'appli WiZ, ouvre Paramètres, puis Sécurité, \
    et active « Autoriser tous les contrôles ».";
const WIZ_HELP: &str = "Aucune ampoule n'a répondu. Vérifie qu'elle est allumée, sur la même box que le PC, et que « Autoriser la \
    communication locale » et « Autoriser tous les contrôles » sont activés dans l'appli WiZ (Paramètres, puis Sécurité).";

type Reply = Result<Value, (u16, String)>;

/// Parametres d'une requete : le corps JSON d'abord, puis l'adresse.
struct Args {
    body: Map<String, Value>,
    query: Vec<(String, String)>,
}

impl Args {
    fn get(&self, k: &str) -> Option<Value> {
        self.body.get(k).filter(|v| !v.is_null()).cloned().or_else(|| self.query.iter().find(|q| q.0 == k).map(|q| json!(q.1)))
    }

    fn text(&self, k: &str) -> Option<String> {
        self.get(k).map(|v| v.as_str().map_or_else(|| v.to_string(), String::from))
    }

    fn need(&self, k: &str) -> Result<String, String> {
        self.text(k).filter(|t| !t.is_empty()).ok_or_else(|| format!("« {k} » manque"))
    }

    fn num(&self, k: &str) -> Result<Option<f64>, String> {
        self.get(k).map(|v| number(&v).ok_or_else(|| format!("« {k} » n'est pas un nombre"))).transpose()
    }

    fn flag(&self, k: &str) -> Option<bool> {
        self.text(k).map(|t| matches!(t.to_lowercase().as_str(), "1" | "true" | "on" | "oui" | "yes"))
    }

    fn color(&self, names: &[&str]) -> Result<Option<String>, String> {
        names.iter().find_map(|k| self.get(k)).map(|v| color::parse(&v).map(to_hex)).transpose()
    }

    fn one_of(&self, k: &str, allowed: &[&str]) -> Result<Option<String>, String> {
        match self.text(k) {
            Some(v) if !allowed.contains(&v.as_str()) => Err(format!("{k} : {}", allowed.join(", "))),
            v => Ok(v),
        }
    }
}

fn percent(v: f64) -> u32 {
    v.clamp(0.0, 100.0) as u32
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Execute une route.
fn act(hub: &Arc<Hub>, path: &str, a: &Args) -> Reply {
    let bad = |e: String| (400, e);
    // routes qui attendent le reseau : jamais avec le verrou, sinon les LED se figent
    match path {
        "/wiz/find" => return find_bulbs(hub).map_err(bad),
        "/wiz/add" => return add_bulb(hub, a).map_err(bad),
        "/update/check" => return Ok(json!(updater::check(hub))),
        "/update/install" => return updater::install(hub).map(|s| json!(s)).map_err(bad),
        "/pc-components" => return system::enable_pc_components().map(|ok| json!({"started": ok})).map_err(bad),
        "/open-data" => { system::open(&paths::data().to_string_lossy()); return Ok(json!({"opened": true})) }
        "/quit" => { hub.quit(); return Ok(json!({"quit": true})) }
        _ => {}
    }
    let now = hub.now();
    let mut s = hub.lock();
    // routes qui repondent autre chose que l'etat
    match path {
        "/layout" => return Ok(layout_info(&s)),
        "/preview" => return Ok(preview(&s)),
        "/effects" => return Ok(json!({"effects": effects::list()})),
        "/effects/get" => return a.need("name").and_then(|n| effects::load(&n)).map_err(bad),
        "/effects/delete" => return a.need("name").and_then(|n| effects::delete(&n)).map(|n| json!({"deleted": n})).map_err(bad),
        "/effects/save" => {
            let spec = a.body.get("effect").filter(|e| e.is_object()).cloned().unwrap_or_else(|| json!(a.body));
            let name = a.need("name").or_else(|_| spec["name"].as_str().map(String::from).ok_or("« name » manque".to_string()));
            return name.and_then(|n| effects::save(&spec, &n, &s.layout)).map(|n| json!({"saved": n})).map_err(bad);
        }
        "/notif/seen" => {
            let mut seen: Vec<_> = s.notifs.seen.iter().collect();
            seen.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
            let labels: HashMap<_, _> = seen.iter().filter(|x| !x.1.1.is_empty()).map(|x| (x.0, &x.1.1)).collect();
            return Ok(json!({"apps": seen.iter().map(|x| x.0).collect::<Vec<_>>(), "labels": labels}));
        }
        "/capture/thumb" => {
            let (w, h, rgb) = thumb(&s).map_err(bad)?;
            return Ok(json!({"w": w, "h": h, "rgb": base64(&rgb)}));
        }
        _ => {}
    }
    let saved = change(&mut s, path, a, now)?;
    if saved {
        s.cfg.save();
    }
    hub.changed(&mut s);
    Ok(status(&mut s, now))
}

/// Routes qui changent quelque chose. Renvoie vrai s'il faut enregistrer les reglages.
fn change(s: &mut State, path: &str, a: &Args, now: f64) -> Result<bool, (u16, String)> {
    let bad = |e: String| (400, e);
    let play = |s: &mut State, spec: Value, channel: &str| s.play(&spec, &Map::new(), Some(channel), true, now).map(|_| false).map_err(bad);
    match path {
        "/" | "/status" => return Ok(false),
        // ---------- ambiance ----------
        "/mode" => {
            let m = a.need("name").or_else(|_| a.need("m")).map_err(bad)?;
            let m = match m.as_str() { "ecran" => "ambilight", "couleur" => "static", "eteint" => "off", m => m };
            if !["ambilight", "static", "off", "manual"].contains(&m) {
                return Err(bad("mode : ambilight, static, off ou manual".into()));
            }
            s.cfg.set_mode(m);
        }
        "/toggle" => {
            let m = if s.cfg.mode == "off" { s.cfg.last_mode.clone() } else { "off".into() };
            s.cfg.set_mode(&m);
        }
        "/profile" => {
            s.cfg.profile = profile_name(s, a, "name").map_err(bad)?;
            s.cfg.set_mode("ambilight");
        }
        "/auto" => s.cfg.auto_cine = a.flag("on").unwrap_or(true),
        "/color" => {
            s.cfg.static_color = a.color(&["hex", "c", "color"]).map_err(bad)?.ok_or_else(|| bad("« hex » manque".into()))?;
            if !a.flag("keep_mode").unwrap_or(false) {
                s.cfg.set_mode("static");
            }
        }
        "/brightness" => s.cfg.brightness = percent(a.num("v").map_err(bad)?.unwrap_or(100.0)),
        "/set" => {
            let name = profile_name(s, a, "profile").map_err(bad)?;
            let n = |k: &str| a.num(k).map_err(bad);
            let mut p = s.cfg.profile_of(&name);
            if let Some(v) = n("fps")? { p.fps = v.clamp(5.0, 60.0) as u32; }
            if let Some(v) = n("smoothing")? { p.smoothing = v.clamp(0.0, 0.95); }
            if let Some(v) = n("saturation")? { p.saturation = v.clamp(0.0, 4.0); }
            if let Some(v) = n("depth")? { p.depth = v.clamp(0.02, 0.5); }
            if let Some(v) = n("gamma")? { p.gamma = v.clamp(1.0, 4.0); }
            if let Some(v) = n("black_threshold")? { s.cfg.ambilight.black_threshold = v.clamp(0.0, 80.0); }
            s.cfg.profiles.insert(name, p);
        }
        "/reset_profile" => {
            let name = profile_name(s, a, "name").map_err(bad)?;
            s.cfg.profiles.insert(name.clone(), Profile::default_for(&name));
        }
        "/theme" => s.cfg.theme = a.one_of("name", &["auto", "aybar", "light", "dark"]).map_err(bad)?.unwrap_or("auto".into()),
        "/source" => {
            s.cfg.ambilight.source = a.one_of("name", &["pc", "tiktok"]).map_err(bad)?.unwrap_or("pc".into());
            s.cfg.set_mode("ambilight");
        }
        "/screen" => {
            let want = a.text("id").or_else(|| a.text("name")).unwrap_or_default();
            s.cfg.ambilight.screen = if ["", "auto"].contains(&want.as_str()) {
                String::new()
            } else {
                let found = s.screens.iter().find(|x| [&x.id, &x.name, &x.label, &x.model].contains(&&want));
                found.map(|x| x.id.clone()).ok_or_else(|| bad("écran inconnu : prends un « id » de /layout, ou « auto »".into()))?
            };
            s.relayout();
        }
        "/tiktok/zone" => {
            let z: Vec<f64> = a.get("zone").and_then(|z| z.as_array()?.iter().map(|v| Some(number(v)?.clamp(0.0, 1.0))).collect()).unwrap_or_default();
            s.cfg.ambilight.tiktok_zone = zone(z).map_err(bad)?;
        }
        "/tiktok/detect" => {
            thumb(s).map_err(bad)?;
            let z = ambilight::find_video(&s.thumb).ok_or_else(|| bad("Aucune vidéo trouvée à l'écran. Lance ta vidéo puis recommence.".into()))?;
            s.cfg.ambilight.tiktok_zone = zone(z.to_vec()).map_err(|_| bad("La zone trouvée est trop petite.".into()))?;
        }
        // ---------- appareils ----------
        "/device/set" => set_device(s, a).map_err(bad)?,
        "/devices/all" => {
            let on = a.flag("on").unwrap_or(true);
            for d in &s.devs {
                s.cfg.devices.entry(d.key.clone()).or_default();
            }
            s.cfg.devices.values_mut().for_each(|d| d.on = on);
            s.relayout();
        }
        "/device/forget" => {
            s.cfg.devices.remove(&a.need("key").map_err(bad)?);
            s.relayout();
        }
        "/device/identify" => {
            let step = if a.flag("white").unwrap_or(false) {
                json!({"type": "solid", "color": "ffffff", "ms": 4000})
            } else {
                json!({"type": "pulse", "color": a.get("color").unwrap_or(json!("ff6b45")), "period": 500, "min": 0.05, "ms": 2000})
            };
            let key = a.need("key").map_err(bad)?;
            return play(s, json!({"name": "identifier", "base": "black", "priority": 50, "full": true, "device": key, "steps": [step]}), "identify");
        }
        "/devices/rescan" => {
            s.commands.push(Command::Rescan);
            return Ok(false);
        }
        "/wiz/remove" => {
            let key = a.need("key").map_err(bad)?;
            s.cfg.wiz.retain(|b| wiz::Bulb::key(&b.mac) != key);
            s.cfg.devices.remove(&key);
            s.commands.push(Command::Bulbs);
        }
        // ---------- effets ----------
        "/play" => {
            let spec = match a.body.get("effect") {
                Some(e) if e.is_object() => e.clone(),
                _ if ["steps", "type", "layers"].iter().any(|k| a.body.contains_key(*k)) => json!(a.body),
                _ => a.need("name").and_then(|n| effects::load(&n)).map_err(bad)?,
            };
            let mut vars = a.body.get("vars").and_then(Value::as_object).cloned().unwrap_or_default();
            vars.extend(a.query.iter().filter(|q| !["name", "channel", "force"].contains(&q.0.as_str())).map(|q| (q.0.clone(), json!(q.1))));
            let played = s.play(&spec, &vars, a.text("channel").as_deref(), a.flag("force").unwrap_or(false), now).map_err(bad)?;
            return if played { Ok(false) } else { Err((409, "un effet plus prioritaire joue déjà sur ce canal".into())) };
        }
        "/stop" => {
            s.stop(a.text("channel").as_deref(), now);
            return Ok(false);
        }
        "/clear" => {
            s.effects.clear();
            s.frame = None;
            return Ok(false);
        }
        "/frame" => {
            let ms = a.num("ms").map_err(bad)?.unwrap_or(1000.0);
            let from_query = a.query.iter().map(|q| (q.0.clone(), json!(q.1))).collect();
            s.set_frame(if a.body.is_empty() { &from_query } else { &a.body }, ms, now).map_err(bad)?;
            return Ok(false);
        }
        "/flash" => {
            let (ms, times) = (a.num("ms").map_err(bad)?.unwrap_or(150.0).max(50.0), a.num("times").map_err(bad)?.unwrap_or(3.0).clamp(1.0, 50.0));
            let c = a.color(&["hex", "c", "color"]).map_err(bad)?.unwrap_or("ff0000".into());
            let step = json!({"type": "strobe", "color": c, "period": ms, "min": 0.15, "ms": ms * 2.0 * times.floor()});
            let fx = json!({"name": "flash", "base": "black", "priority": 1, "device": a.get("device"), "steps": [step]});
            return play(s, fx, &a.text("channel").unwrap_or("flash".into()));
        }
        "/hold" => {
            let anim = a.text("anim").filter(|t| effects::is_kind(t)).unwrap_or("solid".into());
            let period = a.num("period").map_err(bad)?;
            let c = a.color(&["hex", "c", "color"]).map_err(bad)?.unwrap_or("ffffff".into());
            let step = json!({"type": anim, "color": c, "period": period.unwrap_or(800.0), "ms": a.num("ms").map_err(bad)?.unwrap_or(0.0),
                "duration": if anim == "charge" { period.unwrap_or(2000.0) } else { 0.0 }});
            return play(s, json!({"name": "hold", "device": a.get("device"), "steps": [step]}), &a.text("channel").unwrap_or("main".into()));
        }
        // ---------- notifications ----------
        "/notif/enable" => s.cfg.notifications.enabled = a.flag("on").unwrap_or(true),
        "/notif/set" => {
            let app = a.need("app").map_err(bad)?;
            let (color, times) = (a.color(&["color"]).map_err(bad)?, a.num("times").map_err(bad)?);
            let r = s.cfg.notifications.apps.entry(app.clone()).or_insert_with(|| Rule { color: "ff6b45".into(), times: 2, label: app, ms: 500.0 });
            if let Some(c) = color { r.color = c; }
            if let Some(t) = times { r.times = t.clamp(0.0, 10.0) as u32; }
            if let Some(l) = a.text("label").filter(|l| !l.is_empty()) { r.label = cut(&l, 40); }
        }
        "/notif/remove" => { s.cfg.notifications.apps.remove(&a.need("app").map_err(bad)?); }
        "/notif/test" => {
            let rule = a.text("app").and_then(|k| s.cfg.notifications.apps.get(&k).cloned())
                .unwrap_or(Rule { color: "ff6b45".into(), times: 2, label: "Essai".into(), ms: 500.0 });
            s.breathe(&rule, now);
            return Ok(false);
        }
        "/notif/from" => {
            let app = cut(&a.need("app").map_err(bad)?, 120);
            let color = a.color(&["color"]).map_err(bad)?.unwrap_or_default();
            s.notified_from(app, cut(&a.text("label").unwrap_or_default(), 40), color, now);
            return Ok(false);
        }
        // ---------- reglages ----------
        "/settings" => {
            if let Some(on) = a.flag("autostart") {
                s.cfg.autostart = on;
                system::set_autostart(on);
            }
            if let Some(on) = a.flag("auto_update") { s.cfg.updates.auto_check = on; }
            if let Some(on) = a.flag("power_off") { s.cfg.power_off = on; }
        }
        "/favorites" => {
            let (add, remove) = (a.color(&["add"]).map_err(bad)?, a.color(&["remove"]).map_err(bad)?);
            let fav = &mut s.cfg.favorite_colors;
            fav.retain(|c| Some(c) != remove.as_ref());
            if let Some(c) = add.filter(|c| !fav.contains(c)) { fav.push(c); }
            let extra = fav.len().saturating_sub(24);
            fav.drain(..extra);
        }
        _ => return Err((404, format!("route inconnue : {path} (voir /doc)"))),
    }
    Ok(true)
}

fn profile_name(s: &State, a: &Args, k: &str) -> Result<String, String> {
    match a.text(k) {
        None => Ok(s.active_profile().into()),
        Some(p) if s.cfg.profiles.contains_key(&p) => Ok(p),
        Some(_) => Err("profil : leger, equilibre ou cine".into()),
    }
}

fn zone(z: Vec<f64>) -> Result<[f64; 4], String> {
    match z[..] {
        [l, t, r, b] if r - l >= 0.05 && b - t >= 0.05 => Ok([l, t, r, b].map(|v| (v * 1e4).round() / 1e4)),
        _ => Err("zone : [gauche, haut, droite, bas] entre 0 et 1".into()),
    }
}

fn set_device(s: &mut State, a: &Args) -> Result<(), String> {
    let key = a.need("key")?;
    let n = s.devs.iter().find(|d| d.key == key).map(|d| d.n);
    if n.is_none() && !s.cfg.devices.contains_key(&key) {
        return Err("appareil inconnu".into());
    }
    let mut d = s.cfg.device(&key);
    if let Some(v) = a.one_of("role", &ROLES)? { d.role = v; }
    if let Some(v) = a.one_of("speed", &["doux", "normal", "vif"])? { d.speed = v; }
    if let Some(v) = a.text("alias") { d.alias = cut(&v, 40); }
    if let Some(v) = a.color(&["color"])? { d.color = v; }
    if let Some(v) = a.num("brightness")? { d.brightness = percent(v); }
    if let Some(v) = a.num("warmth")? { d.warmth = v.clamp(-100.0, 100.0) as i32; }
    if let Some(v) = a.flag("off_with_pc") { d.off_with_pc = v; }
    if let Some(v) = a.flag("on") { d.on = v; }
    if let Some(v) = a.flag("notifs_when_off") { d.notifs_when_off = v; }
    if let Some(v) = a.text("max_fps") {
        d.max_fps = if ["", "auto"].contains(&v.as_str()) { None } else { Some(a.num("max_fps")?.unwrap_or(30.0).clamp(1.0, 60.0) as u32) };
    } else if a.body.get("max_fps").is_some_and(Value::is_null) {
        d.max_fps = None;
    }
    if let Some(h) = a.body.get("hours") {
        d.hours = if h.is_null() || h == "" { None } else {
            let h: Option<Hours> = serde_json::from_value(h.clone()).ok();
            Some(h.filter(|h| system::minutes(&h.from).and(system::minutes(&h.to)).is_some()).ok_or("heures : {\"from\": \"20:00\", \"to\": \"07:00\"}")?)
        };
    }
    let place = a.body.get("place").cloned().or_else(|| a.get("place"));
    match place {
        None => {}
        Some(Value::String(p)) if p == "auto-frame" => d.place = Some(default_frame(s, a.text("screen"), n.unwrap_or(54))),
        Some(p) if p.is_null() || p == "" || p == "none" => d.place = None,
        Some(p) => {
            let mut p: Place = serde_json::from_value(p).map_err(|e| format!("placement invalide : {e}"))?;
            if let Place::Frame { segments, screen, screen_id, .. } = &mut p {
                if let Some(bad) = segments.iter().find(|x| !SIDES.contains(&x.0.as_str())) {
                    return Err(format!("côté inconnu : {}", bad.0));
                }
                let total: u32 = segments.iter().map(|x| x.1).sum();
                if let Some(n) = n.filter(|n| total as usize > *n) {
                    return Err(format!("trop de LED réparties : l'appareil en a {n}"));
                }
                *screen_id = s.screens.iter().find(|x| x.name == *screen).map(|x| x.id.clone()).unwrap_or_default();
            }
            d.place = Some(p);
        }
    }
    s.cfg.devices.insert(key.clone(), d);
    if a.get("max_fps").is_some() || a.body.contains_key("max_fps") {
        s.commands.push(Command::Bulbs); // relit le rythme de chaque appareil
    } else {
        s.relayout();
    }
    Ok(())
}

/// Repartition de depart d'une bande : gauche, haut, droite, comme un ecran 16:9.
fn default_frame(s: &State, screen: Option<String>, n: usize) -> Place {
    let screen = s.screens.iter().find(|x| Some(&x.name) == screen.as_ref()).or(s.screens.first());
    let side = ((n * 9) as f64 / 34.0).round().max(1.0) as u32;
    let top = (n as u32).saturating_sub(2 * side).max(1);
    let right = (n as u32).saturating_sub(side + top);
    Place::Frame {
        screen: screen.map(|x| x.name.clone()).unwrap_or_default(),
        screen_id: screen.map(|x| x.id.clone()).unwrap_or_default(),
        segments: vec![("left".into(), side), ("top".into(), top), ("right".into(), right)],
        dir: "cw".into(), gap: 0.0,
    }
}

// ---------- ampoules WiZ ----------

fn find_bulbs(hub: &Hub) -> Result<Value, String> {
    let found = wiz::find(2.5, None);
    if found.is_empty() {
        return Err(WIZ_HELP.into());
    }
    let s = hub.lock();
    let known = |mac: &String| s.cfg.wiz.iter().any(|b| b.mac == *mac);
    Ok(json!({"bulbs": found.iter().map(|(mac, ip)| json!({"mac": mac, "ip": ip, "added": known(mac)})).collect::<Vec<_>>()}))
}

fn add_bulb(hub: &Hub, a: &Args) -> Result<Value, String> {
    let ip = a.need("ip")?.trim().to_string();
    let addr: Ipv4Addr = ip.parse().map_err(|_| "Adresse IP invalide. Écris-la comme 192.168.1.20.")?;
    let mac = match a.text("mac") {
        Some(m) => m,
        None => wiz::find(1.5, Some(addr)).into_keys().next().ok_or(WIZ_HELP)?,
    };
    let locked = !wiz::can_control(&ip);
    let mut s = hub.lock();
    s.cfg.wiz.retain(|b| b.mac != mac);
    s.cfg.wiz.push(WizBulb { mac: mac.clone(), ip, name: String::new() });
    s.cfg.save();
    s.commands.push(Command::Bulbs);
    hub.changed(&mut s);
    Ok(json!({"added": mac, "locked": locked, "message": if locked { WIZ_LOCKED } else { "" }}))
}

// ---------- ce que montre l'API ----------

fn status(s: &mut State, now: f64) -> Value {
    s.look_for_rivals(now);
    let c = &s.cfg;
    json!({
        "version": updater::VERSION, "connected": s.connected, "openrgb": s.openrgb, "fps": s.stats.fps, "cpu": s.stats.cpu,
        "devices": s.devs.len(), "strips": s.devs.len(), "leds": s.layout.n,
        "mode": c.mode, "profile": c.profile, "active_profile": s.active_profile(), "profiles": c.profiles,
        "auto_cine": c.auto_cine, "video_fullscreen": s.video.is_some(), "video_app": s.video,
        "brightness": c.brightness, "static_color": c.static_color, "favorite_colors": c.favorite_colors,
        "black_threshold": c.ambilight.black_threshold, "source": c.ambilight.source, "tiktok_zone": c.ambilight.tiktok_zone,
        "screen": if c.ambilight.screen.is_empty() { "auto" } else { &c.ambilight.screen },
        "screen_missing": !c.ambilight.screen.is_empty() && s.source.is_none(),
        "screens": s.screens,
        "theme": c.theme, "scheme": system::color_scheme(&c.theme), "rivals": s.rivals,
        "playing": s.effects.iter().map(|(ch, fx)| json!({"channel": ch, "name": fx.name})).collect::<Vec<_>>(),
        "streaming": s.frame.is_some(), "last_notif": s.notifs.last, "notifications": c.notifications,
        "autostart": c.autostart, "power_off": c.power_off, "auto_update": c.updates.auto_check, "update": s.update,
    })
}

fn layout_info(s: &State) -> Value {
    let conf = |key: &str| {
        let c = s.cfg.device(key);
        json!({"key": key, "alias": c.alias, "role": c.role, "color": c.color, "brightness": c.brightness, "max_fps_set": c.max_fps,
            "place": c.place, "off_with_pc": c.off_with_pc, "on": c.on, "hours": c.hours, "notifs_when_off": c.notifs_when_off,
            "warmth": c.warmth, "speed": c.speed})
    };
    let mut out = Vec::new();
    for (di, d) in s.devs.iter().enumerate() {
        let r = s.layout.range(di);
        let placed = s.layout.placed[r.clone()].iter().filter(|p| **p).count();
        let leds: Vec<[i32; 2]> = s.layout.pos[r.clone()][..placed].iter().map(|p| p.map(|v| v.round() as i32)).collect();
        let mut v = conf(&d.key);
        v.as_object_mut().expect("objet").extend(json!({
            "name": d.name, "type": d.kind, "vendor": d.vendor, "n": d.n, "offset": r.start, "connected": d.answers, "max_fps": d.fps,
            "locked": d.locked, "dark_now": d.dark, "leds": leds,
        }).as_object().expect("objet").clone());
        out.push(v);
    }
    // appareils deja vus mais absents : debranches, eteints, ou pas encore trouves par OpenRGB
    for key in s.cfg.devices.keys().filter(|k| !k.starts_with("light|WiZ|") && !s.devs.iter().any(|d| d.key == **k)) {
        let mut parts = key.splitn(2, '|');
        let (kind, rest) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let name = rest.rsplit_once('|').map_or(rest, |r| r.0);
        let mut v = conf(key);
        let dark = !v["on"].as_bool().unwrap_or(true);
        v.as_object_mut().expect("objet").extend(json!({
            "name": name, "type": kind, "vendor": "", "n": 0, "offset": null, "connected": false, "max_fps": null, "locked": false,
            "dark_now": dark, "leds": [],
        }).as_object().expect("objet").clone());
        out.push(v);
    }
    json!({"screens": s.screens, "devices": out, "leds": s.layout.n})
}

fn preview(s: &State) -> Value {
    let hex: String = s.out.iter().map(|c| to_hex(*c)).collect();
    let strips = s.layout.strips();
    let part = |k: usize| strips.get(k).map_or("", |d| { let r = s.layout.range(*d); &hex[r.start * 6..r.end * 6] });
    json!({"colors": hex, "outer": part(0), "inner": part(1)})
}

/// Derniere image lue a l'ecran : largeur, hauteur, octets rouge vert bleu.
fn thumb(s: &State) -> Result<(usize, usize, Vec<u8>), String> {
    let t = &s.thumb;
    if t.w == 0 || s.cfg.mode != "ambilight" {
        return Err("Pas d'image de l'écran : mets l'ambiance sur Écran et allume un appareil qui la suit.".into());
    }
    Ok((t.w, t.h, t.px.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect()))
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out.push(if k <= c.len() { T[(v >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

// ---------- serveur ----------

/// Ouvre le port de l'API. None si un autre Lueur tourne deja.
pub fn listen(hub: &Hub) -> Option<Server> {
    let port = hub.lock().cfg.api_port;
    Server::http(("127.0.0.1", port)).ok()
}

pub fn serve(server: Server, hub: &Arc<Hub>) {
    let server = Arc::new(server);
    for _ in 0..4 {
        let (server, hub) = (server.clone(), hub.clone());
        thread::spawn(move || while let Ok(req) = server.recv() { answer(&hub, req) });
    }
    let hub = hub.clone();
    thread::spawn(move || listen_udp(&hub));
}

/// Paquet : « L » puis rouge, vert, bleu de chaque LED.
fn listen_udp(hub: &Hub) {
    let port = hub.lock().cfg.udp_port;
    let sock = match UdpSocket::bind(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(e) => { crate::warn!("udp {port} : {e}"); return }
    };
    let mut buf = vec![0; 65536];
    loop {
        if let Ok(n) = sock.recv(&mut buf) && n > 1 && buf[0] == b'L' {
            let mut s = hub.lock();
            s.udp_frame(&buf[1..n], hub.now());
            hub.changed(&mut s);
        }
    }
}

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.to_string())
}

fn is_local(host: &str) -> bool {
    let name = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(host, |(h, _)| h);
    name == "127.0.0.1" || name == "localhost"
}

/// Une page web ouverte dans le navigateur ne doit pas pouvoir piloter Lueur.
fn allowed(host: Option<&str>, origin: Option<&str>, site: Option<&str>) -> bool {
    host.is_none_or(is_local)
        && origin.is_none_or(|o| o == "null" || o.split_once("://").is_some_and(|(_, h)| is_local(h)))
        && !matches!(site, Some("cross-site" | "same-site"))
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(match (hex, b[i]) { (Some(h), _) => { i += 2; h } (None, b'+') => b' ', (None, c) => c });
        i += 1;
    }
    String::from_utf8_lossy(&out).into()
}

fn answer(hub: &Arc<Hub>, mut req: Request) {
    let origin = header(&req, "Origin");
    let ok = allowed(header(&req, "Host").as_deref(), origin.as_deref(), header(&req, "Sec-Fetch-Site").as_deref());
    let url = req.url().to_string();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let path = if path.len() > 1 { path.trim_end_matches('/') } else { path };
    let get = *req.method() == Method::Get;
    let json_reply = |code: u16, v: Value| (code, v.to_string().into_bytes(), "application/json; charset=utf-8");
    let (code, body, mime) = if !ok {
        json_reply(403, json!({"error": "origine refusée"}))
    } else if *req.method() == Method::Options {
        (204, Vec::new(), "text/plain")
    } else if let Some((_, bytes, mime)) = get.then(|| paths::asset(path)).flatten() {
        (200, bytes.to_vec(), *mime)
    } else if get && POST_ONLY.contains(&path) {
        json_reply(405, json!({"error": "cette route demande un POST"}))
    } else {
        match read_body(&mut req) {
            Err((code, e)) => json_reply(code, json!({"error": e})),
            Ok(body) => {
                let query = query.split('&').filter(|p| !p.is_empty()).map(|p| p.split_once('=').unwrap_or((p, ""))).map(|(k, v)| (decode(k), decode(v)));
                let args = Args { body, query: query.collect() };
                if path == "/capture/image" {
                    image(hub, &args)
                } else {
                    match act(hub, path, &args) {
                        Ok(v) => json_reply(200, v),
                        Err((code, e)) => json_reply(code, json!({"error": e})),
                    }
                }
            }
        }
    };
    let h = |k: &str, v: &str| Header::from_bytes(k, v).expect("en-tete");
    let mut res = Response::from_data(body).with_status_code(code).with_header(h("Content-Type", mime))
        .with_header(h("Cache-Control", "no-store")).with_header(h("X-Content-Type-Options", "nosniff"));
    if let Some(o) = origin.filter(|_| ok) {
        res = res.with_header(h("Access-Control-Allow-Origin", &o)).with_header(h("Access-Control-Allow-Headers", "Content-Type"));
    }
    let _ = req.respond(res);
}

fn read_body(req: &mut Request) -> Result<Map<String, Value>, (u16, String)> {
    let mut raw = Vec::new();
    let too_big = (413, "corps trop gros".to_string());
    if req.body_length().is_some_and(|n| n as u64 > MAX_BODY) {
        return Err(too_big);
    }
    req.as_reader().take(MAX_BODY + 1).read_to_end(&mut raw).map_err(|e| (400, e.to_string()))?;
    if raw.len() as u64 > MAX_BODY {
        return Err(too_big);
    }
    if raw.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice(&raw).map_err(|e| (400, format!("JSON invalide : {e}")))? {
        Value::Object(o) => Ok(o),
        list @ Value::Array(_) => Ok([("colors".to_string(), list)].into_iter().collect()),
        _ => Ok(Map::new()),
    }
}

/// Derniere image de l'ecran, en octets : largeur et hauteur (2 octets chacune), numero (4 octets), puis les pixels.
/// Vide (204) si l'appelant a deja ce numero.
fn image(hub: &Hub, a: &Args) -> (u16, Vec<u8>, &'static str) {
    let s = hub.lock();
    let mime = "application/octet-stream";
    let id = s.thumb_id as u32;
    match thumb(&s) {
        Ok((w, h, rgb)) if a.num("since").ok().flatten() != Some(id as f64) => {
            let mut out = Vec::with_capacity(8 + rgb.len());
            out.extend((w as u16).to_le_bytes());
            out.extend((h as u16).to_le_bytes());
            out.extend(id.to_le_bytes());
            out.extend(rgb);
            (200, out, mime)
        }
        _ => (204, Vec::new(), mime),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::state;

    fn args(body: Value, query: &[(&str, &str)]) -> Args {
        Args { body: body.as_object().cloned().unwrap_or_default(), query: query.iter().map(|q| (q.0.into(), q.1.into())).collect() }
    }

    #[test]
    fn seules_les_pages_locales_passent() {
        assert!(allowed(Some("127.0.0.1:6743"), None, None));
        assert!(allowed(Some("localhost:6743"), Some("http://localhost:5173"), Some("same-origin")));
        for (host, origin, site) in [
            (Some("mechant.com"), None, None),
            (Some("127.0.0.1:6743"), Some("https://mechant.com"), None),
            (Some("127.0.0.1:6743"), Some("https://127.0.0.1.mechant.com"), None),
            (Some("127.0.0.1:6743"), None, Some("cross-site")),
        ] {
            assert!(!allowed(host, origin, site), "{host:?} {origin:?} {site:?}");
        }
    }

    #[test]
    fn routes_d_ambiance() {
        let mut s = state();
        assert_eq!(change(&mut s, "/color", &args(Value::Null, &[("hex", "00ff00")]), 1.0), Ok(true));
        assert_eq!((s.cfg.mode.as_str(), s.cfg.static_color.as_str()), ("static", "00ff00"));
        change(&mut s, "/toggle", &args(Value::Null, &[]), 1.0).unwrap();
        change(&mut s, "/toggle", &args(Value::Null, &[]), 1.0).unwrap();
        assert_eq!(s.cfg.mode, "static");
        change(&mut s, "/set", &args(Value::Null, &[("profile", "cine"), ("saturation", "2")]), 1.0).unwrap();
        assert_eq!(s.cfg.profile_of("cine").saturation, 2.0);
        assert_eq!(change(&mut s, "/profile", &args(Value::Null, &[("name", "x")]), 1.0).unwrap_err().0, 400);
        assert_eq!(change(&mut s, "/rien", &args(Value::Null, &[]), 1.0).unwrap_err().0, 404);
    }

    #[test]
    fn choix_de_l_ecran_source() {
        let mut s = state();
        change(&mut s, "/screen", &args(json!({"id": "idb"}), &[]), 1.0).unwrap();
        assert_eq!(s.source, Some(1));
        assert!(s.is_read("B") && !s.is_read("A"));
        // debranche : chacun relit son ecran, le choix est garde
        s.screens.pop();
        s.relayout();
        assert!(s.source.is_none() && s.is_read("A") && s.cfg.ambilight.screen == "idb");
        assert_eq!(status(&mut s, 1.0)["screen_missing"], true);
        assert!(change(&mut s, "/screen", &args(json!({"id": "zz"}), &[]), 1.0).is_err());
        change(&mut s, "/screen", &args(Value::Null, &[("id", "auto")]), 1.0).unwrap();
        assert_eq!(status(&mut s, 1.0)["screen"], "auto");
    }

    #[test]
    fn reglages_d_un_appareil() {
        let mut s = state();
        let key = "ledstrip|int";
        s.devs[1] = crate::engine::DevState { key: key.into(), n: 54, ..Default::default() };
        let mut set = |b: Value| { let mut b = b; b["key"] = json!(key); set_device(&mut s, &args(b, &[])).map(|()| s.cfg.device(key)) };
        assert_eq!(set(json!({"hours": {"from": "20:00", "to": "07:00"}, "brightness": 140})).unwrap().brightness, 100);
        assert!(set(json!({"hours": {"from": "25:00", "to": "07:00"}})).is_err());
        assert!(set(json!({"hours": null})).unwrap().hours.is_none());
        assert!(set(json!({"place": {"kind": "frame", "screen": "A", "segments": [["left", 60]]}})).is_err());
        assert!(matches!(set(json!({"place": "auto-frame"})).unwrap().place, Some(Place::Frame { segments, .. }) if segments.iter().map(|s| s.1).sum::<u32>() == 54));
        assert!(set(json!({"place": null})).unwrap().place.is_none());
        assert_eq!(set(json!({"max_fps": "20"})).unwrap().max_fps, Some(20));
        assert_eq!(set(json!({"max_fps": "auto"})).unwrap().max_fps, None);
        assert!(set(json!({"role": "chef"})).is_err());
    }

    #[test]
    fn jouer_un_effet() {
        let mut s = state();
        let fx = json!({"effect": {"priority": 5, "steps": [{"ms": 0, "color": "$color"}]}, "vars": {"color": "red"}});
        assert_eq!(change(&mut s, "/play", &args(fx, &[]), 1.0), Ok(false));
        let low = change(&mut s, "/play", &args(json!({"type": "solid"}), &[]), 1.0);
        assert_eq!(low.unwrap_err().0, 409);
        assert_eq!(change(&mut s, "/hold", &args(Value::Null, &[("hex", "0f0"), ("device", "souris")]), 1.0), Ok(false));
        assert_eq!(change(&mut s, "/flash", &args(Value::Null, &[]), 1.0), Ok(false));
        change(&mut s, "/clear", &args(Value::Null, &[]), 1.0).unwrap();
        assert!(!s.busy());
    }

    #[test]
    fn texte_des_adresses_et_base64() {
        assert_eq!(decode("mouse%7CG+Pro%20%C3%A9%"), "mouse|G Pro é%");
        assert_eq!((base64(b"abc"), base64(b"ab"), base64(b"a")), ("YWJj".into(), "YWI=".into(), "YQ==".into()));
    }
}
