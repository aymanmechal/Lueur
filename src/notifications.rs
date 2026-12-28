// SPDX-License-Identifier: GPL-3.0-or-later
//! Notifications Windows : les LED respirent dans la couleur de l'appli.
//!
//! Windows range les notifications dans une base SQLite. On la lit avec le SQLite de Windows (winsqlite3.dll), en
//! lecture seule, et seulement quand elle a change.
use crate::{config::Rule, engine::{Hub, State}};
use serde_json::{Map, json};
use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::PathBuf,
    ptr, thread,
    time::Duration,
};

/// Identifiants Windows d'AyBar (installe, lance depuis les sources).
const AYBAR: [&str; 2] = ["com.aymanmechal.aybar", "AyBar"];

/// Origine d'une notification montree par AyBar.
struct Source {
    app: String,
    label: String,
    color: String,
    at: f64,
}

#[derive(Default)]
pub struct Notifs {
    /// Applis qui ont deja notifie : identifiant, heure et nom donne par AyBar.
    pub seen: HashMap<String, (f64, String)>,
    pub last: Option<String>,
    announced: Option<Source>,
    aybar_at: Option<f64>,
}

impl State {
    pub fn breathe(&mut self, rule: &Rule, now: f64) {
        if rule.times == 0 {
            return;
        }
        let ms = rule.ms.clamp(100.0, 5000.0);
        let fx = json!({"name": "notification", "base": "black", "priority": -10, "fade_out": 250,
            "steps": [{"type": "pulse", "color": rule.color, "period": ms, "min": 0.12, "ms": ms * rule.times.min(10) as f64}]});
        if self.play(&fx, &Map::new(), Some("notif"), true, now).is_ok() {
            self.notifs.last = Some(rule.label.clone());
        }
    }

    // Les notifications montrees par AyBar (dont WhatsApp ouvert dans AyBar) arrivent toutes sous son identifiant.
    // AyBar dit d'ou vient chacune (/notif/from) : elle prend la couleur de l'appli d'origine, ou a defaut celle que
    // propose AyBar, au rythme de sa regle. L'annonce et la notification arrivent a quelques ms d'ecart, dans un ordre
    // ou dans l'autre : chacune attend l'autre 3 s au plus.

    fn breathe_for(&mut self, src: Option<Source>, now: f64) {
        let apps = &self.cfg.notifications.apps;
        let own = AYBAR.iter().find_map(|a| apps.get(*a)).cloned();
        let rule = match src {
            Some(s) if apps.contains_key(&s.app) => apps.get(&s.app).cloned(),
            Some(s) if !s.color.is_empty() => own.map(|r| Rule { color: s.color, label: if s.label.is_empty() { r.label } else { s.label }, ..r }),
            _ => own,
        };
        if let Some(r) = rule {
            self.breathe(&r, now);
        }
    }

    /// AyBar annonce l'origine de sa notification.
    pub fn notified_from(&mut self, app: String, label: String, color: String, now: f64) {
        self.notifs.seen.insert(app.clone(), (now, label.clone()));
        let src = Source { app, label, color, at: now };
        if self.notifs.aybar_at.take().is_some_and(|t| now - t < 3.0) {
            self.breathe_for(Some(src), now); // deja montree : la bonne couleur prend la place
        } else {
            self.notifs.announced = Some(src);
        }
    }

    /// Une notification vient d'arriver dans Windows.
    fn notified(&mut self, app: &str, now: f64) {
        self.notifs.seen.entry(app.into()).or_default().0 = now;
        if AYBAR.contains(&app) {
            let src = self.notifs.announced.take().filter(|s| now - s.at < 3.0);
            if src.is_none() {
                self.notifs.aybar_at = Some(now);
            }
            self.breathe_for(src, now);
        } else if let Some(rule) = self.cfg.notifications.apps.get(app).cloned() {
            self.breathe(&rule, now);
        }
    }
}

// ---------- lecture de la base de Windows ----------

#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "C" {
    fn sqlite3_open_v2(file: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, stmt: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_int64(stmt: *mut c_void, col: c_int) -> i64;
    fn sqlite3_column_text(stmt: *mut c_void, col: c_int) -> *const c_char;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
}

const ROW: c_int = 100;
const DONE: c_int = 101;
const READ_ONLY: c_int = 1;

struct Db(*mut c_void);

impl Db {
    fn open(file: &str) -> Option<Self> {
        let mut db = ptr::null_mut();
        unsafe {
            let r = sqlite3_open_v2(CString::new(file).ok()?.as_ptr(), &mut db, READ_ONLY, ptr::null());
            let db = Db(db);
            sqlite3_busy_timeout(db.0, 1000);
            (r == 0).then_some(db)
        }
    }

    /// Lignes (nombre, texte) d'une requete.
    fn rows(&self, sql: &str) -> Result<Vec<(i64, String)>, c_int> {
        let mut out = Vec::new();
        unsafe {
            let mut stmt = ptr::null_mut();
            let r = sqlite3_prepare_v2(self.0, CString::new(sql).expect("sql").as_ptr(), -1, &mut stmt, ptr::null_mut());
            if r != 0 {
                return Err(r);
            }
            let end = loop {
                match sqlite3_step(stmt) {
                    ROW => {
                        let text = sqlite3_column_text(stmt, 1);
                        let text = if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into() };
                        out.push((sqlite3_column_int64(stmt, 0), text));
                    }
                    code => break code,
                }
            };
            sqlite3_finalize(stmt);
            if end == DONE { Ok(out) } else { Err(end) }
        }
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0) };
    }
}

pub fn watch(hub: &Hub) {
    let file = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Notifications\wpndatabase.db");
    let mut db: Option<Db> = None;
    let (mut version, mut last) = (0, None);
    while hub.running() {
        thread::sleep(Duration::from_millis(500));
        if !hub.lock().cfg.notifications.enabled {
            (db, last) = (None, None);
            continue;
        }
        let Some(d) = &db else { db = Db::open(&file.to_string_lossy()); version = 0; continue };
        // data_version change quand un autre programme ecrit dans la base : le reste du temps, on ne lit rien d'autre
        let read = d.rows("pragma data_version").and_then(|v| {
            let v = v.first().map_or(0, |r| r.0);
            if v == version {
                return Ok(Vec::new());
            }
            version = v;
            match last {
                None => d.rows("select coalesce(max(Id), 0), '' from Notification").map(|r| { last = r.first().map(|r| r.0); Vec::new() }),
                Some(id) => d.rows(&format!(
                    "select n.Id, h.PrimaryId from Notification n join NotificationHandler h on h.RecordId = n.HandlerId \
                     where n.Type = 'toast' and n.Id > {id} order by n.Id")),
            }
        });
        match read {
            Ok(rows) if rows.is_empty() => {}
            Ok(rows) => {
                let mut s = hub.lock();
                for (id, app) in rows {
                    last = last.max(Some(id));
                    s.notified(&app, hub.now());
                }
                hub.changed(&mut s);
            }
            Err(_) => db = None, // base occupee ou remplacee : on la rouvre
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::engine::tests::state;

    fn color(s: &mut crate::engine::State, now: f64) -> [u8; 3] {
        s.cfg.set_mode("off");
        // au milieu d'une respiration : pleine couleur
        let _ = s.effects.get("notif").expect("respiration");
        crate::color::to_bytes(s.preview_at(now + 0.25))
    }

    #[test]
    fn aybar_dit_d_ou_vient_la_notification() {
        let rule = |c: &str| serde_json::from_value(serde_json::json!({"color": c, "label": c})).unwrap();
        let mut s = state();
        s.cfg.notifications.apps = [("AyBar".into(), rule("0000ff")), ("wa".into(), rule("00ff00"))].into();
        // annonce avant la notification
        s.notified_from("wa".into(), String::new(), String::new(), 10.0);
        s.notified("AyBar", 10.1);
        assert_eq!(color(&mut s, 10.1), [0, 255, 0]);
        // annonce juste apres : la bonne couleur prend la place
        s.notified("AyBar", 20.0);
        assert_eq!(color(&mut s, 20.0), [0, 0, 255]);
        s.notified_from("foot".into(), "Foot".into(), "ff0000".into(), 20.3);
        assert_eq!(color(&mut s, 20.3), [255, 0, 0]);
        assert_eq!(s.notifs.last.as_deref(), Some("Foot"));
        // annonce trop vieille : couleur d'AyBar
        s.notified_from("wa".into(), String::new(), String::new(), 30.0);
        s.notified("AyBar", 40.0);
        assert_eq!(color(&mut s, 40.0), [0, 0, 255]);
    }
}
