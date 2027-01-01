# Nothing Tray

Shows the battery of Nothing and CMF earbuds in the Windows tray: left, right and case.

For everything else, including ANC and EQ, the menu opens [Ear Web](https://earweb.bttl.xyz/). Only one app can talk to the earbuds at a time, so Nothing Tray lets go of them first. Choose **Resume battery updates** when you're done.

## Use

1. Pair and connect the earbuds in Windows Bluetooth settings.
2. Run `nothing-tray.exe`. It isn't signed, so Windows may warn you: choose **More info**, then **Run anyway**.
3. Windows 11 hides new tray icons behind the **^** arrow. Drag the icon onto the taskbar to keep it visible.

The icon shows the lower of the two buds. It turns red at 20% and has a green dot while charging.

The case can only report its level while a bud is in it, so the menu shows the last level and its age the rest of the time.

## If it doesn't connect

Close Ear Web and Nothing Tray, then run `nothing-tray-probe.exe`. It writes `nothing-tray-probe.txt` next to itself, with the earbuds' name, connection results and battery messages. It doesn't record Bluetooth addresses or the names of other devices.

## Privacy

The app doesn't access the internet and only ever asks the earbuds for their battery level. It saves the last case level, with the earbuds' Bluetooth address, in `%LOCALAPPDATA%\nothing-tray`.

## Build

`cargo build --release` on Windows. `cargo test` also works on Linux.

## Credits

Protocol details come from [ear-web](https://github.com/radiance-project/ear-web) and [nothing-windows-ui](https://github.com/noiab3d/nothing-windows-ui). This project isn't affiliated with Nothing.
