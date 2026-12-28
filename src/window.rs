// SPDX-License-Identifier: GPL-3.0-or-later
//! Fenetre de Lueur : une WebView2 qui affiche l'interface servie par le moteur. Fermee, elle ne coute rien.
use crate::{call, config::API_PORT, paths, system};
use std::{cell::RefCell, sync::mpsc, thread, time::Duration};
use webview2_com::{
    CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler, NewWindowRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::CreateSolidBrush,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW},
            Threading::CreateMutexW,
        },
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow},
            Shell::SetCurrentProcessExplicitAppUserModelID,
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HRESULT, HSTRING, Interface, PCWSTR, Result, s, w},
};

pub const CLASS: &str = "LueurFenetre";
const TABS: [&str; 5] = ["ambiance", "appareils", "effets", "notifications", "reglages"];
const GO: u32 = WM_APP + 1;
/// Icone de Lueur dans l'exe (ressource numero 1).
pub const ICON: PCWSTR = PCWSTR(std::ptr::without_provenance(1));

struct View {
    controller: ICoreWebView2Controller,
    page: ICoreWebView2,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

pub fn run(tab: &str) {
    unsafe {
        // plusieurs clics rapides lancent plusieurs Lueur : un verrou nomme n'en laisse ouvrir qu'un
        let _lock = CreateMutexW(None, false, w!("Local\\LueurFenetre"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            for _ in 0..50 {
                if let Some(hwnd) = system::find_window(CLASS) {
                    let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
                    let _ = SetForegroundWindow(hwnd);
                    if let Some(i) = TABS.iter().position(|t| *t == tab) {
                        let _ = PostMessageW(Some(hwnd), GO, WPARAM(i), LPARAM(0));
                    }
                    return;
                }
                thread::sleep(Duration::from_millis(200));
            }
            return;
        }
        if call("GET", "/status").is_none() {
            let _ = system::spawn(&paths::exe(), &["--background"]);
            for _ in 0..60 {
                thread::sleep(Duration::from_millis(100));
                if call("GET", "/status").is_some() {
                    break;
                }
            }
        }
        if let Err(e) = open(tab) {
            crate::warn!("fenetre : {e}");
            let text = "Lueur n'a pas pu ouvrir sa fenêtre. Il a besoin de Microsoft Edge WebView2, normalement déjà présent dans Windows.\n\n\
                Veux-tu ouvrir la page de téléchargement ?";
            if MessageBoxW(None, &HSTRING::from(text), w!("Lueur"), MB_YESNO | MB_ICONWARNING) == IDYES {
                system::open("https://go.microsoft.com/fwlink/p/?LinkId=2124703");
            }
        }
    }
}

unsafe fn open(tab: &str) -> Result<()> {
    let _ = SetCurrentProcessExplicitAppUserModelID(w!("Ayman.Lueur"));
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let status: serde_json::Value = call("GET", "/status").and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let dark = status["scheme"].as_str().map_or_else(|| system::color_scheme("auto"), |s| if s == "dark" { "dark" } else { "light" }) == "dark";
    let (r, g, b): (u8, u8, u8) = if dark { (0x1C, 0x15, 0x12) } else { (0xFB, 0xE2, 0xD3) };
    let color = windows::Win32::Foundation::COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16);

    let module = GetModuleHandleW(None)?;
    let class_name = HSTRING::from(CLASS);
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: PCWSTR(class_name.as_ptr()),
        hIcon: LoadIconW(Some(module.into()), ICON).unwrap_or_default(), hCursor: LoadCursorW(None, IDC_ARROW)?,
        hbrBackground: CreateSolidBrush(color), ..Default::default()
    };
    RegisterClassW(&class);
    let px = |v: i32| v * GetDpiForSystem() as i32 / 96;
    let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
    let (w, h) = (px(1216).min(sw), px(900).min(sh - px(60)));
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0), &class_name, w!("Lueur"), WS_OVERLAPPEDWINDOW, (sw - w) / 2, (sh - px(48) - h).max(0) / 2, w, h,
        None, None, Some(module.into()), None,
    )?;
    frame_color(hwnd, dark, color);

    let env = environment()?;
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| env.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError)),
        Box::new(move |code, controller| { code?; let _ = tx.send(controller); Ok(()) }),
    ).map_err(|_| Error::from_thread())?;
    let controller = rx.recv().ok().flatten().ok_or_else(Error::from_thread)?;
    controller.cast::<ICoreWebView2Controller2>()?.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: r, G: g, B: b })?;
    let page = controller.CoreWebView2()?;
    let settings = page.Settings()?;
    settings.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
    settings.SetIsStatusBarEnabled(false)?;
    settings.SetIsZoomControlEnabled(false)?;
    settings.SetAreDefaultContextMenusEnabled(false)?;

    let mut token = 0;
    // les liens s'ouvrent dans le navigateur
    page.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, args| {
        if let Some(args) = args {
            args.SetHandled(true)?;
            let mut uri = windows::core::PWSTR::null();
            args.Uri(&mut uri)?;
            let uri = CoTaskMemPWSTR::from(uri).to_string();
            if uri.starts_with("https://") {
                system::open(&uri);
            }
        }
        Ok(())
    })), &mut token)?;
    // la fenetre n'apparait qu'une fois la page dessinee : pas d'eclair blanc
    page.add_NavigationCompleted(&NavigationCompletedEventHandler::create(Box::new(move |_, _| {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(())
    })), &mut token)?;
    VIEW.set(Some(View { controller, page: page.clone() }));
    fit(hwnd);
    let tab = if TABS.contains(&tab) { format!("#{tab}") } else { String::new() };
    page.Navigate(&HSTRING::from(format!("http://127.0.0.1:{API_PORT}/{tab}")))?;

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    VIEW.set(None);
    Ok(())
}

/// Charge WebView2Loader.dll a la demande : le moteur n'en a jamais besoin.
unsafe fn environment() -> Result<ICoreWebView2Environment> {
    type Create = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut std::ffi::c_void, *mut std::ffi::c_void) -> HRESULT;
    let dll = LoadLibraryW(&HSTRING::from(paths::app_dir().join("WebView2Loader.dll").as_path()))?;
    let create: Create = std::mem::transmute(GetProcAddress(dll, s!("CreateCoreWebView2EnvironmentWithOptions")).ok_or_else(Error::from_thread)?);
    let data = HSTRING::from(paths::data().join("webview").as_path());
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            create(PCWSTR::null(), PCWSTR(data.as_ptr()), std::ptr::null_mut(), handler.as_raw()).ok().map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |code, env| { code?; let _ = tx.send(env); Ok(()) }),
    ).map_err(|_| Error::from_thread())?;
    rx.recv().ok().flatten().ok_or_else(Error::from_thread)
}

unsafe fn frame_color(hwnd: HWND, dark: bool, color: windows::Win32::Foundation::COLORREF) {
    let dark = windows::core::BOOL::from(dark);
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, (&raw const color).cast(), 4);
}

fn with_view(f: impl FnOnce(&View)) {
    VIEW.with(|v| if let Ok(v) = v.try_borrow() && let Some(v) = v.as_ref() { f(v) });
}

unsafe fn fit(hwnd: HWND) {
    let mut r = RECT::default();
    let _ = GetClientRect(hwnd, &mut r);
    with_view(|v| { let _ = v.controller.SetBounds(r); });
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            // reduite, la page s'arrete : plus d'apercu, plus de requetes
            let hidden = wp.0 as u32 == SIZE_MINIMIZED;
            with_view(|v| { let _ = v.controller.SetIsVisible(!hidden); });
            if !hidden {
                fit(hwnd);
            }
        }
        WM_MOVE => with_view(|v| { let _ = v.controller.NotifyParentWindowPositionChanged(); }),
        WM_SETFOCUS => with_view(|v| { let _ = v.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC); }),
        WM_GETMINMAXINFO => {
            let info = &mut *(lp.0 as *mut MINMAXINFO);
            let k = GetDpiForWindow(hwnd).max(96) as i32;
            (info.ptMinTrackSize.x, info.ptMinTrackSize.y) = (420 * k / 96, 520 * k / 96);
        }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        GO => {
            if let Some(tab) = TABS.get(wp.0) {
                with_view(|v| { let _ = v.page.ExecuteScript(&HSTRING::from(format!("location.hash = '{tab}'")), None); });
            }
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}
