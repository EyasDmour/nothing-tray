# Nothing Tray: design

Windows 10 and 11, x64. Revised 2027-01-02 after review; the original is in git history.

## Purpose

Show the Left, Right and Case battery of Nothing and CMF earbuds in the Windows tray. Every other setting, including ANC, belongs to [Ear Web](https://earweb.bttl.xyz/), which the app opens after letting go of the earbuds.

The app is read-only: the only thing it ever sends to the earbuds is a battery request.

## Not included

ANC, EQ, gestures, any other earbud setting, a per-model database, custom windows, and non-Windows interfaces.

## Behaviour

**Icon.** The lowest bud percentage, or the single battery of headphones and neckbands. Red at 20% and below, with a green dot while charging. `||` while paused and `--` without a reading. Drawn at the exact tray size for the current scaling, white or near-black to suit the taskbar. Cells separate into a dot matrix once they are at least 4 px wide.

**Menu**, on left click, right click or keyboard selection:

```text
Nothing Ear (a)
Left 85%, Right 80% charging, Case 60% (5m ago)
-----------------------------------------------
Open Ear Web (pauses battery updates)      or: Resume battery updates
Start with Windows
Quit
```

The tooltip shows the first two lines. The case only reports while it holds a bud, so its last level is kept with its age, per headset.

**Ear Web handoff.** The browser opens only after the worker reports its socket closed. Nothing touches Bluetooth until the user resumes.

**Connection problems.** "Connected" means a battery reading has arrived. If Windows is connected to the earbuds but their data channel fails three times, the status says another app may be using them. Retries back off from 3 to 60 seconds.

## Constraints

- Rust with one dependency, `windows` 0.61, on Windows only. The protocol, state and icon code is plain `std` and is tested on Linux.
- No internet access. The Ear Web address is passed to the default browser.
- One file on disk, `%LOCALAPPDATA%\nothing-tray\case.txt`, plus the optional `HKCU` Run entry.
- C runtime linked statically, so the exe needs no redistributable.
- No socket receive timeouts. Microsoft documents a socket as unusable after `SO_RCVTIMEO` expires, so the worker waits on a socket event and a command event instead.

## Protocol

RFCOMM service `aeac4a03-dff5-498f-843a-34487cf133eb`; Windows resolves the channel.

Frame: `55 | control | 01 | command u16 LE | length u16 LE | op id | payload | CRC-16/MODBUS LE`. The CRC is present when control bit `0x20` is set.

Battery: request `C007`, reply `4007`, push `E001`. The payload is a count followed by `part, value` pairs. Parts are `02` left, `03` right, `04` case, `06` single. Value bit 7 means charging and the rest is the level.

Sources: [ear-web](https://github.com/radiance-project/ear-web) and [nothing-windows-ui](https://github.com/noiab3d/nothing-windows-ui).
