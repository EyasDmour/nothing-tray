# Nothing Tray — Design Spec

**Date:** 2027-01-02
**Location:** `/home/eyas/Projects/nothing-tray`
**Target Platform:** Windows 10 / 11 (x64, native Win32)

## Intent & Why

Provide a friend on Windows with an ultra-lightweight, trustworthy, pure-native Windows system-tray utility for Nothing and CMF earbuds/headphones that solves the one daily annoyance Windows doesn't handle natively — live **Left / Right / Case** battery levels and quick **ANC** switching — while handing off every other setting (EQ, gestures, spatial audio, dual connection, fit test) to the community web configurator at `https://earweb.bttl.xyz/`.

## Goals

- Live system-tray battery icon rendered in crisp Nothing-inspired dot-matrix digits (lowest active bud %, or single headset %, with low-battery red tint `<= 20%`, charging indicator, and automatic dark/light Windows taskbar contrast).
- Hover tooltip and native Windows tray menu showing Left, Right, and Case battery (with charging indicator and last-known Case reading + age when the lid is closed).
- Universal 3-way ANC toggle (**Noise Cancellation / Transparency / Off**) plus an **ANC Level** submenu (`High / Mid / Low / Adaptive`), automatically hidden when the connected headset does not respond to ANC queries.
- Clean **Open Ear Web (pauses app) ↗** handoff: immediately closes the Bluetooth RFCOMM socket, suppresses all polling/reconnection, switches the tray icon to a paused state (`||`), and opens `https://earweb.bttl.xyz/` in the default browser; one-click **Resume connection** reconnects when done.
- Native Windows citizenship: single-instance mutex, optional **Start with Windows** (`HKCU\...\Run`) toggle, automatic recovery on `explorer.exe` restart (`TaskbarCreated`), and automatic icon re-rendering on Windows light/dark theme change (`WM_SETTINGCHANGE`).
- Zero telemetry, zero network requests made by the app itself, zero WebView2 or Python runtime.

## Non-Goals

- Implementing EQ, custom EQ, gestures, spatial audio, dual-connection management, LDAC/AAC switching, fit test, or find-my-earbuds inside the tray app (all delegated to `https://earweb.bttl.xyz/`).
- Maintaining a large per-model hardware database or Fast Pair model-ID table.
- Supporting Linux or macOS GUIs (the pure-Rust core builds and unit-tests on Linux, while the tray/Bluetooth UI targets Windows).
- Custom borderless flyout cards or WebView2 panels.

## Anti-Goals

- **No background browser engine or heavy runtime** (no Tauri/WebView2, Electron, or PyInstaller).
- **No aggressive polling** (no 5-second request loops and no periodic 60-second RFCOMM connect/disconnect cycles that can glitch A2DP audio or miss lid-open case battery pushes).
- **No GDI handle leaks** across days of uptime when updating the tray icon.
- **No false-positive Bluetooth hijacking** of non-Nothing audio devices (e.g., AirPods, EarPods, EarFun).

## Constraints

- **Language & Dependencies:** Pure Rust (Edition 2021). Runtime dependency budget on Windows is strictly a single crate: `windows = "0.61"` (under `[target.'cfg(windows)'.dependencies]`). Zero external crate dependencies for the platform-independent core (`cargo test` on Linux uses only `std`).
- **Binary & Memory Budget:** Single standalone native Windows `.exe` built via GitHub Actions `windows-latest` (`x86_64-pc-windows-msvc`) with `lto = true`, `opt-level = "s"`, `strip = true`, `#![windows_subsystem = "windows"]`; target footprint ~1–2 MB on disk and ~2–5 MB RAM.
- **Bluetooth Transport:** Persistent, mostly-silent Winsock `AF_BTH` / `BTHPROTO_RFCOMM` connection using `SOCKADDR_BTH` with Nothing Service UUID `aeac4a03-dff5-498f-843a-34487cf133eb` and `port = 0` (Windows SDP resolves the RFCOMM channel automatically — no 1–30 port brute-force scan).
- **Polling Policy:** Passive blocking `recv()` for unsolicited battery (`0xE001`) and ANC (`0xE003`) pushes, plus one lightweight `0xC007` battery fallback query every 180 seconds while connected and unpaused. Zero reconnect or polling traffic while `PausedForWeb`.
- **Network Policy:** Zero network sockets or HTTP code in the binary. Opening `https://earweb.bttl.xyz/` uses `ShellExecuteW` to hand the URL to the user's default browser.
- **State Persistence:** Only one small plain-text cache file at `%LOCALAPPDATA%\nothing-tray\case_cache.txt` storing the last-seen case battery reading (`level=<u8>`, `timestamp=<u64>`).

## Approaches Considered

1. **Pure Rust + Win32 (`windows` crate only) — Chosen**
   - *Pros:* ~1–2 MB standalone `.exe`, ~2–5 MB RAM, zero runtime prerequisites on Windows, zero WebView2 processes, full unit testing of protocol/state/icon logic on Linux (`cargo test`), cross-target typechecking on Linux (`cargo check --target x86_64-pc-windows-gnu`), clean MSVC CI builds on GitHub Actions.
   - *Cons:* Uses Win32 C-style APIs (`Shell_NotifyIconW`, `CreatePopupMenu`, `CreateIconIndirect`) directly via `unsafe` wrappers.
2. **C# / .NET 8 WinForms (`NotifyIcon`) — Rejected**
   - *Pros:* High-level managed tray APIs.
   - *Cons:* Either requires installing .NET 8 Desktop Runtime on the target PC or ships a ~60+ MB self-contained bundle (NativeAOT does not support WinForms cleanly).
3. **Python + PyInstaller fork of `nothingx-pc` — Rejected**
   - *Pros:* Reuses existing Python prototype.
   - *Cons:* ~15–25 MB packed `.exe`, ~30–60 MB RAM, high Windows Defender false-positive rate, no tray support in the existing GUI, and requires rewriting the UI regardless.

## Chosen UX & Interaction (Option 1: Native Tray Menu)

- **Tray Icon (32×32 dynamic BGRA `HICON`):**
  - Connected: displays lowest active earbud percentage (`0`–`100`) in crisp 5×7 dot-matrix digits (or single-headset percentage for `0x06` devices). Foreground color adapts to Windows taskbar theme (`#FFFFFF` on dark taskbar, `#111111` on light taskbar), switches to `#E53935` when battery `<= 20%`, and draws a small accent dot when any bud is charging.
  - Paused for Ear Web: displays `||` in muted neutral gray.
  - Disconnected / Connecting: displays `--` in muted neutral gray.
- **Tray Hover Tooltip (<= 127 UTF-16 chars):**
  - Connected: e.g. `Nothing Ear (a) — L 85% • R 80% • Case 60% (5m ago)`
  - Paused: `Nothing Tray — Paused for Ear Web (click to resume)`
  - Disconnected: `Nothing Tray — Disconnected`
- **Click Behavior (Left or Right Click):** Opens a clean native Windows popup menu:
  ```text
  Nothing Ear (a)                     [disabled header]
  L 85%  •  R 80%  •  Case 60% ⚡     [disabled reading]
  ──────────────────────────────────
  ● Noise Cancellation                [hidden if ANC unsupported]
  ○ Transparency
  ○ Off
    ANC Level ▸ (High / Mid / Low / Adaptive)
  ──────────────────────────────────
  Open Ear Web (pauses app) ↗         [switches to "Resume connection" when paused]
  ✓ Start with Windows
  Quit
  ```

## Protocol Reference & Online Resources

- **Primary Protocol Reference:** [`radiance-project/ear-web`](https://github.com/radiance-project/ear-web)
  - [`res/js/bluetooth_socket.js`](https://github.com/radiance-project/ear-web/blob/main/res/js/bluetooth_socket.js) — RFCOMM service UUID (`aeac4a03-dff5-498f-843a-34487cf133eb`), frame header (`55 60 01` with CRC-16/MODBUS LE; `55 00 01` unsolicited without CRC), Battery (`0xC007` get / `0x4007` reply / `0xE001` push; `level = val & 0x7F`, `charging = val & 0x80`; device tags `0x02` Left, `0x03` Right, `0x04` Case, `0x06` Single), ANC (`0xC01E` get / `0x401E` reply / `0xE003` push / `0xF00F` set `[0x01, mode, 0x00]`; 3-byte TLV scan for `type == 0x01`; modes `0x01` High, `0x02` Mid, `0x03` Low, `0x04` Adaptive, `0x05`/`0x00` Off, `0x07`/`0xFE` Transparency).
  - [`res/js/device_common.js`](https://github.com/radiance-project/ear-web/blob/main/res/js/device_common.js) — ANC strength & transparency capabilities across Nothing/CMF models.
  - Live Web Configurator: [`https://earweb.bttl.xyz/`](https://earweb.bttl.xyz/)
- **Windows Native RFCOMM Reference:**
  - [`noiab3d/nothing-windows-ui` `ear.rs`](https://github.com/noiab3d/nothing-windows-ui/blob/main/rust/src-tauri/src/ear.rs) — Winsock `AF_BTH` / `SOCKADDR_BTH` + `BluetoothFindFirstDevice` / `BluetoothGetDeviceInfo` patterns with `windows = "0.61"`.
  - Microsoft Win32 Docs: [`SOCKADDR_BTH`](https://learn.microsoft.com/en-us/windows/win32/api/ws2bth/ns-ws2bth-sockaddr_bth) & [`BluetoothFindFirstDevice`](https://learn.microsoft.com/en-us/windows/win32/api/bluetoothapis/nf-bluetoothapis-bluetoothfindfirstdevice).

## Left to the Builder

- Exact 5×7 dot-matrix pixel coordinates and compact 3-digit `100` layout inside the 32×32 icon canvas (must be legible at 16×16 physical taskbar scaling).
- Reconnect backoff timing when earbuds disconnect (e.g., 3s–5s idle presence check via `BluetoothGetDeviceInfo` without opening sockets while disconnected).
- Exact Win32 menu command ID numbering and internal message ID constants (`WM_APP + 1`, `WM_APP + 2`).
