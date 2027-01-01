//! Registry, browser, single-instance and cache-file helpers.

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::state::CaseReading;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("NothingTray");

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Claims the per-session instance lock, which Windows releases when the process exits.
pub fn is_first_instance() -> bool {
    unsafe {
        let mutex = CreateMutexW(None, false, w!(r"Local\NothingTray"));
        mutex.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

pub fn open_ear_web() {
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("https://earweb.bttl.xyz/"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// The Run entry for this copy of the program.
fn autostart_command() -> Option<Vec<u16>> {
    let exe = std::env::current_exe().ok()?;
    Some(wide(format!("\"{}\"", exe.display())))
}

/// Whether the Run entry exists and points at this copy of the program.
pub fn autostart_enabled() -> bool {
    let Some(command) = autostart_command() else { return false };
    // One spare unit, so a longer entry fails instead of matching a prefix.
    let mut value = vec![0u16; command.len() + 1];
    let mut bytes = (value.len() * 2) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    result == ERROR_SUCCESS && value[..bytes as usize / 2] == command
}

pub fn set_autostart(enabled: bool) {
    unsafe {
        if !enabled {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        } else if let Some(command) = autostart_command() {
            let bytes = (command.len() * 2) as u32;
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                bytes,
            );
        }
    }
}

pub fn taskbar_is_light() -> bool {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut bytes),
        )
    };
    result == ERROR_SUCCESS && value != 0
}

fn case_file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("nothing-tray").join("case.txt"))
}

pub fn load_case() -> Option<CaseReading> {
    CaseReading::parse(&fs::read_to_string(case_file()?).ok()?)
}

/// Best effort: without the file, the case level is unknown until the case next reports.
pub fn save_case(case: &CaseReading) {
    if let Some(path) = case_file() {
        let _ = fs::create_dir_all(path.with_file_name(""));
        let _ = fs::write(path, case.serialize());
    }
}
