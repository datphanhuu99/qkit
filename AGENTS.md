# QKit — hướng dẫn agent

Rust + GTK4, tray (ksni, feature `ayatana` để hiện chữ cạnh icon). Plan + bài học: `/mnt/workspace/datphan/managerProject/projects/qkit.md`.

## Bản đồ
- `src/app/` cửa sổ GTK, `src/tray/` icon tray (`badge.rs` số liệu, `config.rs` `~/.config/qkit/tray.json`)
- `src/bin/qkit-helper.rs` + `src/helper_proto.rs`: helper root, socket `/run/qkit/helper.sock`, lệnh whitelist, SO_PEERCRED
- `scripts/install.py` cài app user; `make install-helper` / `make uninstall-helper` cài/gỡ helper (sudo)

Cargo máy (1.75) không build được edition 2024 → dùng container `scripts/dbuild.sh` (lần đầu: `docker build -t qkit-builder -f scripts/Dockerfile.builder scripts`).

## Build
```
scripts/dbuild.sh build --release --locked
```

## Test
```
scripts/dbuild.sh test --locked
scripts/dbuild.sh clippy --locked --all-targets -- -D warnings
```
