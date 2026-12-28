// SPDX-License-Identifier: GPL-3.0-or-later
//! Ecrans branches : position sur le bureau, identifiant stable et nom du moniteur.
use serde::Serialize;
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, DISPLAYCONFIG_MODE_INFO,
            DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
            DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
        },
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
        },
    },
    core::{BOOL, HSTRING},
};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Screen {
    /// Nom Windows (\\.\DISPLAY1). Il peut changer quand un ecran se rallume.
    pub name: String,
    pub label: String,
    /// Nom du moniteur (« HKC 24E4 »), vide si Windows ne le connait pas.
    pub model: String,
    /// Identifiant du moniteur : ne change pas.
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub primary: bool,
}

pub fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

fn monitor_id(name: &str) -> String {
    let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    // 1 : EDD_GET_DEVICE_INTERFACE_NAME
    if unsafe { EnumDisplayDevicesW(&HSTRING::from(name), 0, &mut d, 1) }.as_bool() { wide(&d.DeviceID) } else { String::new() }
}

/// (nom Windows, nom du moniteur) de chaque ecran allume.
fn models() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm).is_err() {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None).is_err() {
            return out;
        }
        for p in &paths[..np as usize] {
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = size_of_val(&src) as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            let mut dst = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            dst.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            dst.header.size = size_of_val(&dst) as u32;
            dst.header.adapterId = p.targetInfo.adapterId;
            dst.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) == 0 && DisplayConfigGetDeviceInfo(&mut dst.header) == 0 {
                out.push((wide(&src.viewGdiDeviceName), wide(&dst.monitorFriendlyDeviceName)));
            }
        }
    }
    out
}

unsafe extern "system" fn collect(mon: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
    let out = &mut *(out.0 as *mut Vec<Screen>);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(mon, &mut mi as *mut _ as *mut MONITORINFO).as_bool() {
        let r = mi.monitorInfo.rcMonitor;
        let name = wide(&mi.szDevice);
        out.push(Screen {
            label: name.trim_start_matches(r"\\.\").replace("DISPLAY", "Écran "),
            id: monitor_id(&name),
            name,
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
            primary: mi.monitorInfo.dwFlags & 1 != 0,
            ..Default::default()
        });
    }
    true.into()
}

/// Ecrans allumes, le principal en premier.
pub fn list() -> Vec<Screen> {
    let mut out: Vec<Screen> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut out as *mut _ as isize));
    }
    let models = models();
    for s in &mut out {
        if let Some((_, m)) = models.iter().find(|(n, _)| *n == s.name) {
            s.model = m.trim().into();
        }
    }
    out.sort_by_key(|s| (!s.primary, s.x, s.y));
    out
}
