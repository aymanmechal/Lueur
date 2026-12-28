// SPDX-License-Identifier: GPL-3.0-or-later
//! Journal %APPDATA%\Lueur\lueur.log : 512 Ko, puis lueur.log.1.
use crate::paths;
use std::{fs, io::Write, sync::Mutex};
use windows::Win32::System::SystemInformation::GetLocalTime;

const MAX: u64 = 512_000;
static LOCK: Mutex<()> = Mutex::new(());

pub fn write(level: &str, module: &str, msg: &str) {
    let _guard = LOCK.lock();
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02},{:03} {level} [{module}] {msg}\n",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    let file = paths::data().join("lueur.log");
    if fs::metadata(&file).is_ok_and(|m| m.len() > MAX) {
        let _ = fs::rename(&file, paths::data().join("lueur.log.1"));
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = f.write_all(line.as_bytes());
    }
}

#[macro_export]
macro_rules! info {
    ($($a:tt)*) => { $crate::log::write("INFO", module_path!().trim_start_matches("Lueur::"), &format!($($a)*)) };
}

#[macro_export]
macro_rules! warn {
    ($($a:tt)*) => { $crate::log::write("WARNING", module_path!().trim_start_matches("Lueur::"), &format!($($a)*)) };
}
