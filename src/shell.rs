// SPDX-License-Identifier: GPL-3.0-or-later
//! Icone pres de l'horloge et messages de Windows (arret, veille, ecrans), dans une fenetre jamais affichee.
use crate::{
    engine::{Command, Hub},
    paths, system,
};
use std::{cell::RefCell, sync::Arc, time::Duration};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::SetProcessShutdownParameters,
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

const TRAY: u32 = WM_APP + 1;
const VIDEO_TIMER: usize = 1;

const OPEN: usize = 1;
const QUIT: usize = 2;
const MODES: [(usize, &str, PCWSTR); 3] =
    [(10, "ambilight", w!("Suivre l'écran")), (11, "static", w!("Couleur fixe")), (12, "off", w!("Éteindre"))];
const PROFILES: [(usize, &str, PCWSTR); 3] = [(20, "leger", w!("Léger")), (21, "equilibre", w!("Équilibré")), (22, "cine", w!("Ciné"))];

struct Shell {
    hub: Arc<Hub>,
    icon: NOTIFYICONDATAW,
    /// Windows annonce que l'explorateur a redemarre : il faut reposer l'icone.
    taskbar_created: u32,
    woke: f64,
    ticks: u32,
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

/// Pose l'icone et traite les messages jusqu'a la fin de Lueur.
pub fn run(hub: Arc<Hub>) {
    unsafe {
        // Lueur est prevenu de l'arret avant les autres programmes, dont OpenRGB qui doit encore tourner
        let _ = SetProcessShutdownParameters(0x3FF, 0);
        let module = GetModuleHandleW(None).expect("module");
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: w!("LueurMoteur"), ..Default::default() };
        RegisterClassW(&class);
        // fenetre normale jamais affichee : une fenetre « message seulement » ne recoit pas l'arret ni la veille
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), class.lpszClassName, w!("Lueur moteur"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(module.into()), None,
        )
        .expect("fenetre");
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(Some(module.into()), crate::window::ICON).unwrap_or_default(),
            ..Default::default()
        };
        for (d, c) in icon.szTip.iter_mut().zip("Lueur".encode_utf16()) {
            *d = c;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &icon);
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        SHELL.set(Some(Shell { hub: hub.clone(), icon, taskbar_created, woke: 0.0, ticks: 0 }));
        SetTimer(Some(hwnd), VIDEO_TIMER, 1500, None);

        // le moteur peut s'arreter de lui-meme (mise a jour, --quit) : on ferme la boucle de messages
        let target = hwnd.0 as isize;
        std::thread::spawn(move || {
            while hub.running() {
                std::thread::sleep(Duration::from_millis(200));
            }
            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = Shell_NotifyIconW(NIM_DELETE, &icon);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Windows peut rappeler cette fonction pendant l'affichage du menu : le premier appel garde alors la main
    let handled = SHELL.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().and_then(|s| s.message(msg, wp, lp))));
    match (handled, msg) {
        (Some(r), _) => LRESULT(r),
        (None, TRAY) if matches!(lp.0 as u32, WM_RBUTTONUP | WM_CONTEXTMENU) => {
            menu(hwnd);
            LRESULT(0)
        }
        (None, WM_CLOSE) => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl Shell {
    fn message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
        match msg {
            TRAY if lp.0 as u32 == WM_LBUTTONUP => open_window(""),
            WM_TIMER => self.look_for_video(),
            WM_DISPLAYCHANGE => self.hub.screens_changed(),
            WM_QUERYENDSESSION => {
                self.sleep("arret du PC");
                return Some(1);
            }
            WM_ENDSESSION if wp.0 == 0 => self.wake("arret annule"),
            WM_POWERBROADCAST => {
                match wp.0 as u32 {
                    PBT_APMSUSPEND => self.sleep("mise en veille"),
                    PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => self.wake("sortie de veille"),
                    _ => {}
                }
                return Some(1);
            }
            m if m == self.taskbar_created => {
                let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &self.icon) };
            }
            _ => return None,
        }
        Some(0)
    }

    fn sleep(&self, why: &str) {
        if self.hub.lock().cfg.power_off {
            crate::info!("{why} : extinction des LED");
            self.hub.lights_out(false);
        }
    }

    fn wake(&mut self, why: &str) {
        let now = self.hub.now();
        // Windows annonce souvent la sortie de veille deux fois
        if self.woke == 0.0 || now - self.woke > 5.0 {
            self.woke = now;
            crate::info!("{why} : on rallume");
            self.hub.command(Command::Wake);
        }
    }

    /// Une video est-elle en plein ecran sur un ecran que lisent les LED ?
    fn look_for_video(&mut self) {
        self.ticks += 1;
        if self.ticks.is_multiple_of(10) {
            self.hub.screens_changed(); // un ecran branche pendant la veille n'est pas toujours annonce
        }
        let mut s = self.hub.lock();
        let watch = s.cfg.auto_cine && s.cfg.mode == "ambilight";
        let app = if watch { system::fullscreen_app() } else { None };
        let video = app.filter(|(exe, screen)| s.cfg.video_apps.iter().any(|a| a.eq_ignore_ascii_case(exe)) && s.is_read(screen)).map(|a| a.0);
        if s.video != video {
            crate::info!("video plein ecran : {}", video.as_deref().unwrap_or("non"));
            s.video = video;
            self.hub.changed(&mut s);
        }
    }
}

pub fn open_window(tab: &str) {
    if let Err(e) = system::spawn(&paths::exe(), &["--window", tab]) {
        crate::warn!("fenetre : {e}");
    }
}

unsafe fn menu(hwnd: HWND) {
    let Some(hub) = SHELL.with(|s| s.borrow().as_ref().map(|s| s.hub.clone())) else { return };
    let Ok(m) = CreatePopupMenu() else { return };
    let (mode, profile) = { let s = hub.lock(); (s.cfg.mode.clone(), s.cfg.profile.clone()) };
    let line = || { let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null()); };
    let _ = AppendMenuW(m, MF_STRING, OPEN, w!("Ouvrir Lueur"));
    let _ = SetMenuDefaultItem(m, OPEN as u32, 0);
    line();
    for (id, name, label) in MODES {
        let _ = AppendMenuW(m, MF_STRING, id, label);
        if name == mode {
            let _ = CheckMenuRadioItem(m, id as u32, id as u32, id as u32, MF_BYCOMMAND.0);
        }
    }
    line();
    for (id, name, label) in PROFILES {
        let _ = AppendMenuW(m, MF_STRING, id, label);
        if name == profile && mode == "ambilight" {
            let _ = CheckMenuRadioItem(m, id as u32, id as u32, id as u32, MF_BYCOMMAND.0);
        }
    }
    line();
    let _ = AppendMenuW(m, MF_STRING, QUIT, w!("Quitter Lueur"));
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let _ = SetForegroundWindow(hwnd); // sinon le menu reste ouvert quand on clique ailleurs
    let choice = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, hwnd, None).0 as usize;
    let _ = DestroyMenu(m);
    match choice {
        0 => {}
        OPEN => open_window(""),
        QUIT => {
            hub.lights_out(true);
            hub.quit();
        }
        id => {
            let mut s = hub.lock();
            if let Some(p) = PROFILES.iter().find(|p| p.0 == id) {
                s.cfg.profile = p.1.into();
                s.cfg.set_mode("ambilight");
            } else if let Some(m) = MODES.iter().find(|m| m.0 == id) {
                s.cfg.set_mode(m.1);
            }
            s.cfg.save();
            hub.changed(&mut s);
        }
    }
}
