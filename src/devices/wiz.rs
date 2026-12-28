// SPDX-License-Identifier: GPL-3.0-or-later
//! Ampoules WiZ (Philips et autres), pilotees sur le reseau local sans OpenRGB.
//!
//! L'ampoule a des LED rouges, vertes et bleues, et d'autres LED, blanches, bien plus puissantes. Un blanc demande en
//! rouge + vert + bleu n'allume que les premieres : il est faible et tire sur le violet. Lueur demande donc les blancs
//! par leur temperature, et ajoute du vrai blanc aux couleurs pales.
//!
//! Mesure sur une BEK01 : son Wi-Fi ne se reveille qu'environ toutes les 1,2 s, une commande met donc 0 a 1,2 s a
//! arriver. Au-dela de 4 ou 5 commandes par seconde, elle les met en file et en perd. On envoie la couleur la plus
//! recente au plus 4 fois par seconde, et on la renvoie tant que l'ampoule ne l'a pas confirmee.
use crate::color::Rgb;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io,
    net::{Ipv4Addr, UdpSocket},
    time::{Duration, Instant},
};

const PORT: u16 = 38899;
pub const MAX_FPS: u32 = 4;
/// Pas de confirmation apres ce delai : on renvoie.
const RESEND: f64 = 1.5;
const GET_PILOT: &[u8] = br#"{"method":"getPilot","params":{}}"#;

pub struct Bulb {
    pub mac: String,
    pub ip: String,
    /// L'ampoule refuse les commandes (reglage de securite de l'appli WiZ).
    pub locked: bool,
    sock: UdpSocket,
    /// Derniere commande confirmee.
    done: Option<Value>,
    /// Derniere commande envoyee : numero, commande, heure.
    sent: Option<(u64, Value, f64)>,
    seq: u64,
    seen: f64,
    asked: f64,
    white: bool,
}

/// Lumiere (rouge, vert, bleu, maximum a 1) d'un blanc de cette temperature.
fn white_light(kelvin: f32) -> Rgb {
    let t = kelvin / 100.0;
    let g = 99.4708 * t.ln() - 161.1196;
    let b = 138.5177 * (t - 10.0).ln() - 305.0448;
    let light = |v: f32| (v.clamp(0.0, 255.0) / 255.0).powf(2.2);
    [1.0, light(g), light(b)]
}

/// Blanc le plus proche d'une couleur (maximum a 1) : temperature et ecart. Plus chaud que 4300 K, un blanc ressemble trop
/// a un orange pale (le corail de Lueur, par exemple) : il reste en couleur.
fn nearest_white(c: Rgb) -> (f32, f32) {
    let gap = |k: f32| { let w = white_light(k); (0..3).map(|i| (w[i] - c[i]).powi(2)).sum::<f32>().sqrt() };
    (43..=65).map(|k| k as f32 * 100.0).map(|k| (k, gap(k))).min_by(|a, b| a.1.total_cmp(&b.1)).expect("temperatures")
}

/// Commande pour une couleur. `was_white` : l'ampoule est deja en blanc (elle y reste un peu plus longtemps, pour ne pas
/// hesiter entre les deux facons de faire). `warmth` : teinte du blanc choisie, de 0 a 100 (plus chaud).
fn params(c: Rgb, warmth: i32, was_white: bool) -> Value {
    let max = c[0].max(c[1]).max(c[2]).min(255.0);
    if max < 3.0 {
        return json!({"state": false});
    }
    let n = c.map(|v| v / max);
    // sous 10 % la plupart des ampoules ne baissent plus leur variateur : on baisse les couleurs a la place
    let percent = max / 2.55;
    let dimming = percent.round().clamp(10.0, 100.0) as u32;
    let (kelvin, gap) = nearest_white(n);
    if percent >= 10.0 && gap < if was_white { 0.18 } else { 0.12 } {
        let kelvin = kelvin - (kelvin - 2700.0) * warmth.clamp(0, 100) as f32 / 100.0;
        return json!({"state": true, "temp": (kelvin / 50.0).round() as u32 * 50, "dimming": dimming});
    }
    let min = n[0].min(n[1]).min(n[2]);
    let sat = 1.0 - min; // n a son maximum a 1
    let dark = (percent / 10.0).min(1.0);
    let color = |v: f32| ((v - min) / sat * (2.0 * sat).min(1.0) * 255.0 * dark).round() as u32;
    let white = if sat > 0.5 { 256.0 * (1.0 - sat) } else { 128.0 + 127.0 * (1.0 - 2.0 * sat) };
    json!({"state": true, "r": color(n[0]), "g": color(n[1]), "b": color(n[2]), "w": (white * dark).round() as u32, "dimming": dimming})
}

impl Bulb {
    pub fn new(mac: &str, ip: &str, now: f64) -> io::Result<Self> {
        let sock = UdpSocket::bind("0.0.0.0:0")?;
        sock.set_nonblocking(true)?;
        Ok(Self {
            mac: mac.into(), ip: ip.into(), locked: false, sock, done: None, sent: None, seq: 0,
            seen: now, // on lui laisse le temps de repondre au debut
            asked: 0.0, white: false,
        })
    }

    pub fn key(mac: &str) -> String {
        format!("light|WiZ|{mac}")
    }

    fn command(&mut self, params: Value, now: f64) {
        self.seq += 1;
        let msg = json!({"id": self.seq, "method": "setPilot", "params": params});
        let _ = self.sock.send_to(msg.to_string().as_bytes(), (self.ip.as_str(), PORT));
        self.sent = Some((self.seq, params, now));
    }

    /// Lit les reponses deja arrivees. Les ampoules recentes refusent les commandes (-32602 ou -32605) tant que
    /// « Autoriser tous les controles » n'est pas active dans l'appli WiZ.
    fn read(&mut self, now: f64) {
        let mut buf = [0; 2048];
        // une erreur ICMP (ampoule injoignable) arrive aussi par ici : on l'ignore
        while let Ok(n) = self.sock.recv(&mut buf) {
            let Ok(msg) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
            if !self.answers(now) {
                self.done = None; // elle revient (coupee a l'interrupteur) : on renvoie la couleur
            }
            self.seen = now;
            let code = msg["error"]["code"].as_i64();
            let locked = matches!(code, Some(-32602 | -32605));
            if locked && !self.locked {
                crate::warn!("ampoule {} : commandes refusees ({})", self.mac, msg["error"]);
            }
            self.locked = locked;
            if let Some((id, params, _)) = &self.sent && msg["id"].as_u64() == Some(*id) && code.is_none() {
                self.done = Some(params.clone());
            }
        }
    }

    /// Lit les reponses ; si rien n'a circule depuis 5 s, demande son etat a l'ampoule pour savoir si elle repond.
    pub fn keepalive(&mut self, now: f64) {
        self.read(now);
        let sent = self.sent.as_ref().map_or(0.0, |s| s.2);
        if now - self.seen.max(self.asked) > 5.0 && now - sent > 5.0 {
            let _ = self.sock.send_to(GET_PILOT, (self.ip.as_str(), PORT));
            self.asked = now;
        }
    }

    /// Faux si l'ampoule ne repond plus (eteinte a l'interrupteur).
    pub fn answers(&self, now: f64) -> bool {
        now - self.seen < 15.0
    }

    /// Renvoie vrai tant que l'ampoule n'a pas confirme la couleur (faux si elle ne repond plus).
    pub fn send(&mut self, c: Rgb, warmth: i32, now: f64, fps: u32) -> bool {
        self.keepalive(now);
        let want = params(c, warmth, self.white);
        if self.done.as_ref() == Some(&want) {
            return false;
        }
        if let Some((_, last, t)) = &self.sent {
            let wait = if *last == want { RESEND } else { 1.0 / fps.clamp(1, MAX_FPS) as f64 };
            if now - t < wait {
                return self.answers(now);
            }
        }
        self.white = want.get("temp").is_some();
        self.command(want, now);
        self.answers(now)
    }

    pub fn off(&mut self, now: f64) {
        self.command(json!({"state": false}), now);
        self.done = None;
    }
}

// ---------- recherche sur le reseau ----------

fn ask(ip: &str, msg: &[u8]) -> Option<Value> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    s.send_to(msg, (ip, PORT)).ok()?;
    let mut buf = [0; 2048];
    let n = s.recv(&mut buf).ok()?;
    serde_json::from_slice(&buf[..n]).ok()
}

/// L'ampoule accepte-t-elle les commandes ? On lui renvoie son propre etat : rien ne change.
/// Pas de reponse : on ne peut pas savoir, on ne bloque pas.
pub fn can_control(ip: &str) -> bool {
    let Some(state) = ask(ip, GET_PILOT) else { return true };
    let msg = json!({"method": "setPilot", "params": {"state": state["result"]["state"].as_bool().unwrap_or(false)}});
    ask(ip, msg.to_string().as_bytes()).is_none_or(|r| r.get("error").is_none())
}

fn local_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").ok()?; // aucun paquet envoye : donne juste l'adresse de la carte reseau
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

/// Cherche les ampoules du reseau local, ou a une adresse precise. Renvoie (mac, adresse).
/// Diffusion, plus une question a chaque adresse du reseau (certaines box filtrent la diffusion).
pub fn find(wait: f64, ip: Option<Ipv4Addr>) -> BTreeMap<String, String> {
    let mut found = BTreeMap::new();
    let Ok(s) = UdpSocket::bind("0.0.0.0:0") else { return found };
    let _ = s.set_broadcast(true);
    let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
    let targets: Vec<Ipv4Addr> = match (ip, local_ip()) {
        (Some(ip), _) => vec![ip],
        (None, Some(me)) => {
            let [a, b, c, _] = me.octets();
            (1..=255).map(|d| Ipv4Addr::new(a, b, c, d)).chain([Ipv4Addr::BROADCAST]).collect()
        }
        (None, None) => vec![Ipv4Addr::BROADCAST],
    };
    let start = Instant::now();
    let mut next = 0.0;
    let mut buf = [0; 2048];
    while start.elapsed().as_secs_f64() < wait {
        // on repose la question chaque seconde : un paquet peut se perdre
        if start.elapsed().as_secs_f64() >= next {
            for t in &targets {
                let _ = s.send_to(GET_PILOT, (*t, PORT));
            }
            next += 1.0;
        }
        if let Ok((n, from)) = s.recv_from(&mut buf)
            && let Ok(v) = serde_json::from_slice::<Value>(&buf[..n])
            && let Some(mac) = v["result"]["mac"].as_str()
        {
            found.insert(mac.to_string(), from.ip().to_string());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_blanc_utilise_les_led_blanches_a_fond() {
        assert_eq!(params([255.0; 3], 0, false), json!({"state": true, "temp": 6500, "dimming": 100}));
        assert_eq!(params([255.0; 3], 100, false)["temp"], 2700);
        assert_eq!(params([128.0; 3], 0, false)["dimming"], 50);
        let warm = params([255.0, 175.0, 95.0], 0, false);
        assert!((4300..=4800).contains(&warm["temp"].as_u64().unwrap()), "{warm}");
    }

    #[test]
    fn une_couleur_vive_reste_en_couleur() {
        assert_eq!(params([255.0, 0.0, 0.0], 0, false), json!({"state": true, "r": 255, "g": 0, "b": 0, "w": 0, "dimming": 100}));
        for c in [[255.0, 106.0, 0.0], [0.0, 80.0, 255.0], [255.0, 107.0, 69.0], [255.0, 160.0, 0.0]] {
            assert!(params(c, 0, true).get("temp").is_none(), "{c:?}");
        }
        let pale = params([255.0, 127.0, 127.0], 0, false);
        assert_eq!((pale["r"].as_u64(), pale["g"].as_u64()), (Some(255), Some(0)));
        assert!((120..=130).contains(&pale["w"].as_u64().unwrap()));
    }

    #[test]
    fn le_sombre_descend_sous_le_variateur() {
        assert_eq!(params([0.0; 3], 0, false), json!({"state": false}));
        let c = params([12.0, 0.0, 0.0], 0, false);
        assert_eq!((c["dimming"].as_u64(), c["r"].as_u64()), (Some(10), Some(120)));
    }
}
