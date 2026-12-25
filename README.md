# QKit

QKit (Quick Kit) puts a Pomodoro timer and a screenshot editor in your Linux
system tray.

## Install on Ubuntu 22.04 or newer

If you have a QKit `.deb` package, open it in the Ubuntu software installer.

To install from source for your user account, install Rust with rustup, then
run these commands from the project folder.

```sh
sudo apt-get install build-essential pkg-config libgtk-4-dev python3
python3 scripts/install.py
```

Open **QKit** from the applications menu. On GNOME, enable the AppIndicator
extension to see the tray icon. If the tray is unavailable, QKit opens a
window instead.

## Pomodoro timer

QKit starts a 25-minute focus session when you open it. Breaks start
automatically and last 5 minutes, or 15 minutes after every fourth
completed session.

- Use the tray menu to pause, resume, take a break early, or reset the cycle.
- During a full-screen break, choose **Snooze 5m** to postpone it or press
  **Esc** to start a new focus session.
- Open **Settings** to change durations, full-screen reminders, or launch at
  login. Quitting clears timer progress but keeps your settings.

## Screenshots

Choose **Take screenshot…** from the tray menu or click the camera in the
QKit window. On GNOME, go to **Settings → Screenshot shortcut…** to set a
keyboard shortcut. On other desktops, bind a shortcut to `qkit --screenshot`.

Drag on the image to crop, draw, add arrows or boxes, cover details, or blur
an area. Hover over a tool to see its shortcut.

| Action | Shortcut |
| --- | --- |
| Copy | Ctrl+C |
| Save as PNG | Ctrl+S |
| Undo / Redo | Ctrl+Z / Ctrl+Y |
| Close without saving | Esc |

**Use Cover for sensitive information.** Blurred text can remain readable,
and your desktop may keep the original screenshot on disk.

### Capture an open GNOME menu

GNOME Shell can block ordinary custom shortcuts while a top-bar or tray
menu has focus. On GNOME Shell 45 or 46, install the updated QKit launcher
and app as described above, then install the optional extension from this
project folder.

```sh
mkdir -p output
gnome-extensions pack --force --out-dir=output data/qkit-capture@io.github.qkit
gnome-extensions install output/qkit-capture@io.github.qkit.shell-extension.zip
```

Log out and back in, then run `gnome-extensions enable qkit-capture@io.github.qkit`.
The extension automatically takes over your existing QKit screenshot shortcut.
You can set or change it in **Settings → Screenshot shortcut…**. Open a menu
and press the shortcut to capture it. Disabling the extension returns the
shortcut to GNOME Settings.

## Development

Run locally with `cargo run` and run the tests with `cargo test --locked`.

## Helper root và nhiều icon (QK-7)
- Build trong container (cargo máy cũ): `docker build -t qkit-builder -f scripts/Dockerfile.builder scripts` một lần, rồi `scripts/dbuild.sh` (mặc định build release; thêm `test --locked`, `clippy --locked -- -D warnings`).
- Helper root, cài một lần: `make install-helper` (hoặc `sudo python3 scripts/install-helper.py install`); gỡ: `make uninstall-helper`. Socket `/run/qkit/helper.sock`, chỉ uid trong `/etc/qkit/helper.conf` (SO_PEERCRED), chỉ nhận enum lệnh trong `src/helper_proto.rs`.
- Icon trên thanh trên: `~/.config/qkit/tray.json` (`thermal`, `power`, `launcher` = true/false), khởi động lại QKit. Chữ cạnh icon dùng `XAyatanaLabel` (ksni feature `ayatana`).
