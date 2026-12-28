// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows : demarrage automatique, theme, processus, composants du PC (droits administrateur).
use crate::{config::OPENRGB_PORT, devices::openrgb, paths};
use serde_json::Value;
use std::{
    fs, mem, os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, RECT, WPARAM, LPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow},
        System::{
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
            Registry::*,
            SystemInformation::GetLocalTime,
            Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
                TerminateProcess,
            },
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
    core::{BOOL, HSTRING, PCWSTR, PWSTR, w},
};

pub const NO_WINDOW: u32 = 0x0800_0000;
const DETACHED: u32 = 0x0000_0008 | 0x0000_0200;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const THEME: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

/// Lance un programme sans fenetre et attend la fin. Vrai s'il a reussi.
pub fn run_hidden(exe: &str, args: &[&str]) -> bool {
    Command::new(exe).args(args).creation_flags(NO_WINDOW)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().is_ok_and(|s| s.success())
}

/// Lance un programme qui vit sa vie.
pub fn spawn(exe: &Path, args: &[&str]) -> std::io::Result<()> {
    Command::new(exe).args(args).creation_flags(DETACHED)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map(|_| ())
}

/// Ouvre un dossier ou une adresse avec le programme choisi dans Windows.
pub fn open(target: &str) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL) };
}

// ---------- registre ----------

fn read_string(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    Some(crate::screens::wide(&buf))
}

fn read_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut v = 0u32;
    let mut size = 4;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut size)) }.ok().ok()?;
    Some(v)
}

fn run_command() -> String {
    format!("\"{}\" --background", paths::exe().display())
}

/// Lancement de Lueur avec Windows. La version de developpement ne prend jamais la place de la version installee.
pub fn set_autostart(on: bool) {
    if !paths::installed() {
        return;
    }
    unsafe {
        if on {
            let cmd = run_command();
            if read_string(RUN, w!("Lueur")).as_deref() == Some(&cmd) {
                return;
            }
            let v: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Lueur"), REG_SZ.0, Some(v.as_ptr().cast()), (v.len() * 2) as u32);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Lueur"));
        }
    }
}

// ---------- theme ----------

fn windows_light(name: PCWSTR) -> bool {
    read_dword(THEME, name) != Some(0)
}

/// Mode clair d'AyBar, d'apres ses reglages. None s'il n'est pas installe.
fn aybar_light() -> Option<bool> {
    let file = PathBuf::from(std::env::var_os("APPDATA")?).join(r"AyBar\config.json");
    let c: Value = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    Some(match c["mode"].as_str().unwrap_or("auto") {
        "light" => true,
        "dark" => false,
        // « Soleil » : on prend ses heures de jour et de nuit
        "hours" | "sun" => {
            let at = |k: &str, d| c[k].as_str().and_then(minutes).unwrap_or(d);
            within(now_minutes(), at("dayStart", 420), at("nightStart", 1200))
        }
        _ => windows_light(w!("SystemUsesLightTheme")),
    })
}

/// « light » ou « dark » pour l'interface.
pub fn color_scheme(choice: &str) -> &'static str {
    let light = match choice {
        "light" => true,
        "dark" => false,
        "aybar" => aybar_light().unwrap_or_else(|| windows_light(w!("AppsUseLightTheme"))),
        _ => windows_light(w!("AppsUseLightTheme")),
    };
    if light { "light" } else { "dark" }
}

// ---------- heures ----------

/// « 20:30 » en minutes depuis minuit.
pub fn minutes(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let ok = h.len() == 2 && m.len() == 2;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (ok && h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn now_minutes() -> u32 {
    let t = unsafe { GetLocalTime() };
    t.wHour as u32 * 60 + t.wMinute as u32
}

/// Heure comprise entre deux autres, meme si la plage passe minuit.
pub fn within(now: u32, from: u32, to: u32) -> bool {
    if from <= to { (from..to).contains(&now) } else { now >= from || now < to }
}

// ---------- processus ----------

fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut e);
        while more.is_ok() {
            out.push((e.th32ProcessID, crate::screens::wide(&e.szExeFile)));
            more = Process32NextW(snap, &mut e);
        }
        let _ = CloseHandle(snap);
    }
    out
}

fn process_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])))
    }
}

pub fn kill(exe: &Path) {
    let name = exe.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    for (pid, _) in processes().into_iter().filter(|p| p.1.to_lowercase() == name) {
        if process_path(pid).is_some_and(|p| p == exe) {
            unsafe {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                    let _ = TerminateProcess(h, 0);
                    let _ = CloseHandle(h);
                }
            }
        }
    }
}

/// Logiciels qui pilotent les memes LED : ils se battent avec Lueur (scintillement, LED qui ne suivent pas).
const RIVALS: [(&str, &str); 15] = [
    ("icue.exe", "iCUE"), ("razer synapse 3.exe", "Razer Synapse"), ("razer synapse service.exe", "Razer Synapse"),
    ("armourycrate.exe", "Armoury Crate"), ("lightingservice.exe", "Armoury Crate (Aura)"), ("mysticlight.exe", "Mystic Light"),
    ("signalrgb.exe", "SignalRGB"), ("govee desktop.exe", "Govee Desktop"), ("lghub.exe", "G HUB"), ("nzxt cam.exe", "NZXT CAM"),
    ("rgbfusion.exe", "RGB Fusion"), ("polychrome rgb.exe", "Polychrome RGB"), ("steelseriesgg.exe", "SteelSeries GG"),
    ("dsx.exe", "DSX"), ("ds4windows.exe", "DS4Windows"),
];

pub fn rivals() -> Vec<&'static str> {
    let running: Vec<String> = processes().into_iter().map(|p| p.1.to_lowercase()).collect();
    let mut out: Vec<_> = RIVALS.iter().filter(|(exe, _)| running.iter().any(|r| r == exe)).map(|r| r.1).collect();
    out.dedup();
    out
}

/// Programme au premier plan s'il occupe tout un ecran : (nom de l'exe en minuscules, nom de l'ecran).
pub fn fullscreen_app() -> Option<(String, String)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(mon, (&raw mut mi).cast::<MONITORINFO>()).as_bool() || r != mi.monitorInfo.rcMonitor {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let exe = process_path(pid)?.file_name()?.to_string_lossy().to_lowercase();
        Some((exe, crate::screens::wide(&mi.szDevice)))
    }
}

/// Fenetre de ce programme portant ce nom de classe.
pub fn find_window(class: &str) -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        let (class, found) = &mut *(data.0 as *mut (&str, Option<HWND>));
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf) as usize;
        if String::from_utf16_lossy(&buf[..n]) == *class {
            *found = Some(hwnd);
        }
        found.is_none().into()
    }
    let mut data = (class, None);
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut data as isize));
    }
    data.1
}

/// Demande a une fenetre de se fermer.
pub fn close_window(hwnd: HWND) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Duree de processeur utilisee par Lueur, en secondes.
pub fn cpu_time() -> f64 {
    use windows::Win32::{Foundation::FILETIME, System::Threading::{GetCurrentProcess, GetProcessTimes}};
    let mut t: [FILETIME; 4] = unsafe { mem::zeroed() };
    let [a, b, k, u] = &mut t;
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) };
    [t[2], t[3]].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7).sum()
}

// ---------- composants du PC ----------

/// Active la carte mere, la RAM et la carte graphique : pilote PawnIO, puis OpenRGB en administrateur par une tache
/// planifiee (une fenetre Windows demande l'accord). Vrai si l'utilisateur a accepte.
pub fn enable_pc_components() -> Result<bool, String> {
    let exe = openrgb::find_exe().ok_or("OpenRGB introuvable")?;
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let quote = |s: String| s.replace('\'', "''");
    let script = include_str!("composants-pc.ps1")
        .replace("@LOG@", &quote(paths::data().join("pc-components.log").display().to_string()))
        .replace("@EXE@", &quote(exe.display().to_string()))
        .replace("@USER@", &quote(format!(r"{}\{}", env("USERDOMAIN"), env("USERNAME"))))
        .replace("@PORT@", &OPENRGB_PORT.to_string())
        .replace("@TASK@", openrgb::TASK);
    let file = std::env::temp_dir().join("lueur_pc.ps1");
    fs::write(&file, format!("\u{feff}{script}")).map_err(|e| e.to_string())?;
    let args = HSTRING::from(format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", file.display()));
    let r = unsafe { ShellExecuteW(None, w!("runas"), w!("powershell.exe"), &args, None, SW_HIDE) };
    Ok(r.0 as usize > 32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heures() {
        assert_eq!((minutes("07:05"), minutes("24:00"), minutes("7:00"), minutes("ab:cd")), (Some(425), None, None, None));
        assert!(within(1300, 1200, 420) && within(10, 1200, 420) && !within(600, 1200, 420));
        assert!(within(600, 420, 1200) && !within(1200, 420, 1200));
    }
}
