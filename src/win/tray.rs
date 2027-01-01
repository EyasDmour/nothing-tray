//! Tray icon, menu and message loop.

use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICONDATAW_0, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DispatchMessageW, FindWindowW, GetMessageW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenuEx, HICON, ICONINFO, MF_CHECKED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_NULL, WM_SETTINGCHANGE,
    WNDCLASSW,
};

use super::system::{self, wide};
use super::worker;
use crate::icon::{self, Glyph};
use crate::state::{Event, Pause, State};

const WM_TRAY: u32 = WM_APP + 1;
const WM_WORKER: u32 = WM_APP + 2;
/// `NIN_KEYSELECT`, which the windows crate leaves out: Enter or Space on the icon.
const KEY_SELECT: u32 = NIN_SELECT | 1;

const MENU_EAR_WEB: usize = 1;
const MENU_AUTOSTART: usize = 2;
const MENU_QUIT: usize = 3;

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Sent to every window when Explorer starts and needs the icon again.
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// Runs the tray app until the user quits. Returns at once if it is already running.
pub fn run() -> Result<()> {
    if !system::is_first_instance() {
        return Ok(());
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));

        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("NothingTray"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // A hidden top-level window: message-only windows don't get TaskbarCreated or WM_SETTINGCHANGE.
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("Nothing Tray"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(class.hInstance),
            None,
        )?;

        let (sender, events) = mpsc::channel();
        let target = window.0 as isize;
        let worker = worker::spawn(move |event| {
            let _ = sender.send(event);
            let _ = PostMessageW(Some(HWND(target as _)), WM_WORKER, WPARAM(0), LPARAM(0));
        })?;

        let mut tray = Tray { window, worker, events, state: State::new(system::load_case()), shown: None };
        tray.refresh();
        TRAY.set(Some(tray));

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_WORKER => with_tray(Tray::handle_events),
        WM_TRAY => {
            let notification = lparam.0 as u32 & 0xFFFF;
            if matches!(notification, NIN_SELECT | KEY_SELECT | WM_CONTEXTMENU) {
                let (x, y) = (wparam.0 as i16, (wparam.0 >> 16) as i16);
                show_menu(window, x.into(), y.into());
            }
        }
        WM_SETTINGCHANGE | WM_DISPLAYCHANGE => with_tray(Tray::refresh),
        _ if Some(&message) == TASKBAR_CREATED.get() => with_tray(|tray| {
            tray.shown = None;
            tray.refresh();
        }),
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn with_tray(action: impl FnOnce(&mut Tray)) {
    TRAY.with_borrow_mut(|tray| {
        if let Some(tray) = tray {
            action(tray);
        }
    });
}

/// The menu runs its own message loop, so the tray must not stay borrowed while it is open.
fn show_menu(window: HWND, x: i32, y: i32) {
    let mut lines = None;
    with_tray(|tray| {
        lines = Some((tray.state.title().to_owned(), tray.state.status(now()), tray.state.pause_state()));
    });
    let Some((title, status, pause)) = lines else { return };
    let autostart = system::autostart_enabled();
    match unsafe { pick_from_menu(window, x, y, &title, &status, pause, autostart) } {
        Ok(MENU_EAR_WEB) => with_tray(Tray::toggle_pause),
        Ok(MENU_AUTOSTART) => system::set_autostart(!autostart),
        Ok(MENU_QUIT) => with_tray(Tray::quit),
        _ => {}
    }
}

/// Returns the chosen item, or 0 if the menu was dismissed.
unsafe fn pick_from_menu(
    window: HWND,
    x: i32,
    y: i32,
    title: &str,
    status: &str,
    pause: Pause,
    autostart: bool,
) -> Result<usize> {
    let menu = CreatePopupMenu()?;
    let item = |flags, id, text: &str| {
        // A single "&" would underline the next letter.
        let text = wide(text.replace('&', "&&"));
        AppendMenuW(menu, MF_STRING | flags, id, PCWSTR(text.as_ptr()))
    };
    let enabled = Default::default();
    item(MF_GRAYED, 0, title)?;
    item(MF_GRAYED, 0, status)?;
    AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
    match pause {
        Pause::Running => item(enabled, MENU_EAR_WEB, "Open Ear Web (pauses battery updates)")?,
        Pause::Releasing => item(MF_GRAYED, 0, "Opening Ear Web")?,
        Pause::Paused => item(enabled, MENU_EAR_WEB, "Resume battery updates")?,
    }
    item(if autostart { MF_CHECKED } else { enabled }, MENU_AUTOSTART, "Start with Windows")?;
    item(enabled, MENU_QUIT, "Quit")?;

    // Without these two calls the menu stays open when the user clicks elsewhere.
    let _ = SetForegroundWindow(window);
    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
    let chosen = TrackPopupMenuEx(menu, flags.0, x, y, window, None);
    let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
    DestroyMenu(menu)?;
    Ok(chosen.0 as usize)
}

/// Everything that affects the icon, to skip redundant updates.
#[derive(PartialEq)]
struct Shown {
    glyph: Glyph,
    light: bool,
    size: usize,
    tooltip: String,
}

struct Tray {
    window: HWND,
    worker: worker::Handle,
    events: Receiver<Event>,
    state: State,
    shown: Option<Shown>,
}

impl Tray {
    fn handle_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            let released = event == Event::Released;
            let case = self.state.case();
            self.state.apply(event, now());
            if let Some(new) = self.state.case().filter(|new| Some(*new) != case) {
                system::save_case(&new);
            }
            if released {
                system::open_ear_web();
            }
        }
        self.refresh();
    }

    /// Opens Ear Web once the worker lets go of the earbuds, or takes them back.
    fn toggle_pause(&mut self) {
        match self.state.pause_state() {
            Pause::Running => {
                self.state.pause();
                self.worker.pause();
            }
            Pause::Paused => {
                self.state.resume();
                self.worker.resume();
            }
            Pause::Releasing => {}
        }
        self.refresh();
    }

    fn quit(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.notification());
            PostQuitMessage(0);
        }
    }

    fn refresh(&mut self) {
        let next = Shown {
            glyph: self.state.glyph(),
            light: system::taskbar_is_light(),
            size: tray_icon_size(),
            tooltip: self.state.tooltip(now()),
        };
        if self.shown.as_ref() == Some(&next) {
            return;
        }
        let Ok(icon) = Icon::new(&icon::render(next.glyph, next.light, next.size), next.size as i32) else {
            return;
        };
        let mut data = self.notification();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = icon.0;
        for (slot, unit) in data.szTip.iter_mut().zip(wide(&next.tooltip)) {
            *slot = unit;
        }
        // The shell copies the icon, so ours can be destroyed afterwards.
        let updated = unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data).as_bool()
                || Shell_NotifyIconW(NIM_ADD, &data).as_bool()
                    && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool()
        };
        self.shown = updated.then_some(next);
    }

    fn notification(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            Anonymous: NOTIFYICONDATAW_0 { uVersion: NOTIFYICON_VERSION_4 },
            ..Default::default()
        }
    }
}

struct Icon(HICON);

impl Icon {
    fn new(bgra: &[u8], size: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                // Negative for top-down rows.
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast(), bgra.len());
            // Windows uses the alpha channel, but still requires a mask.
            let mask_bits = vec![0u8; bgra.len()];
            let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr().cast()));
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                hbmMask: mask,
                hbmColor: color,
                ..Default::default()
            });
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            icon.map(Icon)
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

fn tray_icon_size() -> usize {
    unsafe {
        let dpi =
            FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).map_or(0, |taskbar| GetDpiForWindow(taskbar));
        GetSystemMetricsForDpi(SM_CXSMICON, if dpi == 0 { 96 } else { dpi }).max(16) as usize
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}
