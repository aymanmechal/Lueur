# SPDX-License-Identifier: GPL-3.0-or-later
"""Arret et veille du PC : une fenetre invisible recoit les messages de Windows et eteint les LED a temps."""
import ctypes, logging
from ctypes import wintypes

log = logging.getLogger('power')
WM_QUERYENDSESSION, WM_ENDSESSION, WM_POWERBROADCAST = 0x11, 0x16, 0x218
PBT_APMSUSPEND, PBT_APMRESUMESUSPEND, PBT_APMRESUMEAUTOMATIC = 0x4, 0x7, 0x12
LRESULT = ctypes.c_ssize_t
WNDPROC = ctypes.WINFUNCTYPE(LRESULT, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)


class WNDCLASSW(ctypes.Structure):
    _fields_ = [('style', wintypes.UINT), ('lpfnWndProc', WNDPROC), ('cbClsExtra', ctypes.c_int), ('cbWndExtra', ctypes.c_int),
                ('hInstance', wintypes.HINSTANCE), ('hIcon', wintypes.HICON), ('hCursor', wintypes.HANDLE),
                ('hbrBackground', wintypes.HBRUSH), ('lpszMenuName', wintypes.LPCWSTR), ('lpszClassName', wintypes.LPCWSTR)]


def watch_power(H):
    """Boucle de messages (dans son propre fil). Windows previent toutes les fenetres avant l'arret
    (WM_QUERYENDSESSION) et avant la veille (PBT_APMSUSPEND) : on eteint les LED a ce moment-la."""
    u = ctypes.windll.user32; k = ctypes.windll.kernel32
    u.DefWindowProcW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
    u.DefWindowProcW.restype = LRESULT
    u.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD, ctypes.c_int, ctypes.c_int,
                                  ctypes.c_int, ctypes.c_int, wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, wintypes.LPVOID]
    u.CreateWindowExW.restype = wintypes.HWND
    k.GetModuleHandleW.restype = wintypes.HMODULE
    # Lueur est prevenu de l'arret avant les autres programmes (dont OpenRGB, qui doit encore tourner)
    k.SetProcessShutdownParameters(0x3FF, 0)

    def proc(hwnd, msg, wp, lp):
        try:
            if msg == WM_QUERYENDSESSION:
                H.power_down('arret du PC'); return 1
            if msg == WM_ENDSESSION and not wp:
                H.power_up('arret annule'); return 0
            if msg == WM_POWERBROADCAST:
                if wp == PBT_APMSUSPEND: H.power_down('mise en veille')
                elif wp in (PBT_APMRESUMESUSPEND, PBT_APMRESUMEAUTOMATIC): H.power_up('sortie de veille')
                return 1
        except Exception as e:
            log.warning('alimentation : %s', e)
        return u.DefWindowProcW(hwnd, msg, wp, lp)

    wc = WNDCLASSW(); wc.lpfnWndProc = WNDPROC(proc); wc.lpszClassName = 'LueurAlimentation'
    wc.hInstance = k.GetModuleHandleW(None)
    u.RegisterClassW(ctypes.byref(wc))
    # fenetre normale mais jamais affichee (une fenetre « message seulement » ne recoit pas ces annonces) ;
    # son titre n'est pas « Lueur » pour que window.find_window ne la prenne pas pour la fenetre de l'appli
    hwnd = u.CreateWindowExW(0, wc.lpszClassName, 'Lueur alimentation', 0, 0, 0, 0, 0, None, None, wc.hInstance, None)
    if not hwnd:
        log.warning('alimentation : fenetre impossible (%s)', ctypes.GetLastError()); return
    msg = wintypes.MSG()
    while u.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
        u.TranslateMessage(ctypes.byref(msg)); u.DispatchMessageW(ctypes.byref(msg))
