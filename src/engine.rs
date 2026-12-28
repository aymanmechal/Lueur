// SPDX-License-Identifier: GPL-3.0-or-later
//! Le moteur : construit l'image des LED (ambiance, couleur, effets, images recues) et l'envoie aux appareils.
//!
//! Un seul fil capture, calcule et envoie. L'API, l'icone et les notifications modifient `State` (sous verrou) et
//! laissent leurs demandes sur les appareils dans `State::commands`. Le verrou n'est jamais tenu pendant une capture
//! ou un envoi.
use crate::{
    ambilight::{self, Bars, Image, Params},
    capture::Grabber,
    color::{self, Rgb, balance_white, warmth_gain},
    config::{Config, Place, Profile, WizBulb},
    devices::{Bus, wiz},
    effects::Effect,
    layout::{self, Layout, Sample},
    notifications::Notifs,
    screens::{self, Screen},
    system, updater,
};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    io,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc::{Sender, channel},
    },
    ops::Range,
    thread,
    time::{Duration, Instant},
};

pub enum Command {
    /// Cherche les appareils branches depuis.
    Rescan,
    /// La liste des ampoules WiZ a change.
    Bulbs,
    /// Eteint les appareils (tous, ou ceux qui s'eteignent avec le PC), previent, puis n'envoie plus rien.
    Sleep { all: bool, done: Sender<()> },
    Wake,
}

/// Ce que l'API montre d'un appareil connecte.
#[derive(Clone, Default)]
pub struct DevState {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub vendor: String,
    pub n: usize,
    pub fps: u32,
    pub answers: bool,
    pub locked: bool,
    pub dark: bool,
}

/// Image recue par l'API : elle remplace l'ambiance sur les LED citees, jusqu'a `until`.
pub struct Frame {
    pub colors: Vec<Option<Rgb>>,
    pub until: f64,
}

/// Reglages de chaque LED, prepares une fois par changement.
#[derive(Clone, Default)]
struct Led {
    sync: bool,
    fixed: Option<Rgb>,
    level: f32,
    warm: Rgb,
    /// Bande ou peripherique : son blanc se corrige par les couleurs. Une ampoule a de vraies LED blanches.
    correct_white: bool,
    tau: f32,
    notifs_when_off: bool,
    dark: bool,
}

#[derive(Default)]
pub struct Stats {
    pub fps: f64,
    pub cpu: f64,
}

pub struct State {
    pub cfg: Config,
    pub screens: Vec<Screen>,
    /// Ecran source choisi, s'il est branche.
    pub source: Option<usize>,
    pub layout: Layout,
    pub devs: Vec<DevState>,
    pub effects: BTreeMap<String, Effect>,
    pub frame: Option<Frame>,
    pub out: Vec<Rgb>,
    pub commands: Vec<Command>,
    pub openrgb: String,
    pub connected: bool,
    pub stats: Stats,
    /// Video en plein ecran (nom du programme).
    pub video: Option<String>,
    pub rivals: Vec<&'static str>,
    rivals_at: f64,
    pub notifs: Notifs,
    pub update: updater::Status,
    /// Derniere image lue (reduite), et son numero.
    pub thumb: Image,
    pub thumb_id: u64,
    leds: Vec<Led>,
    /// LED qui suivent l'ecran, par ecran lu.
    reads: Vec<(usize, Vec<(usize, Sample)>)>,
    /// LED annoncees par OpenRGB mais absentes de la bande : debut et fin.
    tails: Vec<(usize, usize)>,
    outputs: Vec<Output>,
    asleep: bool,
    /// Un reglage a change : le moteur refait un tour sans attendre.
    dirty: bool,
}

/// Ou envoyer les couleurs d'un appareil.
#[derive(Clone)]
struct Output {
    range: Range<usize>,
    /// Role « off » : Lueur n'y touche pas.
    untouched: bool,
    warmth: i32,
    fps: u32,
}

impl State {
    fn new(cfg: Config) -> Self {
        let mut s = Self {
            cfg, screens: screens::list(), source: None, layout: Layout::default(), devs: Vec::new(), effects: BTreeMap::new(),
            frame: None, out: Vec::new(), commands: Vec::new(), openrgb: "demarrage".into(), connected: false,
            stats: Stats::default(), video: None, rivals: Vec::new(), rivals_at: 0.0, notifs: Notifs::default(), update: updater::Status::default(),
            thumb: Image::default(), thumb_id: 0, leds: Vec::new(), reads: Vec::new(), tails: Vec::new(),
            outputs: Vec::new(), asleep: false, dirty: false,
        };
        s.rebuild(&[]);
        s
    }

    /// Windows renumerote parfois les ecrans (DISPLAY1 et DISPLAY2 s'echangent) : chaque bande retrouve le sien par
    /// l'identifiant du moniteur, qui ne change pas.
    fn follow_screens(&mut self) {
        let mut changed = false;
        for d in self.cfg.devices.values_mut() {
            let Some(Place::Frame { screen, screen_id, .. }) = &mut d.place else { continue };
            if let Some(s) = self.screens.iter().find(|s| !s.id.is_empty() && s.id == *screen_id) {
                changed |= *screen != s.name;
                *screen = s.name.clone();
            } else if screen_id.is_empty() && let Some(s) = self.screens.iter().find(|s| s.name == *screen && !s.id.is_empty()) {
                *screen_id = s.id.clone();
                changed = true;
            }
        }
        if changed {
            self.cfg.save();
        }
    }

    /// Reconstruit tout ce qui depend des appareils, des ecrans ou des reglages d'un appareil.
    fn rebuild(&mut self, devs: &[layout::Device]) {
        self.follow_screens();
        let wanted = &self.cfg.ambilight.screen;
        self.source = if wanted.is_empty() { None } else { self.screens.iter().position(|s| s.id == *wanted) };
        let placed = devs.iter().map(|d| {
            let c = self.cfg.device(&d.key);
            layout::Device { alias: c.alias, place: c.place, ..d.clone() }
        });
        let layout = Layout::new(&self.screens, placed.collect(), self.source);
        self.leds.clear();
        self.tails.clear();
        self.outputs.clear();
        for (di, d) in layout.devices.iter().enumerate() {
            let c = self.cfg.device(&d.key);
            let light = d.kind == "light";
            let led = Led {
                sync: c.role == "sync",
                fixed: (c.role == "color").then(|| color::parse_str(&c.color).unwrap_or([255.0, 107.0, 69.0])),
                level: c.brightness.min(100) as f32 / 100.0,
                warm: if light { [1.0; 3] } else { warmth_gain(c.warmth as f32) },
                correct_white: !light,
                tau: match c.speed.as_str() { "doux" => 2.5, "vif" => 0.3, _ => 1.0 },
                notifs_when_off: c.notifs_when_off,
                dark: false,
            };
            self.leds.extend(std::iter::repeat_n(led, d.n));
            let r = layout.range(di);
            let fps = self.devs.get(di).map_or(30, |s| s.fps);
            self.outputs.push(Output { range: r.clone(), untouched: c.role == "off", warmth: c.warmth, fps });
            let used = layout.placed[r.clone()].iter().filter(|p| **p).count();
            if d.is_frame() && used > 0 && used < d.n {
                self.tails.push((r.start + used, r.end));
            }
        }
        self.reads = (0..self.screens.len())
            .map(|si| (si, (0..layout.n).filter(|i| self.leds[*i].sync && layout.samples[*i].screen == si).map(|i| (i, layout.samples[i])).collect::<Vec<_>>()))
            .filter(|(_, l)| !l.is_empty())
            .collect();
        self.out = vec![[0.0; 3]; layout.n];
        self.layout = layout;
        self.effects.clear();
        self.frame = None;
        self.update_dark();
    }

    /// A appeler apres un changement de reglage d'appareil, d'ecran source ou d'ecrans.
    pub fn relayout(&mut self) {
        let devs = std::mem::take(&mut self.layout.devices);
        self.rebuild(&devs);
    }

    /// Appareils eteints en ce moment : interrupteur, ou en dehors de leurs heures.
    fn update_dark(&mut self) {
        let now = system::now_minutes();
        for di in 0..self.layout.devices.len() {
            let c = self.cfg.device(&self.layout.devices[di].key);
            let off_hours = c.hours.as_ref().and_then(|h| Some(!system::within(now, system::minutes(&h.from)?, system::minutes(&h.to)?)));
            let dark = !c.on || off_hours.unwrap_or(false);
            for i in self.layout.range(di) {
                self.leds[i].dark = dark;
            }
            if let Some(d) = self.devs.get_mut(di) {
                d.dark = dark;
            }
        }
    }

    pub fn active_profile(&self) -> &str {
        if self.cfg.auto_cine && self.video.is_some() { "cine" } else { &self.cfg.profile }
    }

    pub fn profile(&self) -> Profile {
        self.cfg.profile_of(self.active_profile())
    }

    /// Une LED allumee suit-elle l'ecran ? Sinon la capture s'arrete.
    fn reads_screen(&self) -> bool {
        self.cfg.mode == "ambilight" && !self.reads.is_empty() && self.leds.iter().any(|l| l.sync && !l.dark)
    }

    /// Des LED lisent-elles cet ecran ?
    pub fn is_read(&self, name: &str) -> bool {
        self.reads.iter().any(|(si, _)| self.screens[*si].name == name)
    }

    /// Logiciels RGB concurrents, cherches au plus une fois par minute.
    pub fn look_for_rivals(&mut self, now: f64) {
        if self.rivals_at == 0.0 || now - self.rivals_at > 60.0 {
            self.rivals_at = now;
            self.rivals = system::rivals();
        }
    }

    pub fn busy(&self) -> bool {
        !self.effects.is_empty() || self.frame.is_some()
    }

    /// Lance un effet. Renvoie faux si un effet plus prioritaire joue deja sur ce canal.
    pub fn play(&mut self, spec: &Value, vars: &Map<String, Value>, channel: Option<&str>, force: bool, now: f64) -> Result<bool, String> {
        let channel = channel.or_else(|| spec.get("channel")?.as_str()).filter(|c| !c.is_empty()).unwrap_or("main");
        let fx = Effect::new(spec, vars, &self.layout, now)?;
        if !force && self.effects.get(channel).is_some_and(|cur| cur.priority > fx.priority && cur.stopped.is_none()) {
            return Ok(false);
        }
        self.effects.insert(channel.into(), fx);
        Ok(true)
    }

    pub fn stop(&mut self, channel: Option<&str>, now: f64) {
        self.effects.retain(|name, fx| {
            if channel.is_some_and(|c| !c.is_empty() && c != name) {
                return true;
            }
            fx.stopped = fx.stopped.or(Some(now));
            fx.fade_out > 0.0
        });
    }

    #[cfg(test)]
    pub fn preview_at(&mut self, now: f64) -> Rgb {
        self.compose(&[], now);
        self.out[0]
    }

    /// Image des LED a cet instant. `screen` : lumiere lue a l'ecran. None : il n'y a rien a envoyer (mode manual).
    fn compose(&mut self, screen: &[Rgb], now: f64) -> Option<()> {
        let mode = self.cfg.mode.as_str();
        let fixed = color::parse_str(&self.cfg.static_color).unwrap_or([255.0, 107.0, 69.0]);
        let balance = self.cfg.ambilight.white_balance.map(|v| v as f32);
        let general = self.cfg.brightness.min(100) as f32 / 100.0;
        let levels: Vec<f32> = self.leds.iter().map(|l| l.level * general).collect();
        let mut scene: Vec<Rgb> = self.leds.iter().enumerate().map(|(i, l)| {
            let c = match (mode, l.fixed) {
                _ if l.dark || mode == "off" => [0.0; 3],
                (_, Some(c)) => c,
                ("static", _) if l.sync => fixed,
                ("ambilight", _) if l.sync => {
                    let c = screen.get(i).copied().unwrap_or_default().map(|v| v * 255.0);
                    if l.correct_white { balance_white(c, balance) } else { c }
                }
                _ => [0.0; 3],
            };
            c.map(|v| v * levels[i])
        }).collect();

        if self.frame.as_ref().is_some_and(|f| now >= f.until || f.colors.len() != scene.len()) {
            self.frame = None;
        }
        if let Some(f) = &self.frame {
            for (i, c) in f.colors.iter().enumerate().filter_map(|(i, c)| Some((i, (*c)?))) {
                scene[i] = c.map(|v| v * levels[i]);
            }
        }
        let busy = self.busy();
        let mut order: Vec<(&String, i64)> = self.effects.iter().map(|(n, e)| (n, e.priority)).collect();
        order.sort_by_key(|(_, p)| *p);
        let ended: Vec<String> = order.iter().filter(|(n, _)| !self.effects[*n].render(now, &mut scene, &levels)).map(|(n, _)| n.to_string()).collect();
        self.effects.retain(|n, _| !ended.contains(n));
        if mode == "manual" && !busy && self.leds.iter().all(|l| l.fixed.is_none()) {
            return None;
        }
        for (c, l) in scene.iter_mut().zip(&self.leds) {
            *c = if busy && l.dark && !l.notifs_when_off { [0.0; 3] } else { balance_white(*c, l.warm) };
        }
        // une bande Robobloq n'affiche que 34 plages de couleur par image : les LED absentes copient la derniere vraie
        // LED, sinon elles prennent ces plages et les vraies LED se retrouvent fusionnees en gros blocs
        for (a, b) in &self.tails {
            let last = scene[a - 1];
            scene[*a..*b].fill(last);
        }
        self.out = scene;
        Some(())
    }
}

pub struct Hub {
    state: Mutex<State>,
    wake: Condvar,
    running: AtomicBool,
    start: Instant,
}

impl Hub {
    pub fn new(cfg: Config) -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(State::new(cfg)), wake: Condvar::new(), running: AtomicBool::new(true), start: Instant::now() })
    }

    /// Secondes depuis le lancement de Lueur.
    pub fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64() + 1.0
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reveille le moteur : un reglage a change.
    pub fn changed(&self, s: &mut State) {
        s.dirty = true;
        self.wake.notify_all();
    }

    pub fn running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn quit(&self) {
        self.running.store(false, Ordering::Relaxed);
        self.changed(&mut self.lock());
    }

    pub fn command(&self, c: Command) {
        let mut s = self.lock();
        s.commands.push(c);
        self.changed(&mut s);
    }

    /// Eteint les LED et attend que ce soit fait (Windows laisse quelques secondes avant l'arret).
    pub fn lights_out(&self, all: bool) {
        let (done, wait) = channel();
        self.command(Command::Sleep { all, done });
        let _ = wait.recv_timeout(Duration::from_secs(4));
    }

    pub fn screens_changed(&self) {
        let list = screens::list();
        let mut s = self.lock();
        if s.screens != list {
            crate::info!("ecrans : {}", list.iter().map(|x| format!("{} {}x{}", x.name, x.w, x.h)).collect::<Vec<_>>().join(", "));
            s.screens = list;
            s.relayout();
            self.changed(&mut s);
        }
    }
}

/// Ce que le fil du moteur garde pour lui.
struct Engine {
    hub: Arc<Hub>,
    bus: Bus,
    grab: Grabber,
    bars: BTreeMap<String, Bars>,
    /// Lumiere voulue et lumiere affichee pour chaque LED (0 a 1).
    target: Vec<Rgb>,
    shown: Vec<Rgb>,
    moving: bool,
    last: f64,
    retry: f64,
    slow: f64,
}

pub fn run(hub: Arc<Hub>) {
    let mut e = Engine {
        hub: hub.clone(), bus: Bus::default(), grab: Grabber::default(), bars: BTreeMap::new(), target: Vec::new(), shown: Vec::new(),
        moving: false, last: 0.0, retry: 0.0, slow: 0.0,
    };
    let bulbs = hub.lock().cfg.wiz.clone();
    e.bus.set_bulbs(&bulbs, hub.now());
    e.devices_changed();
    find_moved_bulbs(&hub);
    let (mut frames, mut t0, mut cpu0) = (0u32, hub.now(), system::cpu_time());
    let cores = thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    while hub.running() {
        if let Err(err) = e.turn() {
            crate::warn!("connexion a OpenRGB perdue : {err}");
            e.bus.disconnect();
            e.retry = hub.now() + 1.0;
            e.devices_changed();
        }
        frames += 1;
        let now = hub.now();
        if now - t0 >= 2.0 {
            let cpu = system::cpu_time();
            let mut s = hub.lock();
            s.stats.fps = (frames as f64 / (now - t0) * 10.0).round() / 10.0;
            s.stats.cpu = ((cpu - cpu0) / (now - t0) / cores * 1000.0).round() / 10.0;
            (frames, t0, cpu0) = (0, now, cpu);
        }
    }
    let installing = hub.lock().update.status == "installing";
    if !installing {
        e.bus.stop_server();
    }
}

impl Engine {
    /// Un tour : connexion, demandes, capture, calcul, envoi, attente.
    fn turn(&mut self) -> io::Result<()> {
        let hub = self.hub.clone();
        let now = hub.now();
        if !self.bus.connected() && now >= self.retry {
            self.connect(now);
        } else if self.bus.changed(now)? {
            crate::info!("liste des appareils changee : reconnexion");
            self.bus.disconnect();
            self.connect(now);
        }
        self.commands(now)?;
        if now - self.slow >= 1.0 {
            self.slow = now;
            let mut s = hub.lock();
            s.update_dark();
            for (d, b) in s.devs.iter_mut().zip(&self.bus.devs) {
                (d.answers, d.locked) = (b.answers(now), b.locked());
            }
        }

        // 1. ecran
        let (reads, asleep) = { let mut s = hub.lock(); s.dirty = false; (s.reads_screen(), s.asleep) };
        if asleep || !reads {
            self.grab.keep(&[]);
            self.moving = false;
        }
        if asleep {
            self.pause(1.0);
            return Ok(());
        }
        if reads {
            self.read_screens(now);
        }

        // 2. couleurs
        let (out, plan, busy, fps) = {
            let mut s = hub.lock();
            let busy = s.busy();
            let sent = s.compose(&self.shown, hub.now()).map(|()| s.out.clone());
            let plan = s.outputs.clone();
            // inutile de calculer plus d'images que l'appareil le plus rapide n'en montre
            let fastest = plan.iter().filter(|p| !p.untouched).map(|p| p.fps).max().unwrap_or(1);
            (sent, plan, busy, if busy { s.cfg.effects_fps.max(10) } else { s.profile().fps.max(1) }.min(fastest))
        };

        // 3. envoi
        let mut left = false;
        let sent_at = hub.now();
        for (di, p) in plan.into_iter().enumerate() {
            match &out {
                Some(out) if !p.untouched => left |= self.bus.send(di, &out[p.range], p.warmth, sent_at, p.fps)?,
                _ => self.bus.idle(di, sent_at),
            }
        }

        // 4. attente
        if busy || self.moving {
            let next = now + 1.0 / fps as f64;
            thread::sleep(Duration::from_secs_f64((next - hub.now()).clamp(0.0, 0.2)));
        } else if left {
            self.pause(0.05);
        } else if !reads {
            self.pause(1.0);
        }
        // sinon : la prochaine capture attend elle-meme que l'ecran change
        Ok(())
    }

    /// Dort, sauf si un reglage change.
    fn pause(&self, seconds: f64) {
        let s = self.hub.lock();
        if !s.dirty && self.hub.running() {
            let _ = self.hub.wake.wait_timeout(s, Duration::from_secs_f64(seconds));
        }
    }

    fn connect(&mut self, now: f64) {
        let hub = self.hub.clone();
        let cfg = hub.lock().cfg.clone();
        let result = match self.bus.start_server(&cfg) {
            Some(how) => Err(format!("demarrage d'OpenRGB ({how})")),
            None => self.bus.connect(&cfg, now).map_err(|e| format!("OpenRGB ne repond pas : {e}")),
        };
        self.retry = now + 1.0;
        let connected = result.is_ok();
        {
            let mut s = hub.lock();
            s.connected = connected;
            s.openrgb = result.err().unwrap_or_else(|| "connecte".into());
        }
        if connected {
            self.devices_changed();
        }
    }

    fn devices_changed(&mut self) {
        let mut s = self.hub.lock();
        let now = self.hub.now();
        s.connected = self.bus.connected();
        s.devs = self.bus.devs.iter().map(|d| DevState {
            key: d.key.clone(), name: d.name.clone(), kind: d.kind.clone(), vendor: d.vendor.clone(), n: d.n,
            fps: d.fps(s.cfg.device(&d.key).max_fps), answers: d.answers(now), locked: d.locked(), dark: false,
        }).collect();
        let devs: Vec<layout::Device> = self.bus.devs.iter().map(|d| layout::Device {
            key: d.key.clone(), name: d.name.clone(), kind: d.kind.clone(), n: d.n, zones: d.zones.clone(), ..Default::default()
        }).collect();
        s.rebuild(&devs);
    }

    fn commands(&mut self, now: f64) -> io::Result<()> {
        let list = std::mem::take(&mut self.hub.lock().commands);
        for c in list {
            match c {
                Command::Rescan => { self.bus.rescan()?; self.retry = now; self.devices_changed(); }
                Command::Bulbs => {
                    let bulbs = self.hub.lock().cfg.wiz.clone();
                    self.bus.set_bulbs(&bulbs, now);
                    self.devices_changed();
                }
                Command::Sleep { all, done } => {
                    let cfg = self.hub.lock().cfg.clone();
                    for di in 0..self.bus.devs.len() {
                        let d = cfg.device(&self.bus.devs[di].key);
                        if d.role != "off" && (all || d.off_with_pc) && let Err(e) = self.bus.off(di, now) {
                            crate::warn!("{} : extinction impossible ({e})", self.bus.devs[di].name);
                        }
                    }
                    self.hub.lock().asleep = true;
                    let _ = done.send(());
                }
                // les appareils ont pu etre reinitialises pendant la veille : on repart d'une connexion neuve
                Command::Wake => {
                    self.hub.lock().asleep = false;
                    self.bus.disconnect();
                    self.retry = now;
                    self.devices_changed();
                }
            }
        }
        Ok(())
    }

    fn read_screens(&mut self, now: f64) {
        let hub = self.hub.clone();
        let (reads, screens, p, zone, auto_bars, smoothing, taus) = {
            let s = hub.lock();
            let (a, p) = (&s.cfg.ambilight, s.profile());
            let params = Params {
                depth: p.depth as f32, saturation: p.saturation as f32, gamma: p.gamma as f32, black_threshold: a.black_threshold as f32,
            };
            let zone = (a.source == "tiktok").then(|| a.tiktok_zone.map(|v| v as f32));
            let taus: Vec<f32> = s.leds.iter().map(|l| l.tau).collect();
            (s.reads.clone(), s.screens.clone(), params, zone, a.auto_black_bars, p.smoothing as f32, taus)
        };
        if self.shown.len() != taus.len() {
            self.shown = vec![[0.0; 3]; taus.len()];
            self.target = self.shown.clone();
        }
        let names: Vec<&str> = reads.iter().map(|r| screens[r.0].name.as_str()).collect();
        self.grab.keep(&names);
        // rien ne bouge : on attend que Windows annonce une nouvelle image au lieu de tourner a vide
        let idle = !self.moving && !hub.lock().busy();
        let wait = if idle { 100 / reads.len() as u32 } else { 0 };
        for (k, (si, leds)) in reads.iter().enumerate() {
            let (img, new) = self.grab.grab(&screens[*si], wait);
            // un reglage a pu changer sans que l'ecran bouge : on relit aussi la derniere image
            if new || self.moving || now - self.last > 0.05 {
                let bars = if zone.is_none() && auto_bars && img.w > 0 {
                    self.bars.entry(screens[*si].name.clone()).or_default().update(img, now)
                } else {
                    [0.0; 2]
                };
                ambilight::read(img, leds, zone, bars, &p, &mut self.target);
            }
            if new && k == 0 {
                let mut s = hub.lock();
                s.thumb.clone_from(img);
                s.thumb_id += 1;
            }
        }
        let now = hub.now();
        let dt = (now - self.last).clamp(0.001, 0.1) as f32;
        self.last = now;
        let base = ambilight::tau(smoothing);
        self.moving = false;
        for (i, k) in reads.iter().flat_map(|r| &r.1).map(|l| (l.0, taus[l.0])) {
            self.moving |= ambilight::follow(&mut self.shown[i], self.target[i], dt, base * k);
        }
    }
}

/// Retrouve l'adresse des ampoules, que la box peut changer. En fond : la recherche prend plus d'une seconde.
fn find_moved_bulbs(hub: &Arc<Hub>) {
    if hub.lock().cfg.wiz.is_empty() {
        return;
    }
    let hub = hub.clone();
    thread::spawn(move || {
        let found = wiz::find(1.5, None);
        let mut s = hub.lock();
        let moved: Vec<WizBulb> = s.cfg.wiz.iter().map(|b| WizBulb { ip: found.get(&b.mac).unwrap_or(&b.ip).clone(), ..b.clone() }).collect();
        if moved != s.cfg.wiz {
            s.cfg.wiz = moved;
            s.cfg.save();
            s.commands.push(Command::Bulbs);
            hub.changed(&mut s);
        }
    });
}

// ---------- images recues (HTTP /frame et UDP) ----------

impl State {
    fn put(&self, out: &mut [Option<Rgb>], di: usize, colors: &Value) -> Result<(), String> {
        let r = self.layout.range(di);
        match colors.as_array() {
            Some(list) if !(list.len() == 3 && list[0].is_number()) => {
                for (o, c) in out[r].iter_mut().zip(list) {
                    *o = Some(color::parse(c)?);
                }
            }
            _ => out[r].fill(Some(color::parse(colors)?)),
        }
        Ok(())
    }

    pub fn set_frame(&mut self, body: &Map<String, Value>, ms: f64, now: f64) -> Result<(), String> {
        let l = &self.layout;
        let mut out = vec![None; l.n];
        for (sel, colors) in body.get("devices").and_then(Value::as_object).into_iter().flatten() {
            for di in l.select_devices(&json!(sel))? {
                self.put(&mut out, di, colors)?;
            }
        }
        if let Some(list) = body.get("colors").and_then(Value::as_array) {
            let strips = l.strips();
            if list.first().and_then(Value::as_array).is_some_and(|c| !(c.len() == 3 && c[0].is_number())) {
                for (di, colors) in strips.iter().zip(list) {
                    self.put(&mut out, *di, colors)?;
                }
            } else if list.len() == l.n && !strips.iter().any(|d| l.devices[*d].n == l.n) {
                for (o, c) in out.iter_mut().zip(list) {
                    *o = Some(color::parse(c)?);
                }
            } else {
                for di in strips {
                    self.put(&mut out, di, &json!(list))?;
                }
            }
        }
        for (zone, c) in body.get("zones").and_then(Value::as_object).into_iter().flatten() {
            let c = color::parse(c)?;
            for (o, _) in out.iter_mut().zip(l.zone(&json!(zone))?).filter(|(_, m)| *m) {
                *o = Some(c);
            }
        }
        if let Some(c) = body.get("color") {
            let c = color::parse(c)?;
            let target = body.get("device").or_else(|| body.get("strip")).unwrap_or(&Value::Null);
            for (o, _) in out.iter_mut().zip(l.select(target)?).filter(|(_, m)| *m) {
                *o = Some(c);
            }
        } else if let Some(strip) = body.get("strip") {
            for (o, _) in out.iter_mut().zip(l.select(strip)?).filter(|(_, m)| !*m) {
                *o = None;
            }
        }
        if out.iter().all(Option::is_none) {
            return Err("frame : donne \"colors\", \"devices\", \"zones\" ou \"color\"".into());
        }
        self.frame = Some(Frame { colors: out, until: now + ms / 1000.0 });
        Ok(())
    }

    /// Image UDP : toutes les LED, ou une bande d'ecran (copiee sur toutes), ou deux bandes a la suite.
    pub fn udp_frame(&mut self, data: &[u8], now: f64) {
        let l = &self.layout;
        let px: Vec<Rgb> = data.as_chunks::<3>().0.iter().map(|c| c.map(f32::from)).collect();
        let mut out = vec![None; l.n];
        let strips = l.strips();
        if px.len() == l.n {
            out = px.into_iter().map(Some).collect();
        } else if let Some(first) = strips.first() {
            // OpenRGB annonce parfois plus de LED que la bande n'en a : le nombre de LED placees est accepte aussi
            let used = l.placed[l.range(*first)].iter().filter(|p| **p).count();
            let n = l.devices[*first].n;
            let Some(n) = [used, n].into_iter().find(|n| *n > 0 && (px.len() == *n || px.len() == n * 2)) else { return };
            for (k, di) in strips.iter().enumerate() {
                let part = if px.len() == n { &px[..] } else { match px.chunks(n).nth(k) { Some(p) => p, None => break } };
                for (o, c) in out[l.range(*di)].iter_mut().zip(part) {
                    *o = Some(*c);
                }
            }
        } else {
            return;
        }
        self.frame = Some(Frame { colors: out, until: now + 0.5 });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::layout::tests::{mouse, strip};

    pub fn state() -> State {
        let mut s = State::new(Config::default());
        s.screens = crate::layout::tests::desk();
        for d in [strip("ext", 60), strip("int", 54), mouse(0.0, 1200.0)] {
            s.cfg.devices.insert(d.key.clone(), crate::config::Device { alias: d.alias.clone(), place: d.place.clone(), ..Default::default() });
        }
        let devs = [strip("ext", 60), strip("int", 54), mouse(0.0, 1200.0)];
        s.rebuild(&devs);
        s.devs = vec![DevState::default(); 3];
        s
    }

    #[test]
    fn couleur_fixe_role_et_luminosite() {
        let mut s = state();
        s.cfg.set_mode("static");
        s.cfg.static_color = "ff0000".into();
        s.cfg.brightness = 50;
        let m = s.cfg.devices.get_mut("mouse|M").unwrap();
        (m.role, m.color, m.brightness) = ("color".into(), "0000ff".into(), 50);
        s.relayout();
        s.compose(&[], 1.0).unwrap();
        assert_eq!((s.out[0], s.out[114]), ([127.5, 0.0, 0.0], [0.0, 0.0, 63.75]));
        s.cfg.set_mode("off");
        s.compose(&[], 1.0).unwrap();
        assert!(s.out.iter().all(|c| *c == [0.0; 3]));
    }

    #[test]
    fn eteint_mais_visible_pour_un_effet() {
        let mut s = state();
        s.cfg.devices.get_mut("mouse|M").unwrap().on = false;
        let ext = s.cfg.devices.get_mut("ledstrip|ext").unwrap();
        (ext.on, ext.notifs_when_off) = (false, false);
        s.relayout();
        s.play(&json!({"steps": [{"ms": 0, "color": "ff0000"}]}), &Map::new(), None, false, 1.0).unwrap();
        s.compose(&[[1.0; 3]; 115], 1.5).unwrap();
        assert_eq!((s.out[0], s.out[60], s.out[114]), ([0.0; 3], [255.0, 0.0, 0.0], [255.0, 0.0, 0.0]));
    }

    #[test]
    fn les_led_absentes_copient_la_derniere_vraie() {
        let mut s = state();
        s.cfg.set_mode("ambilight");
        let screen: Vec<Rgb> = (0..115).map(|i| [i as f32 / 115.0, 0.0, 0.0]).collect();
        s.compose(&screen, 1.0).unwrap();
        assert!(s.out[54..60].iter().all(|c| *c == s.out[53]));
    }

    #[test]
    fn un_effet_prioritaire_garde_son_canal() {
        let mut s = state();
        let fx = |p: i32| json!({"priority": p, "fade_out": 200, "steps": [{"ms": 0, "color": "ff0000"}]});
        let none = Map::new();
        assert!(s.play(&fx(5), &none, None, false, 1.0).unwrap());
        assert!(!s.play(&fx(1), &none, None, false, 1.0).unwrap());
        assert!(s.play(&fx(1), &none, Some("autre"), false, 1.0).unwrap());
        s.stop(Some("main"), 2.0);
        assert!(s.play(&fx(1), &none, None, false, 2.0).unwrap());
        s.stop(None, 2.0);
        s.compose(&[], 2.5);
        assert!(!s.busy());
    }

    #[test]
    fn images_recues() {
        let mut s = state();
        let body = |v: Value| v.as_object().unwrap().clone();
        s.set_frame(&body(json!({"devices": {"souris": "red"}})), 100.0, 1.0).unwrap();
        s.compose(&[], 1.05);
        assert_eq!(s.out[114], [255.0, 0.0, 0.0]);
        s.compose(&[], 1.2);
        assert!(s.frame.is_none());
        for v in [json!({"colors": ["#f00", "#0f0"]}), json!({"colors": [["#f00"], ["#0f0"]]}), json!({"zones": {"left": "red"}}), json!({"color": "or", "device": "manette"})] {
            assert_eq!(s.set_frame(&body(v.clone()), 100.0, 1.0).is_ok(), !v.to_string().contains("manette"), "{v}");
        }
        assert!(s.set_frame(&body(json!({})), 100.0, 1.0).is_err());
        s.udp_frame(&[9; 54 * 3], 1.0);
        let f = s.frame.take().unwrap().colors;
        assert_eq!((f[0], f[59], f[60], f[114]), (Some([9.0; 3]), None, Some([9.0; 3]), None));
        s.udp_frame(&[9; 115 * 3], 1.0);
        assert!(s.frame.take().unwrap().colors.iter().all(Option::is_some));
        s.udp_frame(&[9; 10], 1.0);
        assert!(s.frame.is_none());
    }
}
