// SPDX-License-Identifier: GPL-3.0-or-later
//! Les appareils : ceux d'OpenRGB et les ampoules WiZ, vus de la meme facon par le moteur.
//! Tout se passe dans le fil du moteur : la connexion a OpenRGB n'est jamais partagee.
pub mod openrgb;
pub mod wiz;

use crate::{
    color::{Rgb, to_bytes},
    config::{Config, WizBulb},
    layout::Matrix,
};
use openrgb::{Client, Controller, Server};
use std::{collections::BTreeMap, io};
use wiz::Bulb;

/// Images par seconde au plus, si l'utilisateur n'a rien choisi.
fn default_fps(kind: &str, name: &str) -> u32 {
    match kind {
        "light" => wiz::MAX_FPS,
        // les bandes Robobloq mettent en file ce qu'elles ne suivent pas : a 60 images/s elles prennent du retard
        _ if name.starts_with("Robobloq") => 30,
        "mouse" | "keyboard" | "mousemat" | "headset" | "headset_stand" | "gamepad" | "keypad" | "microphone" | "speaker" => 20,
        "motherboard" | "dram" | "gpu" | "cooler" | "case" | "storage" => 30,
        _ => 60,
    }
}

enum Link {
    OpenRgb { index: usize, controller: Box<Controller>, direct: bool },
    Wiz(Box<Bulb>),
}

pub struct Dev {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub vendor: String,
    pub n: usize,
    pub zones: Vec<(usize, Option<Matrix>)>,
    link: Link,
    last: Vec<[u8; 3]>,
    last_t: f64,
}

impl Dev {
    pub fn fps(&self, chosen: Option<u32>) -> u32 {
        let fps = chosen.unwrap_or_else(|| default_fps(&self.kind, &self.name)).clamp(1, 60);
        if self.is_wiz() { fps.min(wiz::MAX_FPS) } else { fps }
    }

    pub fn is_wiz(&self) -> bool {
        matches!(self.link, Link::Wiz(_))
    }

    pub fn answers(&self, now: f64) -> bool {
        match &self.link { Link::Wiz(b) => b.answers(now), _ => true }
    }

    pub fn locked(&self) -> bool {
        matches!(&self.link, Link::Wiz(b) if b.locked)
    }
}

#[derive(Default)]
pub struct Bus {
    client: Option<Client>,
    server: Server,
    pub devs: Vec<Dev>,
    checked: f64,
}

impl Bus {
    pub fn connected(&self) -> bool {
        self.client.is_some()
    }

    /// Lance OpenRGB s'il ne repond pas. Renvoie ce qui a ete fait, ou None s'il tourne deja.
    pub fn start_server(&mut self, cfg: &Config) -> Option<&'static str> {
        if openrgb::listening(&cfg.openrgb) { None } else { Some(self.server.start(&cfg.openrgb)) }
    }

    pub fn connect(&mut self, cfg: &Config, now: f64) -> io::Result<()> {
        let (client, found) = Client::connect(&cfg.openrgb)?;
        self.client = Some(client);
        self.checked = now;
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let bulbs = self.devs.drain(..).filter(Dev::is_wiz).collect::<Vec<_>>();
        for (index, c) in found.into_iter().enumerate() {
            // cle stable : numero de serie, ou rang parmi les appareils du meme nom
            let base = format!("{}|{}", c.kind, c.name);
            let key = if c.serial.is_empty() {
                let k = seen.entry(base.clone()).or_default();
                *k += 1;
                format!("{base}|#{}", *k - 1)
            } else {
                format!("{base}|{}", c.serial)
            };
            self.devs.push(Dev {
                key, name: c.name.clone(), kind: c.kind.into(), vendor: c.vendor.clone(), n: c.leds, zones: c.zones.clone(),
                link: Link::OpenRgb { index, controller: Box::new(c), direct: false }, last: Vec::new(), last_t: 0.0,
            });
        }
        self.devs.extend(bulbs);
        self.set_bulbs(&cfg.wiz, now);
        crate::info!("OpenRGB : {} appareils ({})", self.devs.len(), self.devs.iter().map(|d| d.name.as_str()).collect::<Vec<_>>().join(", "));
        Ok(())
    }

    /// Les ampoules WiZ restent : elles n'ont pas besoin d'OpenRGB.
    pub fn disconnect(&mut self) {
        self.client = None;
        self.devs.retain(Dev::is_wiz);
    }

    /// Ampoules enregistrees. Une ampoule deja connue garde sa derniere couleur confirmee.
    pub fn set_bulbs(&mut self, bulbs: &[WizBulb], now: f64) {
        self.devs.retain(|d| match &d.link { Link::Wiz(b) => bulbs.iter().any(|x| x.mac == b.mac), _ => true });
        for w in bulbs {
            let known = self.devs.iter_mut().find_map(|d| match &mut d.link { Link::Wiz(b) if b.mac == w.mac => Some(b), _ => None });
            if let Some(b) = known {
                b.ip = w.ip.clone();
                continue;
            }
            let Ok(bulb) = Bulb::new(&w.mac, &w.ip, now) else { continue };
            let end = w.mac.get(w.mac.len().saturating_sub(4)..).unwrap_or_default().to_uppercase();
            self.devs.push(Dev {
                key: Bulb::key(&w.mac), name: if w.name.is_empty() { format!("Ampoule WiZ {end}") } else { w.name.clone() },
                kind: "light".into(), vendor: "WiZ".into(), n: 1, zones: vec![(1, None)],
                link: Link::Wiz(Box::new(bulb)), last: Vec::new(), last_t: 0.0,
            });
        }
    }

    /// OpenRGB a-t-il trouve ou perdu un appareil ? (question posee toutes les 2 s)
    pub fn changed(&mut self, now: f64) -> io::Result<bool> {
        match &mut self.client {
            Some(c) if now - self.checked >= 2.0 => { self.checked = now; c.changed() }
            _ => Ok(false),
        }
    }

    /// Cherche les nouveaux appareils. Si c'est Lueur qui a lance OpenRGB, on le redemarre : certains pilotes (Logitech
    /// sans fil) ne revoient pas l'appareil avec une simple recherche.
    pub fn rescan(&mut self) -> io::Result<()> {
        if self.server.stop() {
            self.disconnect();
            return Ok(());
        }
        self.client.as_mut().map_or(Ok(()), Client::rescan)
    }

    pub fn stop_server(&mut self) {
        self.client = None;
        if !self.server.stop() && let Some(exe) = openrgb::find_exe().filter(|e| e.starts_with(crate::paths::app_dir())) {
            crate::system::kill(&exe); // laisse par un Lueur precedent
        }
    }

    /// Envoie ses couleurs a un appareil, si quelque chose a change et si son rythme le permet.
    /// Renvoie vrai s'il reste quelque chose a envoyer : le moteur doit repasser bientot.
    pub fn send(&mut self, di: usize, colors: &[Rgb], warmth: i32, now: f64, fps: u32) -> io::Result<bool> {
        let d = &mut self.devs[di];
        if d.n == 0 {
            return Ok(false);
        }
        let (index, controller, direct) = match &mut d.link {
            Link::Wiz(b) => return Ok(b.send(colors[0], warmth, now, fps)),
            Link::OpenRgb { index, controller, direct } => (*index, controller, direct),
        };
        let bytes: Vec<[u8; 3]> = colors.iter().map(|c| to_bytes(*c)).collect();
        let same = d.last.len() == bytes.len()
            && d.last.iter().zip(&bytes).all(|(a, b)| (0..3).all(|k| a[k].abs_diff(b[k]) < 2));
        // rien de visible n'a change : juste un rappel toutes les 2 s, qui finit aussi le dernier pas
        if same && now - d.last_t < 2.0 {
            return Ok(false);
        }
        // un peu de marge : le moteur tourne au meme rythme que l'appareil, un tour en avance ne doit pas etre perdu
        if now - d.last_t < 0.9 / fps as f64 {
            return Ok(true);
        }
        let Some(client) = &mut self.client else { return Ok(false) };
        if !*direct {
            client.set_direct(index, controller)?;
            *direct = true;
        }
        client.set_colors(index, colors)?;
        (d.last, d.last_t) = (bytes, now);
        Ok(false)
    }

    /// Appareil que Lueur ne touche pas : on regarde seulement si l'ampoule repond encore.
    pub fn idle(&mut self, di: usize, now: f64) {
        if let Link::Wiz(b) = &mut self.devs[di].link {
            b.keepalive(now);
        }
    }

    /// Eteint un appareil avant l'arret ou la veille du PC.
    pub fn off(&mut self, di: usize, now: f64) -> io::Result<()> {
        let d = &mut self.devs[di];
        d.last.clear();
        match (&mut d.link, &mut self.client) {
            (Link::Wiz(b), _) => b.off(now),
            (Link::OpenRgb { index, controller, direct }, Some(c)) if d.n > 0 => {
                if !*direct {
                    c.set_direct(*index, controller)?;
                }
                c.set_colors(*index, &vec![[0.0; 3]; d.n])?;
                *direct = !c.set_off(*index, controller)?;
            }
            _ => {}
        }
        Ok(())
    }
}
