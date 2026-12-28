// SPDX-License-Identifier: GPL-3.0-or-later
//! Lueur : tes LED suivent ton ecran.
//!
//!   Lueur.exe                   ouvre la fenetre (et lance le moteur s'il ne tourne pas)
//!   Lueur.exe --window effets   ouvre la fenetre sur un onglet
//!   Lueur.exe --background      moteur seul, avec l'icone pres de l'horloge (demarrage de Windows)
//!   Lueur.exe --quit            arrete le moteur
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod ambilight;
mod api;
mod capture;
mod color;
mod config;
mod devices;
mod effects;
mod engine;
mod layout;
mod log;
mod notifications;
mod paths;
mod screens;
mod shell;
mod system;
mod updater;
mod window;

use config::{API_PORT, Config};
use std::{
    io::{Read, Write},
    net::TcpStream,
    thread,
    time::Duration,
};

/// Petite requete au moteur deja lance. Renvoie le corps de la reponse.
fn call(method: &str, path: &str) -> Option<String> {
    let addr = ([127, 0, 0, 1], API_PORT).into();
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok()?;
    let mut text = String::new();
    s.read_to_string(&mut text).ok()?;
    text.split_once("\r\n\r\n").map(|(_, body)| body.to_string())
}

fn run_engine() {
    if let Err(e) = paths::prepare() {
        warn!("dossier de donnees : {e}");
    }
    std::panic::set_hook(Box::new(|p| warn!("arret inattendu : {p}")));
    let hub = engine::Hub::new(Config::load());
    let Some(server) = api::listen(&hub) else { return }; // deja lance
    info!("Lueur {} demarre", updater::VERSION);
    if hub.lock().cfg.autostart {
        system::set_autostart(true);
    }
    api::serve(server, &hub);
    let h = hub.clone();
    thread::spawn(move || notifications::watch(&h));
    let h = hub.clone();
    thread::spawn(move || updater::watch(&h));
    let h = hub.clone();
    let engine = thread::spawn(move || {
        // une erreur imprevue ne doit pas laisser les LED figees : le moteur repart
        while h.running() {
            let h2 = h.clone();
            if thread::spawn(move || engine::run(h2)).join().is_err() {
                thread::sleep(Duration::from_secs(1));
            }
        }
    });
    shell::run(hub.clone());
    hub.quit();
    let _ = engine.join();
    info!("Lueur arrete");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    if has("--background") {
        run_engine();
    } else if has("--quit") {
        if let Some(w) = system::find_window(window::CLASS) {
            system::close_window(w);
        }
        call("POST", "/quit");
    } else {
        let tab = args.iter().position(|a| a == "--window").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default();
        window::run(&tab);
    }
}
