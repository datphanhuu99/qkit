# QKit

QKit (Quick Kit) puts a Pomodoro timer and a screenshot editor in your Linux
system tray.

## Install on Ubuntu 22.04 or newer

Install from the QKit apt repository (updates arrive with `apt upgrade`):

```sh
sudo install -d -m 755 /etc/apt/keyrings
curl -fsSL https://datphanhuu99.github.io/qkit/apt/qkit-archive-keyring.gpg | sudo tee /etc/apt/keyrings/qkit.gpg >/dev/null
sudo tee /etc/apt/sources.list.d/qkit.sources >/dev/null <<'EOT'
Types: deb
URIs: https://datphanhuu99.github.io/qkit/apt
Suites: stable
Components: main
Architectures: amd64
Signed-By: /etc/apt/keyrings/qkit.gpg
EOT
sudo apt update && sudo apt install qkit
```

Or download the `.deb` from Releases and open it in the Ubuntu software installer.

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

## status.json

While running, QKit writes `$XDG_RUNTIME_DIR/qkit/status.json` (fallback
`/run/user/<uid>/qkit/status.json`, mode 0644, atomic rename) every ~2 s so
a normal user (for example over SSH) can read it. Missing values are `null`:

```json
{"v":1,"ts":1767225600,"cpu_temp":55,"gpu_temp":48,"cpu_rpm":2400,"gpu_rpm":2100,"power_mode":"balanced","battery":80,"cooler":false}
```

`power_mode` is `eco`, `balanced` or `performance`. No network port is opened.

## Development

Run locally with `cargo run` and run the tests with `cargo test --locked`.

Building needs a recent Rust toolchain (edition 2024). On older systems use
the builder container: `docker build -t qkit-builder -f scripts/Dockerfile.builder scripts`
once, then `scripts/dbuild.sh [cargo args]` (default: release build; also
`test --locked` and `clippy --locked -- -D warnings`). Build the package with
`scripts/dbuild.sh deb --locked --output output/`.

## Hardware features and the root helper

Fan profiles, Cooler Boost, the battery charge limit, performance modes, GPU
switching and the hotspot need root. They are handled by `qkit-helper`, a small
systemd service (`/usr/libexec/qkit/qkit-helper`) that accepts a fixed list of
commands on a Unix socket (`/run/qkit/helper.sock`). It checks the caller with
`SO_PEERCRED`: only root and the user ids listed in `/etc/qkit/helper.conf`
(`allowed_uid=1000`) may talk to it.

- The `.deb` sets this up for the user who ran `sudo apt install` (or the first
  regular user), enables the service, and enables the `ec_sys` module only on
  MSI laptops. To allow another user, add an `allowed_uid=N` line and run
  `sudo systemctl restart qkit-helper`. `apt purge qkit` removes
  `/etc/qkit` and `/var/lib/qkit`.
- From source: `make install-helper` (or `sudo python3 scripts/install-helper.py install`),
  remove with `make uninstall-helper`.
- Fan, Cooler Boost and charge-limit controls are specific to MSI laptops.
  On other machines (and without an NVIDIA GPU) the Fan and Battery pages, the
  fan tray icon and the GPU section are hidden, and the helper refuses EC
  commands with "Not supported on this device". Set `QKIT_HW_ROOT` to a fake
  directory tree to test this detection.
- Tray icons: edit `~/.config/qkit/tray.json` (`thermal`, `power`, `launcher`
  = true/false) and restart QKit.
