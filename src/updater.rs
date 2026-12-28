// SPDX-License-Identifier: GPL-3.0-or-later
//! Mises a jour depuis GitHub Releases : verification, telechargement, controle SHA-256, installation silencieuse.
use crate::{engine::Hub, paths, system};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, sync::Arc, thread, time::{Duration, SystemTime, UNIX_EPOCH}};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{HSTRING, PCWSTR, w},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/aymanmechal/Lueur/releases/latest";

#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub current: &'static str,
    pub latest: Option<String>,
    /// idle, checking, uptodate, available, downloading, installing ou error
    pub status: &'static str,
    pub notes: String,
    pub progress: u32,
    pub error: Option<String>,
    pub checked: Option<f64>,
    pub can_install: bool,
    pub url: Option<String>,
    #[serde(skip)]
    setup: Option<Setup>,
}

#[derive(Clone, Debug)]
struct Setup {
    name: String,
    url: String,
    sha256: String,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            current: VERSION, latest: None, status: "idle", notes: String::new(), progress: 0, error: None, checked: None,
            can_install: paths::installed(), url: None, setup: None,
        }
    }
}

// ---------- HTTPS (WinHTTP, deja dans Windows) ----------

struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn new(h: *mut std::ffi::c_void) -> Result<Self, String> {
        if h.is_null() { Err(windows::core::Error::from_thread().message()) } else { Ok(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Telecharge une adresse https par morceaux. `each` recoit chaque morceau et la taille totale annoncee.
fn download(url: &str, mut each: impl FnMut(&[u8], u64) -> Result<(), String>) -> Result<(), String> {
    let (host, path) = url.strip_prefix("https://").and_then(|u| u.split_once('/')).ok_or("adresse invalide")?;
    let err = |e: windows::core::Error| e.message();
    unsafe {
        let agent = HSTRING::from(format!("Lueur/{VERSION}"));
        let session = Handle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        let _ = WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let conn = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let req = Handle::new(WinHttpOpenRequest(
            conn.0, w!("GET"), &HSTRING::from(format!("/{path}")), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(req.0, None, None, 0, 0, 0).map_err(err)?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(err)?;
        let number = |what: u32| {
            let (mut v, mut n) = (0u32, 4u32);
            WinHttpQueryHeaders(req.0, what | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut v).cast()), &mut n, std::ptr::null_mut())
                .map(|()| v)
        };
        let code = number(WINHTTP_QUERY_STATUS_CODE).map_err(err)?;
        if code != 200 {
            return Err(format!("reponse {code}"));
        }
        let total = number(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0) as u64;
        let mut buf = vec![0u8; 128 * 1024];
        loop {
            let mut n = 0;
            WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).map_err(err)?;
            if n == 0 {
                return Ok(());
            }
            each(&buf[..n as usize], total)?;
        }
    }
}

fn text(url: &str) -> Result<String, String> {
    let mut out = Vec::new();
    download(url, |b, _| { out.extend(b); if out.len() > 4_000_000 { Err("reponse trop grosse".into()) } else { Ok(()) } })?;
    String::from_utf8(out).map_err(|e| e.to_string())
}

// ---------- verification ----------

fn version(v: &str) -> Vec<u32> {
    v.trim_start_matches('v').split('.').map_while(|p| p.parse().ok()).collect()
}

fn is_setup(name: &str) -> bool {
    name.strip_prefix("Lueur-Setup-").and_then(|n| n.strip_suffix(".exe")).is_some_and(|v| version(v).len() == 3)
}

/// Installateur d'une publication, avec son empreinte (donnee par GitHub, ou par le fichier SHA256SUMS).
fn setup(release: &Value) -> Option<Setup> {
    let assets = release["assets"].as_array()?;
    let exe = assets.iter().find(|a| a["name"].as_str().is_some_and(is_setup))?;
    let name = exe["name"].as_str()?.to_string();
    let sha256 = match exe["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")) {
        Some(d) => d.to_lowercase(),
        None => {
            let sums = assets.iter().find(|a| a["name"].as_str().is_some_and(|n| n.to_uppercase().starts_with("SHA256SUMS")))?;
            let list = text(sums["browser_download_url"].as_str()?).ok()?;
            list.lines().find_map(|l| l.split_once(char::is_whitespace).filter(|(_, n)| n.trim().trim_start_matches('*') == name))?.0.to_lowercase()
        }
    };
    Some(Setup { name, url: exe["browser_download_url"].as_str()?.into(), sha256 })
}

pub fn check(hub: &Hub) -> Status {
    {
        let mut s = hub.lock();
        if matches!(s.update.status, "checking" | "downloading" | "installing") {
            return s.update.clone();
        }
        (s.update.status, s.update.error) = ("checking", None);
    }
    let found = text(LATEST).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())).map(|r| (setup(&r), r));
    let mut s = hub.lock();
    let u = &mut s.update;
    u.checked = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs_f64());
    match found {
        Ok((setup, r)) => {
            let tag = r["tag_name"].as_str().unwrap_or_default();
            u.status = if version(tag) > version(VERSION) && setup.is_some() { "available" } else { "uptodate" };
            u.setup = setup;
            u.latest = Some(tag.trim_start_matches('v').into());
            u.notes = r["body"].as_str().unwrap_or_default().chars().take(4000).collect();
            u.url = r["html_url"].as_str().map(String::from);
        }
        Err(e) => {
            crate::warn!("verification : {e}");
            (u.status, u.error) = ("error", Some("Impossible de joindre GitHub. Vérifie ta connexion, puis réessaie.".into()));
        }
    }
    u.clone()
}

// ---------- installation ----------

pub fn install(hub: &Arc<Hub>) -> Result<Status, String> {
    let mut s = hub.lock();
    if !s.update.can_install {
        return Err("Version de développement : pas d'installation automatique.".into());
    }
    let setup = s.update.setup.clone().filter(|_| s.update.status == "available").ok_or("Aucune mise à jour à installer.")?;
    (s.update.status, s.update.progress, s.update.error) = ("downloading", 0, None);
    let hub = hub.clone();
    thread::spawn(move || {
        if let Err(e) = fetch_and_run(&hub, &setup) {
            crate::warn!("mise a jour : {e}");
            let u = &mut hub.lock().update;
            (u.status, u.error) = ("error", Some(e));
        }
    });
    Ok(s.update.clone())
}

fn fetch_and_run(hub: &Hub, setup: &Setup) -> Result<(), String> {
    let file = std::env::temp_dir().join(&setup.name);
    let io = |e: std::io::Error| e.to_string();
    let mut out = fs::File::create(&file).map_err(io)?;
    let (mut hash, mut done) = (Sha256::new(), 0u64);
    download(&setup.url, |b, total| {
        out.write_all(b).map_err(io)?;
        hash.update(b);
        done += b.len() as u64;
        if let Some(percent) = (done * 100).checked_div(total) {
            hub.lock().update.progress = percent as u32;
        }
        Ok(())
    })?;
    drop(out);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != setup.sha256 {
        let _ = fs::remove_file(&file);
        return Err("Le fichier téléchargé est abîmé (empreinte différente). Réessaie.".into());
    }
    {
        let u = &mut hub.lock().update;
        (u.status, u.progress) = ("installing", 100);
    }
    crate::info!("installation de {}", setup.name);
    system::spawn(&file, &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE"]).map_err(io)?;
    thread::sleep(Duration::from_secs(1));
    hub.quit(); // l'installateur relance Lueur a la fin
    Ok(())
}

/// Verifie 30 s apres le lancement, puis toutes les 6 heures.
pub fn watch(hub: &Hub) {
    let mut next = hub.now() + 30.0;
    while hub.running() {
        thread::sleep(Duration::from_secs(5));
        if hub.now() >= next {
            next = hub.now() + 6.0 * 3600.0;
            if hub.lock().cfg.updates.auto_check {
                check(hub);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compare_les_versions() {
        assert!(version("v2.0.0") > version("1.10.3") && version("2.0.10") > version("2.0.9") && version("2.0.0") == version("v2.0.0"));
        assert!(is_setup("Lueur-Setup-2.0.0.exe") && !is_setup("Lueur-Setup-2.0.exe") && !is_setup("Autre-2.0.0.exe"));
    }

    #[test]
    fn trouve_l_installateur() {
        let r = json!({"assets": [{"name": "SHA256SUMS.txt"}, {"name": "Lueur-Setup-2.0.1.exe", "digest": "sha256:AB", "browser_download_url": "https://x/y"}]});
        let s = setup(&r).unwrap();
        assert_eq!((s.sha256.as_str(), s.url.as_str()), ("ab", "https://x/y"));
        assert!(setup(&json!({"assets": []})).is_none());
    }
}
