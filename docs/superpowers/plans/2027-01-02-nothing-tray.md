# Nothing Tray Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a pure-native Windows system-tray application in Rust (~1–2 MB `.exe`, ~2–5 MB RAM, zero WebView2/Python) that displays live Nothing/CMF earbud battery levels in a dot-matrix tray icon, offers a native ANC toggle menu, and cleanly disconnects to hand off advanced settings to `https://earweb.bttl.xyz/`.

**Architecture:** Split into a zero-dependency pure-Rust core (`protocol`, `device_filter`, `state`, `icon`) that compiles and unit-tests natively on both Linux and Windows, and a thin `#[cfg(windows)]` Win32 adapter (`win::system`, `win::bluetooth`, `win::tray`) backed solely by `windows = "0.61"`. A background Bluetooth worker owns one persistent RFCOMM socket (`AF_BTH` + Nothing SDP UUID), listens passively for push updates, wakes the Win32 tray `WndProc` via `PostMessageW`, and immediately drops the socket when paused for Ear Web.

**Tech Stack:** Rust (Edition 2021), `windows = "0.61"` (`[target.'cfg(windows)'.dependencies]` only), Win32 Winsock Bluetooth (`AF_BTH` / `BTHPROTO_RFCOMM`), Win32 `Shell_NotifyIconW` / `CreatePopupMenu` / `CreateIconIndirect`, GitHub Actions (`windows-latest` MSVC release build).

**Spec:** `docs/superpowers/specs/2027-01-02-nothing-tray-design.md`

## Global Constraints

- Project lives at `/home/eyas/Projects/nothing-tray`.
- Runtime dependency budget: strictly `windows = "0.61"` under `[target.'cfg(windows)'.dependencies]`; zero third-party dependencies in the platform-independent core (`cargo test` on Linux uses `std` only).
- Zero network sockets or HTTP code anywhere in the binary; `https://earweb.bttl.xyz/` is opened solely via `ShellExecuteW`.
- Persistent RFCOMM link via `SOCKADDR_BTH` with `NOTHING_SERVICE = 0xaeac4a03_dff5_498f_843a_34487cf133eb` and `port = 0` (no 1–30 RFCOMM port scanning).
- Passive push listener (`0xE001` battery, `0xE003` ANC) plus 180-second fallback `0xC007` battery poll; zero reconnect or polling traffic while `PausedForWeb`.
- Windows subsystem entry (`#![cfg_attr(windows, windows_subsystem = "windows")]`) with `lto = true`, `opt-level = "s"`, `panic = "abort"`, `strip = true` in `[profile.release]`.
- Single plain-text cache file at `%LOCALAPPDATA%\nothing-tray\case_cache.txt`; no other disk state.

## Review Focus

1. **Charging bit (`0x80`), `0%` case reading, and single-unit (`0x06`) headsets:** Unmasked charging readings produce `>100%` (e.g., `0x80 | 85 = 213%`), naive `level > 0` hides `0%` case readings, and single-headset devices (Nothing Headphone / CMF Neckband) use tag `0x06` instead of `0x02`/`0x03`. Pinned in Task 1 (`test_parse_battery_charging_zero_case_and_single`) and Task 3 (`test_menu_and_tooltip_single_and_zero_case`).
2. **RFCOMM stream framing, unsolicited no-CRC pushes, bad CRC resync, and CMF ANC TLV offset:** `recv()` splits or coalesces frames arbitrarily, prepends noise, mixes `55 60 01` (CRC) with `55 00 01` (no CRC), and CMF Buds put extra 3-byte TLV entries before `type == 0x01` in ANC replies. Pinned in Task 1 (`test_stream_parser_chunked_coalesced_and_corrupt_crc`, `test_parse_anc_cmf_tlv_offset_and_special_codes`).
3. **Device-name false positives & connected-device priority:** Loose `"ear"` matching grabs "AirPods", "EarPods", "EarFun", or "Gear S3", and multiple paired Nothing devices must prioritize the actively connected one. Pinned in Task 2 (`test_rejects_non_nothing_ear_names_and_prefers_connected`).
4. **Pause-for-Ear-Web socket release & reconnect suppression:** Opening `earweb.bttl.xyz` while a fallback poll or reconnect loop fires would re-lock the RFCOMM channel and break WebSerial; socket closure must precede browser launch and block all polling/reconnect until explicit `Resume`. Pinned in Task 3 (`test_pause_for_web_blocks_reconnect_until_resume`) and verified structurally in Task 6 (`Worker::handle_command` closes active `RfcommLink` before signaling ready/paused).
5. **Explorer restart (`TaskbarCreated`), Windows light/dark taskbar theme switch (`WM_SETTINGCHANGE`), and `HICON` GDI handle leaks:** Missing `TaskbarCreated` loses the tray icon after Explorer restarts, static icon colors become invisible on light taskbars, and omitting `DestroyIcon` leaks GDI handles over multi-day uptime. Pinned in Task 4 (`test_icon_colors_adapt_to_light_and_dark_taskbar`) and wired with explicit `DestroyIcon` / `TaskbarCreated` / `WM_SETTINGCHANGE` handling in Task 7.

---

## File Structure

- `Cargo.toml` — Crate metadata, release optimization profile, and `[target.'cfg(windows)'.dependencies]` (`windows = "0.61"` with exact Win32 features).
- `src/lib.rs` — Exports pure-Rust modules (`protocol`, `device_filter`, `state`, `icon`) for native `cargo test` on Linux and Windows.
- `src/protocol.rs` — Nothing RFCOMM wire constants, `crc16`, `build_frame`, `StreamParser`, `Frame`, `BatteryReading`, `BatteryUpdate`, `AncMode`, `parse_battery`, `parse_anc`, `build_anc_set`.
- `src/device_filter.rs` — `PairedDevice`, `is_nothing_headset`, `select_best_device`.
- `src/state.rs` — `ConnectionState`, `CaseCache`, `AppState`, `MenuAction`, `MenuEntry`, `MenuModel`, state transitions, tooltip/header/age formatting, plain-text `CaseCache` serialization.
- `src/icon.rs` — 32×32 BGRA dot-matrix icon pixel renderer (`render_tray_icon`) for `0`–`100`, `--`, `||`, charging dot, low-battery red (`<= 20%`), and light/dark taskbar foreground colors.
- `src/win/mod.rs` — `#[cfg(windows)]` module root exposing `system`, `bluetooth`, and `tray`.
- `src/win/system.rs` — Single-instance `CreateMutexW` guard, `ShellExecuteW` Ear Web launcher, `HKCU\...\Run` autostart query/toggle, `SystemUsesLightTheme` reader, `%LOCALAPPDATA%\nothing-tray\case_cache.txt` I/O.
- `src/win/bluetooth.rs` — Winsock `WSAStartup`, `BluetoothFindFirstDevice` enumeration, `BluetoothGetDeviceInfo` status check, `RfcommLink` (`AF_BTH`, `NOTHING_SERVICE`, `port = 0`), background worker thread with `PauseForWeb` immediate socket close + 180s fallback poll + `PostMessageW` UI notification.
- `src/win/tray.rs` — Hidden Win32 window + `WndProc`, `Shell_NotifyIconW` add/modify/delete, `TaskbarCreated` recovery, `WM_SETTINGCHANGE` theme re-render, `CreateDIBSection` + `CreateIconIndirect` + `DestroyIcon` lifecycle, `CreatePopupMenu` + `TrackPopupMenuEx` menu dispatch.
- `src/main.rs` — `#![cfg_attr(windows, windows_subsystem = "windows")]` entrypoint wiring single-instance guard, Win32 Bluetooth worker, and tray event loop (plus minimal non-Windows stub so `cargo check` succeeds on Linux).
- `.github/workflows/build-windows.yml` — GitHub Actions CI running `cargo test` and building `x86_64-pc-windows-msvc` release `.exe` artifact.
- `README.md` — End-user Windows instructions, Ear Web handoff notes, protocol attributions, and build steps.

---

### Task 1: Project Scaffold, Wire Protocol Framing & Stream Parser

**Files:**
- Create: `Cargo.toml`
- Create: `.gitignore`
- Create: `src/lib.rs`
- Create: `src/protocol.rs`

**Interfaces:**
- Consumes: none (`std` only)
- Produces (`src/protocol.rs`):
  - `pub const NOTHING_SERVICE_UUID: u128 = 0xaeac4a03_dff5_498f_843a_34487cf133eb;`
  - `pub const CMD_GET_BATTERY: u16 = 0xC007;`
  - `pub const CMD_RSP_BATTERY: u16 = 0x4007;`
  - `pub const CMD_PUSH_BATTERY: u16 = 0xE001;`
  - `pub const CMD_GET_ANC: u16 = 0xC01E;`
  - `pub const CMD_RSP_ANC: u16 = 0x401E;`
  - `pub const CMD_PUSH_ANC: u16 = 0xE003;`
  - `pub const CMD_SET_ANC: u16 = 0xF00F;`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct Frame { pub cmd: u16, pub op_id: u8, pub payload: Vec<u8> }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct BatteryReading { pub level: u8, pub charging: bool }`
  - `#[derive(Debug, Clone, Default, PartialEq, Eq)] pub struct BatteryUpdate { pub left: Option<BatteryReading>, pub right: Option<BatteryReading>, pub case: Option<BatteryReading>, pub single: Option<BatteryReading> }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum AncMode { High, Mid, Low, Adaptive, Transparency, Off }`
  - `impl AncMode { pub fn wire_byte(self) -> u8; pub fn is_nc(self) -> bool; }`
  - `pub fn crc16(data: &[u8]) -> u16`
  - `pub fn build_frame(cmd: u16, op_id: u8, payload: &[u8]) -> Vec<u8>`
  - `pub fn build_anc_set(mode: AncMode, op_id: u8) -> Vec<u8>`
  - `pub struct StreamParser` with `pub fn new() -> Self`, `pub fn feed(&mut self, data: &[u8])`, `pub fn next_frame(&mut self) -> Option<Frame>`, `pub fn clear(&mut self)`
  - `pub fn parse_battery(payload: &[u8]) -> BatteryUpdate`
  - `pub fn parse_anc(payload: &[u8]) -> Option<AncMode>`

- [ ] **Step 1: Initialize git repo and scaffold `Cargo.toml`, `.gitignore`, `src/lib.rs`, and failing `src/protocol.rs` tests**

Create `/home/eyas/Projects/nothing-tray/Cargo.toml` with package `nothing-tray` (edition `2021`, version `0.1.0`), `[profile.release]` (`codegen-units = 1`, `lto = true`, `opt-level = "s"`, `panic = "abort"`, `strip = true`), and `[target.'cfg(windows)'.dependencies]` containing `windows = { version = "0.61", features = ["Win32_Devices_Bluetooth", "Win32_Foundation", "Win32_Graphics_Gdi", "Win32_Networking_WinSock", "Win32_Security", "Win32_System_LibraryLoader", "Win32_System_Registry", "Win32_System_Threading", "Win32_UI_Shell", "Win32_UI_WindowsAndMessaging"] }`.

Create `.gitignore` ignoring `/target/`.
Create `src/lib.rs` declaring `pub mod protocol;`.
Create `src/protocol.rs` with stubbed signatures (`todo!()`) and unit tests covering:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_crc16_and_build_frame_get_battery() {
        let frame = build_frame(CMD_GET_BATTERY, 1, &[]);
        assert_eq!(&frame[..8], &[0x55, 0x60, 0x01, 0x07, 0xC0, 0x00, 0x00, 0x01]);
        assert_eq!(frame.len(), 10);
        let expected_crc = crc16(&frame[..8]).to_le_bytes();
        assert_eq!(&frame[8..10], &expected_crc);
    }

    #[test]
    fn test_stream_parser_chunked_coalesced_and_corrupt_crc() {
        let f1 = build_frame(CMD_RSP_BATTERY, 1, &[0x02, 0x02, 0x50, 0x03, 0x4B]);
        // Unsolicited push (55 00 01, no CRC) for ANC transparency
        let f2 = vec![0x55, 0x00, 0x01, 0x03, 0xE0, 0x03, 0x00, 0x00, 0x01, 0x07, 0x00];
        let mut corrupt = build_frame(CMD_RSP_ANC, 2, &[0x01, 0x05, 0x00]);
        *corrupt.last_mut().unwrap() ^= 0xFF;

        let mut wire = vec![0xAA, 0xBB]; // leading garbage
        wire.extend_from_slice(&corrupt);
        wire.extend_from_slice(&f1);
        wire.extend_from_slice(&f2);

        let mut parser = StreamParser::new();
        for chunk in wire.chunks(3) {
            parser.feed(chunk);
        }

        let got1 = parser.next_frame().expect("first valid frame");
        assert_eq!(got1.cmd, CMD_RSP_BATTERY);
        assert_eq!(got1.payload, vec![0x02, 0x02, 0x50, 0x03, 0x4B]);

        let got2 = parser.next_frame().expect("second unsolicited frame");
        assert_eq!(got2.cmd, CMD_PUSH_ANC);
        assert_eq!(got2.payload, vec![0x01, 0x07, 0x00]);

        assert_eq!(parser.next_frame(), None);
    }

    #[test]
    fn test_parse_battery_charging_zero_case_and_single() {
        // 3 devices: left=85% charging (0x80|85), right=80% not charging, case=0% not charging
        let b = parse_battery(&[0x03, 0x02, 0x80 | 85, 0x03, 80, 0x04, 0x00]);
        assert_eq!(b.left, Some(BatteryReading { level: 85, charging: true }));
        assert_eq!(b.right, Some(BatteryReading { level: 80, charging: false }));
        assert_eq!(b.case, Some(BatteryReading { level: 0, charging: false }));
        assert_eq!(b.single, None);

        // Single-unit headset (tag 0x06), clamped at 100
        let s = parse_battery(&[0x01, 0x06, 0x80 | 120]);
        assert_eq!(s.single, Some(BatteryReading { level: 100, charging: true }));
    }

    #[test]
    fn test_parse_anc_cmf_tlv_offset_and_special_codes() {
        assert_eq!(parse_anc(&[0x01, 0x01, 0x00]), Some(AncMode::High));
        assert_eq!(parse_anc(&[0x01, 0x02, 0x00]), Some(AncMode::Mid));
        assert_eq!(parse_anc(&[0x01, 0x03, 0x00]), Some(AncMode::Low));
        assert_eq!(parse_anc(&[0x01, 0x04, 0x00]), Some(AncMode::Adaptive));
        assert_eq!(parse_anc(&[0x01, 0x05, 0x00]), Some(AncMode::Off));
        assert_eq!(parse_anc(&[0x01, 0x00, 0x00]), Some(AncMode::Off));
        assert_eq!(parse_anc(&[0x01, 0x07, 0x00]), Some(AncMode::Transparency));
        assert_eq!(parse_anc(&[0x01, 0xFE, 0x00]), Some(AncMode::Transparency));
        // CMF Buds leading TLV record before type 0x01
        assert_eq!(parse_anc(&[0x02, 0x09, 0x00, 0x01, 0x07, 0x00]), Some(AncMode::Transparency));
        assert_eq!(parse_anc(&[]), None);
    }

    #[test]
    fn test_build_anc_set() {
        let frame = build_anc_set(AncMode::Transparency, 7);
        let mut p = StreamParser::new();
        p.feed(&frame);
        let decoded = p.next_frame().unwrap();
        assert_eq!(decoded.cmd, CMD_SET_ANC);
        assert_eq!(decoded.op_id, 7);
        assert_eq!(decoded.payload, vec![0x01, 0x07, 0x00]);
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test protocol`
Expected: FAIL (panics on `todo!()`).

- [ ] **Step 3: Implement `src/protocol.rs`**

Implement:
- `crc16(data: &[u8]) -> u16`: standard CRC-16/MODBUS (init `0xFFFF`, polynomial `0xA001` reflected).
- `build_frame(cmd: u16, op_id: u8, payload: &[u8]) -> Vec<u8>`: header `[0x55, 0x60, 0x01, cmd_lo, cmd_hi, len_lo, len_hi, op_id]` + `payload` + `crc16(&frame).to_le_bytes()`.
- `StreamParser::next_frame`: scan for `0x55`, check `(buf[1] == 0x60 || buf[1] == 0x00) && buf[2] == 0x01`, compute `plen = u16::from_le_bytes([buf[5], buf[6]]) as usize`, require `total = 8 + plen + if with_crc { 2 } else { 0 }`, validate CRC when `with_crc` (accepting either full-frame CRC `&buf[..total - 2]` or CMF payload-only CRC `&buf[8..8 + plen]`), on CRC mismatch drop byte `0` and continue scanning.
- `parse_battery(payload: &[u8]) -> BatteryUpdate`: read `count = payload[0] as usize`, iterate `0..count` reading `(tag, val)` pairs while within bounds, compute `level = (val & 0x7F).min(100)` and `charging = (val & 0x80) != 0`, map `0x02 => left`, `0x03 => right`, `0x04 => case`, `0x06 => single`.
- `parse_anc(payload: &[u8]) -> Option<AncMode>`: step by 3 bytes (`chunks(3)` or `i += 3` while `i + 1 < payload.len()`), match `type == 0x01` and decode `0x01 => High`, `0x02 => Mid`, `0x03 => Low`, `0x04 => Adaptive`, `0x00 | 0x05 => Off`, `0x07 | 0xFE => Transparency`.
- `build_anc_set(mode: AncMode, op_id: u8) -> Vec<u8>`: calls `build_frame(CMD_SET_ANC, op_id, &[0x01, mode.wire_byte(), 0x00])`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test protocol`
Expected: PASS (5 tests passing).

- [ ] **Step 5: Initialize git and commit**

```bash
cd /home/eyas/Projects/nothing-tray
git init
git add -- Cargo.toml .gitignore src/lib.rs src/protocol.rs docs/superpowers/specs/2027-01-02-nothing-tray-design.md docs/superpowers/plans/2027-01-02-nothing-tray.md
git commit -m "feat: scaffold nothing-tray and implement RFCOMM protocol codec"
```

---

### Task 2: Paired Nothing/CMF Headset Matching & Prioritization

**Files:**
- Create: `src/device_filter.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Consumes: none (`std` only)
- Produces (`src/device_filter.rs`):
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct PairedDevice { pub name: String, pub mac_u64: u64, pub connected: bool }`
  - `pub fn is_nothing_headset(name: &str) -> bool`
  - `pub fn select_best_device(devices: &[PairedDevice]) -> Option<PairedDevice>`

- [ ] **Step 1: Expose `pub mod device_filter;` in `src/lib.rs` and write failing tests in `src/device_filter.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rejects_non_nothing_ear_names_and_prefers_connected() {
        assert!(is_nothing_headset("Nothing Ear (a)"));
        assert!(is_nothing_headset("Nothing Ear (2)"));
        assert!(is_nothing_headset("Nothing Ear"));
        assert!(is_nothing_headset("CMF Buds Pro 2"));
        assert!(is_nothing_headset("CMF Neckband Pro"));
        assert!(is_nothing_headset("Nothing Headphone (1)"));
        assert!(is_nothing_headset("Ear (1)"));
        assert!(is_nothing_headset("Ear (stick)"));
        assert!(is_nothing_headset("Ear (open)"));

        // Must reject unrelated Bluetooth devices containing "ear" or "buds"
        assert!(!is_nothing_headset("Apple EarPods"));
        assert!(!is_nothing_headset("EarFun Air Pro 3"));
        assert!(!is_nothing_headset("Galaxy Buds2 Pro"));
        assert!(!is_nothing_headset("Samsung Gear S3"));
        assert!(!is_nothing_headset("Nothing Phone (2)"));

        let devs = vec![
            PairedDevice { name: "EarFun Air Pro 3".into(), mac_u64: 1, connected: true },
            PairedDevice { name: "Nothing Ear (1)".into(), mac_u64: 2, connected: false },
            PairedDevice { name: "Nothing Ear (a)".into(), mac_u64: 3, connected: true },
        ];
        let picked = select_best_device(&devs).expect("should pick connected Nothing Ear (a)");
        assert_eq!(picked.mac_u64, 3);
    }

    #[test]
    fn test_falls_back_to_disconnected_nothing_device_when_none_connected() {
        let devs = vec![
            PairedDevice { name: "CMF Buds".into(), mac_u64: 42, connected: false },
        ];
        assert_eq!(select_best_device(&devs).map(|d| d.mac_u64), Some(42));
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test device_filter`
Expected: FAIL.

- [ ] **Step 3: Implement `is_nothing_headset` and `select_best_device` in `src/device_filter.rs`**

`is_nothing_headset(name: &str) -> bool`: lowercase and trim `name`. Match if:
- `(low.contains("nothing") || low.contains("cmf"))` AND any of `["ear", "buds", "headphone", "neckband", "clip"]` appears (prevents matching "Nothing Phone"), OR
- `low.starts_with("ear (")` (handles Nothing's unbranded Bluetooth names like `Ear (1)`, `Ear (2)`, `Ear (stick)`, `Ear (open)`, `Ear (a)`).

`select_best_device(devices: &[PairedDevice]) -> Option<PairedDevice>`: filter by `is_nothing_headset(&d.name)`, return first device with `connected == true` if any, else first matching remembered device.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test device_filter`
Expected: PASS (2 tests passing).

- [ ] **Step 5: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- src/lib.rs src/device_filter.rs
git commit -m "feat: add Nothing/CMF Bluetooth headset filter and priority selection"
```

---

### Task 3: Application State, Case-Battery Cache & Native Menu Model

**Files:**
- Create: `src/state.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Consumes: `crate::protocol::{AncMode, BatteryReading, BatteryUpdate}`
- Produces (`src/state.rs`):
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum ConnectionState { Disconnected, Connecting, Connected, PausedForWeb }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub struct CaseCache { pub level: u8, pub timestamp_secs: u64 }`
  - `impl CaseCache { pub fn parse(text: &str) -> Option<Self>; pub fn serialize(self) -> String; }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum MenuAction { SetAnc(AncMode), OpenEarWeb, ResumeConnection, ToggleAutostart, Quit }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub enum MenuEntry { Label(String), Separator, Item { label: String, action: MenuAction, checked: bool, radio: bool, enabled: bool }, Submenu { label: String, items: Vec<MenuEntry> } }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct MenuModel { pub tooltip: String, pub entries: Vec<MenuEntry> }`
  - `#[derive(Debug, Clone)] pub struct AppState` with:
    - `pub fn new(case_cache: Option<CaseCache>, autostart: bool) -> Self`
    - `pub fn connection(&self) -> ConnectionState`
    - `pub fn should_poll_or_reconnect(&self) -> bool`
    - `pub fn set_device_name(&mut self, name: Option<String>)`
    - `pub fn set_connection(&mut self, state: ConnectionState)`
    - `pub fn pause_for_web(&mut self)`
    - `pub fn resume_from_web(&mut self)`
    - `pub fn apply_battery(&mut self, update: BatteryUpdate, now_secs: u64) -> Option<CaseCache>` (returns `Some(new_cache)` when persisted case cache changed)
    - `pub fn apply_anc(&mut self, mode: AncMode)` (sets `anc_supported = true`, updates current mode & `last_nc_strength` when `mode.is_nc()`)
    - `pub fn set_autostart(&mut self, enabled: bool)`
    - `pub fn preferred_nc_mode(&self) -> AncMode` (returns `last_nc_strength`, defaulting to `AncMode::High`)
    - `pub fn tray_battery_summary(&self) -> Option<BatteryReading>` (lowest active L/R bud level, or `single`; charging = true if any active bud is charging)
    - `pub fn build_menu(&self, now_secs: u64) -> MenuModel`
  - `pub fn format_age(elapsed_secs: u64) -> String` (`"just now"`, `"<N>m ago"`, `"<N>h ago"`, `"<N>d ago"`)

- [ ] **Step 1: Expose `pub mod state;` in `src/lib.rs` and write failing tests in `src/state.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_case_cache_roundtrip() {
        let c = CaseCache { level: 64, timestamp_secs: 1_700_000_000 };
        assert_eq!(CaseCache::parse(&c.serialize()), Some(c));
        assert_eq!(CaseCache::parse("garbage"), None);
    }

    #[test]
    fn test_pause_for_web_blocks_reconnect_until_resume() {
        let mut st = AppState::new(None, false);
        st.set_device_name(Some("Nothing Ear (a)".into()));
        st.set_connection(ConnectionState::Connected);
        assert!(st.should_poll_or_reconnect());

        st.pause_for_web();
        assert_eq!(st.connection(), ConnectionState::PausedForWeb);
        assert!(!st.should_poll_or_reconnect());

        let menu = st.build_menu(1000);
        assert!(menu.tooltip.contains("Paused"));
        assert!(menu.entries.iter().any(|e| matches!(
            e,
            MenuEntry::Item { action: MenuAction::ResumeConnection, .. }
        )));
        assert!(!menu.entries.iter().any(|e| matches!(
            e,
            MenuEntry::Item { action: MenuAction::OpenEarWeb, .. }
        )));

        st.resume_from_web();
        assert_eq!(st.connection(), ConnectionState::Connecting);
        assert!(st.should_poll_or_reconnect());
    }

    #[test]
    fn test_menu_and_tooltip_single_and_zero_case() {
        let mut st = AppState::new(None, true);
        st.set_device_name(Some("Nothing Ear (a)".into()));
        st.set_connection(ConnectionState::Connected);

        // Zero-percent case reading must display as 0%, not be hidden
        let cached = st.apply_battery(
            BatteryUpdate {
                left: Some(BatteryReading { level: 85, charging: false }),
                right: Some(BatteryReading { level: 80, charging: true }),
                case: Some(BatteryReading { level: 0, charging: false }),
                single: None,
            },
            1000,
        );
        assert_eq!(cached, Some(CaseCache { level: 0, timestamp_secs: 1000 }));
        assert_eq!(st.tray_battery_summary(), Some(BatteryReading { level: 80, charging: true }));

        let menu = st.build_menu(1000);
        assert!(menu.tooltip.len() <= 127);
        assert!(menu.tooltip.contains("L 85%"));
        assert!(menu.tooltip.contains("R 80%"));
        assert!(menu.tooltip.contains("Case 0%"));
        // ANC hidden before any ANC response received
        assert!(!menu.entries.iter().any(|e| matches!(e, MenuEntry::Item { action: MenuAction::SetAnc(_), .. })));

        // Once ANC reply arrives, ANC toggle + Level submenu appear
        st.apply_anc(AncMode::Adaptive);
        assert_eq!(st.preferred_nc_mode(), AncMode::Adaptive);
        let menu_anc = st.build_menu(1600);
        assert!(menu_anc.entries.iter().any(|e| matches!(
            e,
            MenuEntry::Item { action: MenuAction::SetAnc(AncMode::Adaptive), checked: true, .. }
        )));
        assert!(menu_anc.entries.iter().any(|e| matches!(e, MenuEntry::Submenu { .. })));

        // Single-unit headset (0x06)
        let mut single_st = AppState::new(None, false);
        single_st.set_device_name(Some("CMF Neckband Pro".into()));
        single_st.set_connection(ConnectionState::Connected);
        single_st.apply_battery(
            BatteryUpdate {
                single: Some(BatteryReading { level: 65, charging: false }),
                ..Default::default()
            },
            2000,
        );
        assert_eq!(single_st.tray_battery_summary(), Some(BatteryReading { level: 65, charging: false }));
        assert!(single_st.build_menu(2000).tooltip.contains("65%"));
    }

    #[test]
    fn test_stale_case_cache_age_shown_when_case_missing_from_push() {
        let mut st = AppState::new(Some(CaseCache { level: 60, timestamp_secs: 1000 }), false);
        st.set_device_name(Some("Nothing Ear (a)".into()));
        st.set_connection(ConnectionState::Connected);
        st.apply_battery(
            BatteryUpdate {
                left: Some(BatteryReading { level: 90, charging: false }),
                right: Some(BatteryReading { level: 90, charging: false }),
                case: None,
                single: None,
            },
            1300, // 5 minutes later
        );
        let menu = st.build_menu(1300);
        assert!(menu.tooltip.contains("Case 60% (5m ago)"));
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test state`
Expected: FAIL.

- [ ] **Step 3: Implement `src/state.rs`**

Implement `AppState`, `CaseCache`, `format_age`, and `build_menu`:
- `CaseCache::serialize` writes `level={}\ntimestamp={}\n`; `parse` reads those two keys ignoring blank/unknown lines.
- `apply_battery` updates live battery fields (`left`, `right`, `single`, `case`), and when `update.case` is `Some(c)` updates `case_cache` and returns `Some(new_cache)` if level changed or >= 300s elapsed since last saved timestamp.
- `tray_battery_summary` returns `None` unless `connection == Connected`; for L/R picks the minimum `level` among present `left`/`right` with `charging = left.charging || right.charging`, falling back to `single`.
- `build_menu` emits:
  1. Disabled device/status header (`Nothing Ear (a)` or `Nothing Tray — Disconnected` / `Paused for Ear Web`).
  2. Disabled battery summary line when connected (e.g. `L 85%  •  R 80% ⚡  •  Case 60% (5m ago)` or `Battery 65%`).
  3. If `Connected` and `anc_supported`: separator + 3 radio items (`Noise Cancellation` targeting `preferred_nc_mode()`, `Transparency`, `Off`) + `ANC Level` submenu (`High`, `Mid`, `Low`, `Adaptive` with radio check on active level).
  4. Separator + either `Open Ear Web (pauses app) ↗` (`MenuAction::OpenEarWeb`) or, when `PausedForWeb`, `Resume connection` (`MenuAction::ResumeConnection`).
  5. `Start with Windows` (`MenuAction::ToggleAutostart`, `checked: self.autostart`) + `Quit` (`MenuAction::Quit`).
- Truncate `tooltip` safely at char boundary to `<= 127` UTF-16 code units (Win32 `NOTIFYICONDATAW::szTip` hard limit is 128 including NUL).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test state`
Expected: PASS (4 tests passing).

- [ ] **Step 5: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- src/lib.rs src/state.rs
git commit -m "feat: add application state, case battery cache, and tray menu model"
```

---

### Task 4: Dynamic 32×32 Dot-Matrix Tray Icon Renderer

**Files:**
- Create: `src/icon.rs`
- Modify: `src/lib.rs`

**Interfaces:**
- Consumes: `crate::protocol::BatteryReading`, `crate::state::ConnectionState`
- Produces (`src/icon.rs`):
  - `pub const ICON_SIZE: usize = 32;`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum TaskbarTheme { Dark, Light }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum IconKind { Battery(BatteryReading), Paused, Disconnected }`
  - `pub fn icon_kind_for(conn: ConnectionState, bat: Option<BatteryReading>) -> IconKind`
  - `pub fn render_tray_icon(kind: IconKind, theme: TaskbarTheme) -> Vec<u8>` (returns `ICON_SIZE * ICON_SIZE * 4` bytes in top-down BGRA premultiplied/straight alpha suitable for Win32 32-bit DIB `CreateIconIndirect`)

- [ ] **Step 1: Expose `pub mod icon;` in `src/lib.rs` and write failing tests in `src/icon.rs`**

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn non_transparent_pixels(bgra: &[u8]) -> Vec<[u8; 4]> {
        bgra.chunks_exact(4).filter(|p| p[3] > 0).map(|p| [p[0], p[1], p[2], p[3]]).collect()
    }

    #[test]
    fn test_icon_buffer_dimensions_and_distinct_states() {
        let b85 = render_tray_icon(IconKind::Battery(BatteryReading { level: 85, charging: false }), TaskbarTheme::Dark);
        let b100 = render_tray_icon(IconKind::Battery(BatteryReading { level: 100, charging: false }), TaskbarTheme::Dark);
        let paused = render_tray_icon(IconKind::Paused, TaskbarTheme::Dark);
        let disc = render_tray_icon(IconKind::Disconnected, TaskbarTheme::Dark);

        assert_eq!(b85.len(), ICON_SIZE * ICON_SIZE * 4);
        assert_eq!(b100.len(), ICON_SIZE * ICON_SIZE * 4);
        assert!(!non_transparent_pixels(&b85).is_empty());
        assert_ne!(b85, b100);
        assert_ne!(b85, paused);
        assert_ne!(paused, disc);
    }

    #[test]
    fn test_icon_colors_adapt_to_light_and_dark_taskbar() {
        let dark = render_tray_icon(IconKind::Battery(BatteryReading { level: 75, charging: false }), TaskbarTheme::Dark);
        let light = render_tray_icon(IconKind::Battery(BatteryReading { level: 75, charging: false }), TaskbarTheme::Light);
        let low = render_tray_icon(IconKind::Battery(BatteryReading { level: 15, charging: false }), TaskbarTheme::Dark);
        let charging = render_tray_icon(IconKind::Battery(BatteryReading { level: 75, charging: true }), TaskbarTheme::Dark);

        let dark_px = non_transparent_pixels(&dark);
        let light_px = non_transparent_pixels(&light);
        let low_px = non_transparent_pixels(&low);

        // Dark taskbar uses white pixels (B=255, G=255, R=255)
        assert!(dark_px.iter().all(|p| p[0] == 255 && p[1] == 255 && p[2] == 255));
        // Light taskbar uses near-black pixels (B=17, G=17, R=17)
        assert!(light_px.iter().all(|p| p[0] == 17 && p[1] == 17 && p[2] == 17));
        // Low battery (<=20%) renders in red (#E53935 -> BGRA [0x35, 0x39, 0xE5, 0xFF])
        assert!(low_px.iter().all(|p| p[2] == 0xE5 && p[1] == 0x39 && p[0] == 0x35));
        // Charging adds extra green accent pixels (#4CAF50)
        assert!(non_transparent_pixels(&charging).len() > dark_px.len());
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test icon`
Expected: FAIL.

- [ ] **Step 3: Implement `src/icon.rs`**

Implement a clean 32×32 BGRA dot-matrix renderer:
- 5×7 dot-matrix glyphs for digits `0`–`9` (rendered at 2×2 pixel dots with 1px spacing so two digits fit crisply in 32×32 and stay sharp downscaled to 16×16 on 100% DPI taskbars), plus a compact 3×7 glyph set for `100` so three digits fit comfortably within 32px width.
- `Paused` renders two bold vertical dot-matrix bars (`||`) in muted gray (`#9E9E9E` on dark, `#666666` on light).
- `Disconnected` renders `--` in muted gray.
- `Battery(reading)`: foreground `#FFFFFF` (Dark) / `#111111` (Light), overridden to `#E53935` when `reading.level <= 20`. When `reading.charging`, draw a 4×4 green accent dot (`#4CAF50`) in the bottom-right corner.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test icon`
Expected: PASS (2 tests passing).

- [ ] **Step 5: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- src/lib.rs src/icon.rs
git commit -m "feat: add 32x32 theme-aware dot-matrix tray icon renderer"
```

---

### Task 5: Windows System Integration (`src/win/system.rs`)

**Files:**
- Create: `src/win/mod.rs`
- Create: `src/win/system.rs`

**Interfaces:**
- Consumes: `crate::icon::TaskbarTheme`, `crate::state::CaseCache`
- Produces (`src/win/system.rs`):
  - `pub const EAR_WEB_URL: &str = "https://earweb.bttl.xyz/";`
  - `pub struct InstanceGuard(HANDLE);` (closes handle on `Drop`)
  - `pub fn acquire_single_instance() -> Option<InstanceGuard>` (`None` if `ERROR_ALREADY_EXISTS`)
  - `pub fn open_ear_web()` (`ShellExecuteW` `"open"` `EAR_WEB_URL`)
  - `pub fn is_autostart_enabled() -> bool` (checks `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `"NothingTray"`)
  - `pub fn set_autostart(enabled: bool) -> bool` (sets quoted `std::env::current_exe()` path or deletes `"NothingTray"`)
  - `pub fn detect_taskbar_theme() -> TaskbarTheme` (reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\SystemUsesLightTheme`, defaults to `Dark`)
  - `pub fn load_case_cache() -> Option<CaseCache>` / `pub fn save_case_cache(cache: CaseCache)` (reads/writes `%LOCALAPPDATA%\nothing-tray\case_cache.txt`)
  - `pub fn to_wide_null(s: &str) -> Vec<u16>`

- [ ] **Step 1: Add `x86_64-pc-windows-gnu` rustup target (for Win32 typechecking on Linux)**

Run: `rustup target add x86_64-pc-windows-gnu`
Expected: installs `rust-std-x86_64-pc-windows-gnu` cleanly (no sudo, no linker needed for `cargo check`).

- [ ] **Step 2: Create `src/win/mod.rs` and implement `src/win/system.rs`**

Implement all functions above using `windows::Win32::System::Threading::CreateMutexW`, `windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE}`, `windows::Win32::System::Registry::{RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ}`, and `windows::Win32::UI::Shell::ShellExecuteW` (`SW_SHOWNORMAL`).

- [ ] **Step 3: Typecheck Windows target and run Linux unit tests**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test && cargo check --lib --target x86_64-pc-windows-gnu`
*(Temporarily wire `#[cfg(windows)] pub mod win;` in `src/lib.rs` or check via binary once `src/main.rs` exists; here check `src/win/mod.rs` exported under `#[cfg(windows)] pub mod win;` in `src/lib.rs`.)*
Expected: 0 warnings, 0 errors on both `cargo test` and `cargo check --target x86_64-pc-windows-gnu`.

- [ ] **Step 4: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- src/lib.rs src/win/mod.rs src/win/system.rs
git commit -m "feat(win): add single-instance guard, registry autostart, theme detection, and Ear Web launcher"
```

---

### Task 6: Windows Native Bluetooth RFCOMM Worker (`src/win/bluetooth.rs`)

**Files:**
- Create: `src/win/bluetooth.rs`
- Modify: `src/win/mod.rs`

**Interfaces:**
- Consumes: `crate::protocol::*`, `crate::device_filter::*`, `crate::state::{AppState, ConnectionState}`, `crate::win::system::save_case_cache`
- Produces (`src/win/bluetooth.rs`):
  - `pub enum WorkerCmd { SetAnc(AncMode), PauseForWeb(std::sync::mpsc::SyncSender<()>), Resume, Shutdown }`
  - `pub struct BluetoothWorker` with:
    - `pub fn spawn(state: Arc<Mutex<AppState>>, notify_ui: Box<dyn Fn() + Send + Sync>) -> Self`
    - `pub fn send_cmd(&self, cmd: WorkerCmd)`
    - `pub fn pause_and_wait(&self)` (sends `WorkerCmd::PauseForWeb(tx)` and blocks up to 2s on `rx` so the RFCOMM socket is guaranteed closed before `open_ear_web()` runs)

- [ ] **Step 1: Implement `src/win/bluetooth.rs` and expose `pub mod bluetooth;` in `src/win/mod.rs`**

Implementation structure:
- `init_winsock()`: calls `WSAStartup(0x0202, &mut WSADATA)` once.
- `find_paired_devices() -> Vec<PairedDevice>`: enumerates Bluetooth devices via `BluetoothFindFirstDevice` / `BluetoothFindNextDevice` / `BluetoothFindDeviceClose` (`fReturnRemembered`, `fReturnConnected`, `fReturnAuthenticated`), extracting `szName`, `Address.Anonymous.ullLong`, and `fConnected.as_bool()`.
- `is_device_connected(mac_u64: u64) -> bool`: queries `BluetoothGetDeviceInfo`.
- `RfcommLink(SOCKET)` with:
  - `open(mac_u64: u64) -> Option<Self>`: opens `socket(AF_BTH as i32, SOCK_STREAM, BTHPROTO_RFCOMM as i32)`, connects to `SOCKADDR_BTH { addressFamily: AF_BTH, btAddr: mac_u64, serviceClassId: GUID::from_u128(NOTHING_SERVICE_UUID), port: 0 }`, sets `SO_RCVTIMEO = 1000` ms so the worker thread wakes periodically to check commands and the 180s fallback battery timer without busy-spinning.
  - `send_bytes(&self, data: &[u8]) -> bool`
  - `recv_chunk(&self, buf: &mut [u8]) -> RecvResult` (`Data(usize)`, `Timeout` on `WSAETIMEDOUT`, `Closed` on `0` or other error)
  - `close(&self)` (`closesocket`, idempotent via `AtomicBool` or taking ownership)
- Worker loop:
  - Holds `Option<RfcommLink>`, `StreamParser`, `op_id: u8`, `last_battery_query: Instant`.
  - On `WorkerCmd::PauseForWeb(ack)`: drops/closes `RfcommLink`, updates `state.pause_for_web()`, calls `notify_ui()`, sends `ack.send(())` — guaranteeing the RFCOMM socket is closed before the caller opens `earweb.bttl.xyz`. While `state.connection() == PausedForWeb`, blocks cleanly on `cmd_rx.recv()` (0% CPU, zero Bluetooth calls) until `Resume` or `Shutdown`.
  - While unpaused & disconnected: every 3s calls `select_best_device(&find_paired_devices())`; if a device is present and `connected == true`, transitions to `Connecting`, opens `RfcommLink`, sends `CMD_GET_BATTERY` and `CMD_GET_ANC`, transitions to `Connected`, and calls `notify_ui()`.
  - While connected: loops `recv_chunk` (1s timeout), feeds `StreamParser`, handles `CMD_RSP_BATTERY | CMD_PUSH_BATTERY` (persisting `CaseCache` via `save_case_cache` when returned) and `CMD_RSP_ANC | CMD_PUSH_ANC`, handles any pending `WorkerCmd` (`SetAnc` sends `build_anc_set` + `CMD_GET_ANC`), and every 180s sends one `CMD_GET_BATTERY` fallback ping. On `RecvResult::Closed`, drops `RfcommLink`, checks `is_device_connected`, sets `Disconnected`, and notifies UI.

- [ ] **Step 2: Typecheck Windows target and run unit tests**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test && cargo check --lib --target x86_64-pc-windows-gnu`
Expected: 0 errors, 0 warnings.

- [ ] **Step 3: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- src/win/mod.rs src/win/bluetooth.rs
git commit -m "feat(win): add native Winsock AF_BTH RFCOMM worker with clean Ear Web pause"
```

---

### Task 7: Windows System Tray UI & Application Entrypoint (`src/win/tray.rs`, `src/main.rs`)

**Files:**
- Create: `src/win/tray.rs`
- Modify: `src/win/mod.rs`
- Create: `src/main.rs`

**Interfaces:**
- Consumes: `crate::icon::*`, `crate::state::*`, `crate::win::bluetooth::*`, `crate::win::system::*`
- Produces:
  - `src/win/tray.rs`: `pub fn run_tray_app()`
  - `src/main.rs`: `#![cfg_attr(windows, windows_subsystem = "windows")]` entrypoint invoking `nothing_tray::win::tray::run_tray_app()` on Windows.

- [ ] **Step 1: Implement `src/win/tray.rs` and expose `pub mod tray;` in `src/win/mod.rs`**

Implementation details:
- Register window class `"NothingTrayHiddenWindow"` and create hidden message window (`CreateWindowExW` — regular hidden top-level window, NOT `HWND_MESSAGE`, because `HWND_MESSAGE` windows do **not** receive broadcast messages like `TaskbarCreated` or `WM_SETTINGCHANGE`!).
- Register `WM_TASKBARCREATED = RegisterWindowMessageW(w!("TaskbarCreated"))`, `WM_TRAY = WM_APP + 1`, `WM_STATE_CHANGED = WM_APP + 2`.
- `create_hicon_from_bgra(bgra: &[u8]) -> Result<HICON>`: creates 32×32 top-down 32bpp `CreateDIBSection` (`biHeight = -32`), copies `bgra` bytes, creates 32×32 1bpp mask bitmap (`CreateBitmap(32, 32, 1, 1, None)`), calls `CreateIconIndirect`, and immediately calls `DeleteObject` on both `HBITMAP`s so only the returned `HICON` remains.
- Maintain `current_icon: Option<HICON>` in window state: on every `refresh_tray_icon()`, build the new `HICON`, update `NOTIFYICONDATAW` (`NIF_ICON | NIF_TIP | NIF_MESSAGE`) via `Shell_NotifyIconW(NIM_MODIFY, ...)`, then `DestroyIcon(old_icon)` — zero GDI handle leaks.
- On `WM_TASKBARCREATED`: re-add the tray icon via `Shell_NotifyIconW(NIM_ADD, ...)`.
- On `WM_SETTINGCHANGE`: re-read `detect_taskbar_theme()` and call `refresh_tray_icon()`.
- On `WM_TRAY` with `WM_LBUTTONUP` or `WM_RBUTTONUP`: build `MenuModel` from `AppState::build_menu(now_secs)`, materialize Win32 `HMENU` via `CreatePopupMenu` / `AppendMenuW` (mapping each clickable entry to a `u32` ID -> `MenuAction` vector; radio items use `MF_CHECKED | MFT_RADIOCHECK` via `CheckMenuRadioItem` or `InsertMenuItemW`), call `SetForegroundWindow(hwnd)` + `TrackPopupMenuEx(hmenu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, hwnd, None)` + `PostMessageW(hwnd, WM_NULL, ...)` + `DestroyMenu(hmenu)`, and dispatch the chosen `MenuAction`:
  - `SetAnc(m)` → `worker.send_cmd(WorkerCmd::SetAnc(m))`
  - `OpenEarWeb` → `worker.pause_and_wait()` then `open_ear_web()`
  - `ResumeConnection` → `worker.send_cmd(WorkerCmd::Resume)`
  - `ToggleAutostart` → toggle via `set_autostart(!cur)`, update `AppState`
  - `Quit` → `worker.send_cmd(WorkerCmd::Shutdown)`, `Shell_NotifyIconW(NIM_DELETE, ...)`, `DestroyIcon`, `PostQuitMessage(0)`
- On `WM_STATE_CHANGED`: call `refresh_tray_icon()`.

- [ ] **Step 2: Implement `src/main.rs`**

On `#[cfg(windows)]`: `#![windows_subsystem = "windows"]`, acquire `acquire_single_instance()` (exit silently if already running), then call `nothing_tray::win::tray::run_tray_app()`.
On `#[cfg(not(windows))]`: print a one-line message explaining Nothing Tray is a Windows system-tray binary and unit tests run via `cargo test`.

- [ ] **Step 3: Typecheck full binary for Windows and run unit tests on Linux**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test && cargo check --target x86_64-pc-windows-gnu`
Expected: All unit tests PASS, and full Windows binary compiles cleanly through `rustc` with 0 errors and 0 warnings.

- [ ] **Step 4: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- src/win/mod.rs src/win/tray.rs src/main.rs
git commit -m "feat(win): add native Win32 system tray UI, dynamic HICON, and menu dispatch"
```

---

### Task 8: Windows MSVC GitHub Actions Workflow & README

**Files:**
- Create: `.github/workflows/build-windows.yml`
- Create: `README.md`

**Interfaces:**
- Consumes: `Cargo.toml`, `src/**`
- Produces: reproducible `windows-latest` MSVC build producing `nothing-tray.exe` artifact + end-user README.

- [ ] **Step 1: Create `.github/workflows/build-windows.yml`**

Workflow triggers on `push`, `pull_request`, and `workflow_dispatch`:
- Job `build` on `windows-latest`:
  - `actions/checkout@v4`
  - `dtolnay/rust-toolchain@stable`
  - `cargo test --verbose`
  - `cargo build --release --locked` (or `cargo build --release` before lockfile is committed; commit `Cargo.lock` or use `cargo build --release`)
  - Upload `target/release/nothing-tray.exe` via `actions/upload-artifact@v4` as `nothing-tray-windows-x64`.

- [ ] **Step 2: Create `README.md`**

Concise README covering:
- What it does (L/R/Case battery tray icon, ANC toggle, one-click disconnect + handoff to `https://earweb.bttl.xyz/`).
- Usage on Windows (pair & connect earbuds in Windows Settings, run `nothing-tray.exe`, SmartScreen note for unsigned indie builds, click tray icon for menu & Ear Web handoff).
- Privacy & architecture note (zero network code, zero WebView2, single `windows` crate).
- Building locally (`cargo build --release` on Windows, `cargo test` on Linux/Windows).
- Protocol attributions linking to `radiance-project/ear-web` and `noiab3d/nothing-windows-ui`.

- [ ] **Step 3: Run full verification**

Run: `cd /home/eyas/Projects/nothing-tray && cargo test --verbose && cargo check --target x86_64-pc-windows-gnu && git status`
Expected: All tests pass, Windows target typechecks cleanly with 0 warnings, working tree clean after commit.

- [ ] **Step 4: Commit**

```bash
cd /home/eyas/Projects/nothing-tray
git add -- .github/workflows/build-windows.yml README.md
git commit -m "chore: add Windows MSVC GitHub Actions build workflow and README"
```
