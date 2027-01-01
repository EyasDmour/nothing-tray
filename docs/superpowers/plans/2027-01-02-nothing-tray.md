# Nothing Tray: plan

Revised 2027-01-02. Spec: `docs/superpowers/specs/2027-01-02-nothing-tray-design.md`

## Structure

| File | Responsibility |
|---|---|
| `src/protocol.rs` | Battery request, frame parser, battery payload |
| `src/device_filter.rs` | Recognise and choose a headset |
| `src/state.rs` | What the tray shows, pause states, case reading, retry delays |
| `src/icon.rs` | Draw the icon at a given pixel size |
| `src/win/bluetooth.rs` | Paired device list and the RFCOMM socket |
| `src/win/worker.rs` | Background thread that owns the connection |
| `src/win/system.rs` | Registry, browser, single instance, cache file |
| `src/win/tray.rs` | Icon, menu and message loop |
| `src/bin/nothing-tray-probe.rs` | Logs a connection check on a real PC |

The worker sends events to the UI thread, which owns all state, so there are no locks.

## Steps

- [x] Protocol, device filter, state and icon, test first
- [x] Icon contact sheet reviewed at 16 to 48 px on both taskbar colours (`cargo run --example icon_sheet`)
- [x] Windows layer and probe
- [x] GitHub Actions: lint, test, build, start-up check, prerelease on `v*` tags
- [ ] Probe log from a real PC; add its frames to the protocol tests
- [ ] Real-device checklist

## Real-device checklist

- [ ] The levels match the Nothing X app
- [ ] Case level updates with a bud docked, then shows its age after the lid closes
- [ ] Ear Web can connect straight after "Open Ear Web"
- [ ] "Resume battery updates" reconnects
- [ ] Recovers after the earbuds disconnect and after the PC sleeps
- [ ] Shows the "another app" message while Ear Web holds the connection
- [ ] The icon returns after restarting Explorer
- [ ] The icon follows a light/dark change and a scaling change
- [ ] Start with Windows works after signing out and in
- [ ] GDI objects in Task Manager stay flat over a day
