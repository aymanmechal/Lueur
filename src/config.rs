// SPDX-License-Identifier: GPL-3.0-or-later
//! Reglages (%APPDATA%\Lueur\config.json) : valeurs par defaut, lecture tolerante, ecriture atomique.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

pub const API_PORT: u16 = 6743;
pub const UDP_PORT: u16 = 6744;
pub const OPENRGB_PORT: u16 = 6742;

pub const PROFILES: [&str; 3] = ["leger", "equilibre", "cine"];
pub const ROLES: [&str; 4] = ["sync", "color", "effects", "off"];

/// Version du format. 2 : nouvel ambilight, les reglages des profils de la version 1 n'ont plus le meme sens.
const SCHEMA: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub fps: u32,
    /// 0 : instantane, 0.9 : tres doux.
    pub smoothing: f64,
    /// 1 : les couleurs de l'ecran telles quelles.
    pub saturation: f64,
    /// Largeur du bord d'ecran lu (part de l'ecran).
    pub depth: f64,
    /// 2.2 : la lumiere de l'ecran telle quelle. Plus haut : plus de noirs.
    pub gamma: f64,
}

impl Profile {
    pub fn default_for(name: &str) -> Self {
        match name {
            "leger" => Self { fps: 20, smoothing: 0.50, saturation: 1.6, depth: 0.14, gamma: 2.1 },
            "cine" => Self { fps: 60, smoothing: 0.25, saturation: 2.1, depth: 0.12, gamma: 2.1 },
            _ => Self { fps: 30, smoothing: 0.38, saturation: 1.9, depth: 0.13, gamma: 2.1 },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenRgb {
    pub host: String,
    pub port: u16,
    pub launch: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ambilight {
    pub black_threshold: f64,
    /// Correction du blanc des bandes LED (rouge, vert, bleu).
    pub white_balance: [f64; 3],
    pub auto_black_bars: bool,
    /// pc : tout l'ecran ; tiktok : seulement le cadre de la video.
    pub source: String,
    pub tiktok_zone: [f64; 4],
    /// Ecran source : identifiant du moniteur, ou vide (chaque appareil lit l'ecran ou il est pose).
    pub screen: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    #[serde(default = "coral")]
    pub color: String,
    #[serde(default = "two")]
    pub times: u32,
    #[serde(default)]
    pub label: String,
    #[serde(default = "half_second")]
    pub ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notifications {
    pub enabled: bool,
    pub apps: BTreeMap<String, Rule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Updates {
    pub auto_check: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WizBulb {
    pub mac: String,
    pub ip: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hours {
    pub from: String,
    pub to: String,
}

/// Ou est l'appareil, dans le repere du bureau Windows (pixels).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Place {
    /// Bande collee autour d'un ecran : nombre de LED par cote, dans l'ordre du cable.
    Frame {
        screen: String,
        #[serde(default)]
        screen_id: String,
        #[serde(default)]
        segments: Vec<(String, u32)>,
        #[serde(default = "clockwise")]
        dir: String,
        #[serde(default)]
        gap: f64,
    },
    /// Rectangle pose sur le plan (souris, clavier, tour...).
    Spot {
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
        #[serde(default = "spot_w")]
        w: f64,
        #[serde(default = "spot_h")]
        h: f64,
        #[serde(default = "quarter")]
        spread: f64,
    },
}

fn coral() -> String { "ff6b45".into() }
fn clockwise() -> String { "cw".into() }
fn two() -> u32 { 2 }
fn half_second() -> f64 { 500.0 }
fn spot_w() -> f64 { 80.0 }
fn spot_h() -> f64 { 40.0 }
fn quarter() -> f64 { 0.25 }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub alias: String,
    /// sync, color, effects ou off
    pub role: String,
    pub color: String,
    pub brightness: u32,
    pub max_fps: Option<u32>,
    pub place: Option<Place>,
    pub off_with_pc: bool,
    pub on: bool,
    /// Allume seulement a ces heures.
    pub hours: Option<Hours>,
    /// Eteint, il s'allume quand meme pour les notifications et les effets.
    pub notifs_when_off: bool,
    /// Teinte du blanc : -100 (plus froid) a 100 (plus chaud).
    pub warmth: i32,
    /// Reactivite a l'ecran : doux, normal ou vif.
    pub speed: String,
}

impl Default for Device {
    fn default() -> Self {
        Self {
            alias: String::new(), role: "sync".into(), color: coral(), brightness: 100, max_fps: None, place: None,
            off_with_pc: true, on: true, hours: None, notifs_when_off: true, warmth: 0, speed: "normal".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub schema: u32,
    pub api_port: u16,
    pub udp_port: u16,
    pub openrgb: OpenRgb,
    pub mode: String,
    #[serde(rename = "_last_mode")]
    pub last_mode: String,
    pub profile: String,
    pub auto_cine: bool,
    pub profiles: BTreeMap<String, Profile>,
    pub video_apps: Vec<String>,
    pub static_color: String,
    pub brightness: u32,
    pub effects_fps: u32,
    pub ambilight: Ambilight,
    pub theme: String,
    pub devices: BTreeMap<String, Device>,
    pub notifications: Notifications,
    pub updates: Updates,
    pub autostart: bool,
    pub power_off: bool,
    pub favorite_colors: Vec<String>,
    pub wiz: Vec<WizBulb>,
}

fn defaults() -> Value {
    json!({
        "schema": SCHEMA, "api_port": API_PORT, "udp_port": UDP_PORT,
        "openrgb": {"host": "127.0.0.1", "port": OPENRGB_PORT, "launch": true},
        "mode": "ambilight", "_last_mode": "ambilight", "profile": "equilibre", "auto_cine": true,
        "profiles": PROFILES.map(|p| (p, Profile::default_for(p))).into_iter().collect::<BTreeMap<_, _>>(),
        "video_apps": ["chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe",
            "vlc.exe", "mpc-hc64.exe", "mpc-be64.exe", "potplayermini64.exe", "mpv.exe", "wwahost.exe",
            "applicationframehost.exe", "stremio.exe", "plex.exe", "kodi.exe", "netflix.exe"],
        "static_color": "ff6b45", "brightness": 100, "effects_fps": 50,
        "ambilight": {"black_threshold": 10, "white_balance": [1.0, 0.89, 0.70], "auto_black_bars": true,
            "source": "pc", "tiktok_zone": [0.3418, 0.0, 0.6582, 1.0], "screen": ""},
        "theme": "auto", "devices": {},
        "notifications": {"enabled": true, "apps": {
            "com.squirrel.Discord.Discord": {"color": "5865f2", "times": 2, "label": "Discord"},
            "com.squirrel.DiscordPtb.DiscordPtb": {"color": "5865f2", "times": 2, "label": "Discord PTB"},
            "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App": {"color": "25d366", "times": 2, "label": "WhatsApp"}}},
        "updates": {"auto_check": true}, "autostart": true, "power_off": true, "favorite_colors": [], "wiz": [],
    })
}

/// Pose les reglages lus sur les valeurs par defaut. Une valeur du mauvais type est ignoree, pas tout le fichier.
fn merge(base: &mut Map<String, Value>, over: Map<String, Value>) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(Value::Object(b)), Value::Object(o)) => merge(b, o),
            (Some(b), v) if std::mem::discriminant(b) != std::mem::discriminant(&v) => {}
            (_, v) => { base.insert(k, v); }
        }
    }
}

fn from_value(raw: Map<String, Value>) -> Result<Config, serde_json::Error> {
    let mut raw = raw;
    if !raw.is_empty() && raw.get("schema").and_then(Value::as_u64).unwrap_or(1) < 2 {
        raw.remove("profiles");
        if let Some(a) = raw.get_mut("ambilight").and_then(Value::as_object_mut) {
            a.remove("white_balance");
        }
        raw.remove("schema");
    }
    let mut all = defaults();
    if raw.get("notifications").is_some_and(|n| n["apps"].is_object()) {
        all["notifications"]["apps"] = json!({}); // une appli retiree ne revient pas
    }
    merge(all.as_object_mut().expect("objet"), raw);
    // un appareil illisible repart de ses reglages de base, sans faire perdre les autres
    if let Some(devs) = all["devices"].as_object_mut() {
        for d in devs.values_mut() {
            if serde_json::from_value::<Device>(d.clone()).is_err() {
                *d = json!({});
            }
        }
    }
    serde_json::from_value(all)
}

fn file() -> PathBuf {
    crate::paths::data().join("config.json")
}

impl Default for Config {
    fn default() -> Self {
        from_value(Map::new()).expect("valeurs par defaut")
    }
}

impl Config {
    pub fn load() -> Self {
        let raw = match fs::read_to_string(file()) {
            Ok(t) => serde_json::from_str::<Map<String, Value>>(t.trim_start_matches('\u{feff}')).and_then(from_value),
            Err(_) => Ok(Self::default()),
        };
        raw.unwrap_or_else(|e| {
            crate::warn!("reglages illisibles, gardes dans config.json.abime ({e})");
            let _ = fs::rename(file(), file().with_extension("json.abime"));
            Self::default()
        })
    }

    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        let tmp = file().with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self).expect("reglages");
        if let Err(e) = fs::write(&tmp, text).and_then(|()| fs::rename(&tmp, file())) {
            crate::warn!("reglages pas enregistres : {e}");
        }
    }

    pub fn device(&self, key: &str) -> Device {
        self.devices.get(key).cloned().unwrap_or_default()
    }

    pub fn profile_of(&self, name: &str) -> Profile {
        self.profiles.get(name).copied().unwrap_or_else(|| Profile::default_for(name))
    }

    pub fn set_mode(&mut self, mode: &str) {
        self.mode = mode.into();
        if mode != "off" {
            self.last_mode = mode.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(v: Value) -> Config {
        from_value(v.as_object().unwrap().clone()).unwrap()
    }

    #[test]
    fn reprend_les_reglages_de_la_version_1() {
        let c = read(json!({
            "mode": "static", "_last_mode": "ambilight", "brightness": 40,
            "profiles": {"cine": {"fps": 60, "step": 3, "smoothing": 0.3, "saturation": 2.5, "depth": 0.12, "gamma": 2.0}},
            "ambilight": {"white_balance": [1.0, 0.95, 0.85], "source": "tiktok", "black_threshold": 12},
            "devices": {
                "ledstrip|A|1": {"alias": "interieure", "place": {"kind": "frame", "screen": "\\\\.\\DISPLAY2", "dir": "cw", "gap": 0,
                    "segments": [["left", 14], ["top", 26], ["right", 14], ["bottom", 0]], "screen_id": "abc"}},
                "gamepad|B|#0": {"place": {"kind": "spot", "x": 2759, "y": 1347, "w": 560, "h": 380, "spread": 0.25}, "max_fps": null},
                "mouse|C|#0": {"place": {"kind": "inconnu"}, "alias": 3}},
            "wiz": [{"mac": "08", "ip": "192.168.1.160", "name": ""}],
            "notifications": {"apps": {"x": {"label": "X", "times": 2, "color": "ff5900"}}},
        }));
        assert_eq!((c.mode.as_str(), c.brightness, c.schema), ("static", 40, 2));
        assert_eq!(c.profile_of("cine"), Profile::default_for("cine"));
        assert_eq!(c.ambilight.white_balance, [1.0, 0.89, 0.70]);
        assert_eq!((c.ambilight.source.as_str(), c.ambilight.black_threshold), ("tiktok", 12.0));
        assert!(matches!(&c.devices["ledstrip|A|1"].place, Some(Place::Frame { segments, .. }) if segments[1] == ("top".into(), 26)));
        assert!(matches!(c.devices["gamepad|B|#0"].place, Some(Place::Spot { w: 560.0, .. })));
        assert!(c.devices["mouse|C|#0"].place.is_none());
        assert_eq!(c.notifications.apps.len(), 1);
        assert_eq!(c.wiz.len(), 1);
    }

    #[test]
    fn une_valeur_du_mauvais_type_est_ignoree() {
        let c = read(json!({"brightness": "fort", "profile": "leger"}));
        assert_eq!((c.brightness, c.profile.as_str()), (100, "leger"));
    }

    #[test]
    fn garde_ce_qui_a_ete_enregistre() {
        let mut c = read(json!({}));
        c.profiles.get_mut("leger").unwrap().saturation = 2.0;
        c.ambilight.screen = "moniteur".into();
        let again = from_value(serde_json::to_value(&c).unwrap().as_object().unwrap().clone()).unwrap();
        assert_eq!(again.profile_of("leger").saturation, 2.0);
        assert_eq!(again.ambilight.screen, "moniteur");
    }
}
