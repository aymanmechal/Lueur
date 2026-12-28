// SPDX-License-Identifier: GPL-3.0-or-later
//! Dossiers et fichiers livres dans l'exe (interface, effets, guide).
use std::{env, fs, path::PathBuf, sync::OnceLock};

/// Donnees de l'utilisateur : %APPDATA%\Lueur. LUEUR_DATA le remplace pendant les essais.
pub fn data() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| match env::var_os("LUEUR_DATA") {
        Some(d) => d.into(),
        None => PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Lueur"),
    })
}

pub fn effects() -> PathBuf {
    data().join("effets")
}

pub fn exe() -> PathBuf {
    env::current_exe().unwrap_or_default()
}

pub fn app_dir() -> PathBuf {
    exe().parent().map(PathBuf::from).unwrap_or_default()
}

/// Version installee (dossier Programs) ou version de developpement (dossier target de cargo).
pub fn installed() -> bool {
    app_dir().join("unins000.exe").exists()
}

macro_rules! embed {
    ($($name:literal => $file:literal, $mime:literal;)*) => {
        &[$(($name, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $file)) as &[u8], $mime)),*]
    };
}

type Asset = (&'static str, &'static [u8], &'static str);

const ASSETS: &[Asset] = embed! {
    "/" => "ui/index.html", "text/html; charset=utf-8";
    "/index.html" => "ui/index.html", "text/html; charset=utf-8";
    "/app.css" => "ui/app.css", "text/css; charset=utf-8";
    "/js/base.js" => "ui/js/base.js", "text/javascript; charset=utf-8";
    "/js/ambiance.js" => "ui/js/ambiance.js", "text/javascript; charset=utf-8";
    "/js/appareils.js" => "ui/js/appareils.js", "text/javascript; charset=utf-8";
    "/js/effets.js" => "ui/js/effets.js", "text/javascript; charset=utf-8";
    "/js/notifications.js" => "ui/js/notifications.js", "text/javascript; charset=utf-8";
    "/js/reglages.js" => "ui/js/reglages.js", "text/javascript; charset=utf-8";
    "/js/main.js" => "ui/js/main.js", "text/javascript; charset=utf-8";
    "/icons.json" => "ui/icons.json", "application/json; charset=utf-8";
    "/logo.svg" => "ui/logo.svg", "image/svg+xml";
    "/lueur.png" => "ui/lueur.png", "image/png";
    "/fonts/BricolageGrotesque-latin.woff2" => "ui/fonts/BricolageGrotesque-latin.woff2", "font/woff2";
    "/fonts/BricolageGrotesque-latin-ext.woff2" => "ui/fonts/BricolageGrotesque-latin-ext.woff2", "font/woff2";
    "/fonts/InstrumentSans-latin.woff2" => "ui/fonts/InstrumentSans-latin.woff2", "font/woff2";
    "/fonts/InstrumentSans-latin-ext.woff2" => "ui/fonts/InstrumentSans-latin-ext.woff2", "font/woff2";
    "/doc" => "docs/API-LEDS.md", "text/markdown; charset=utf-8";
};

pub fn asset(path: &str) -> Option<&'static Asset> {
    ASSETS.iter().find(|a| a.0 == path)
}

const EFFECTS: &[Asset] = embed! {
    "alerte.json" => "effets/alerte.json", "";
    "arc-en-ciel.json" => "effets/arc-en-ciel.json", "";
    "charge-et-explosion.json" => "effets/charge-et-explosion.json", "";
    "etincelles.json" => "effets/etincelles.json", "";
    "feu.json" => "effets/feu.json", "";
    "remplissage.json" => "effets/remplissage.json", "";
    "respiration.json" => "effets/respiration.json", "";
    "vague.json" => "effets/vague.json", "";
};

/// Cree le dossier de donnees et y copie les effets livres. Chacun n'est copie qu'une fois : supprime, il ne revient pas.
pub fn prepare() -> std::io::Result<()> {
    fs::create_dir_all(effects())?;
    let marker = data().join(".effets-installes");
    let before = fs::read_to_string(&marker).unwrap_or_default();
    let mut done: Vec<&str> = before.split_whitespace().collect();
    for (name, bytes, _) in EFFECTS.iter().copied() {
        if !done.contains(&name) {
            let file = effects().join(name);
            if !file.exists() {
                fs::write(file, bytes)?;
            }
            done.push(name);
        }
    }
    done.sort_unstable();
    fs::write(marker, done.join("\n"))
}
