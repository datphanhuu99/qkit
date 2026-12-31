# QKit — hướng dẫn agent

Rust + GTK4, tray (ksni, feature `ayatana` để hiện chữ cạnh icon).

## Bản đồ
- `src/app/` cửa sổ GTK (`fallback.rs` = cửa sổ sidebar, `pages/` mỗi trang, `monitor.rs` vòng đo, `theme.css` token dark), `src/tray/` icon tray (`badge.rs` Hub icon + cuộn/nhấp giữa, `src/app/quick.rs` bước cuộn debounce, `config.rs` `~/.config/qkit/tray.json`)
- `src/sys.rs` đo /proc,/sys + cảnh báo nhiệt (lib, có test); `src/hw/` logic phần cứng của helper (`ec.rs` offset EC + chặn đường cong nguy hiểm, `power.rs`, `runner.rs` dry-run, `state.rs`); `hotspot.rs` (port wifi-hotspot); `src/fan.rs`, `src/hotspot_store.rs` profile của người dùng (JSON); `src/music/` (playlist, player mpv/ffplay, yt-dlp+SHA256, library), `src/app/music.rs` + `mpris.rs`; `src/app/shortcuts.rs` phím tắt (gsettings custom-keybindings -> `qkit --action <tên>`)
- `src/status.rs`: ghi `$XDG_RUNTIME_DIR/qkit/status.json` (định dạng trong README), gọi từ `monitor::tick`
- `src/bin/qkit-helper.rs` + `src/helper_proto.rs`: helper root, socket `/run/qkit/helper.sock`, lệnh whitelist, SO_PEERCRED
- `scripts/install.py` cài app user; `make install-helper` / `make uninstall-helper` cài/gỡ helper (sudo)

Cargo máy (1.75) không build được edition 2024 → dùng container `scripts/dbuild.sh` (lần đầu: `docker build -t qkit-builder -f scripts/Dockerfile.builder scripts`).
- `src/i18n/`: giao diện mặc định tiếng Anh; chữ nguồn tiếng Anh là khoá, bảng `vi.rs` dịch sang tiếng Việt (`tr!("text")`, `tr!("a {} b", x)`). Mọi chữ hiển thị mới phải bọc `tr!` + thêm dòng vào `vi.rs`. Ngôn ngữ lưu ở `~/.config/qkit/language`, đọc lúc khởi động (đổi cần khởi động lại). Chữ trả về từ helper root (`hw/`) luôn tiếng Anh.

## Build
```
scripts/dbuild.sh build --release --locked
```

## Test
```
scripts/dbuild.sh test --locked
scripts/dbuild.sh clippy --locked --all-targets -- -D warnings
```

## Thử GUI + helper không cần root
`qkit-helper --socket /tmp/qk.sock --config conf --dry-run --ec-file FILE256B --state-dir D --run-dir D` (conf: `allowed_uid=UID`), rồi chạy
`QKIT_HELPER_SOCKET=/tmp/qk.sock XDG_CONFIG_HOME=/tmp/cfg DISPLAY=:1 target/release/qkit`. `pkill -f` trong lệnh bash tự giết shell: dùng `kill $(pgrep -x ...)`.
`main.rs` tắt đường GL (GSK_RENDERER=cairo, EGL/Mesa trỏ /dev/null): RSS idle ~40 MB thay vì ~114 MB; tiến trình con (trình duyệt) phải bỏ các biến này.
Thử GUI cô lập (XDG_CONFIG_HOME khác) mà để QKit ghi gsettings thì phải `ln -s ~/.config/dconf $XDG_CONFIG_HOME/dconf`, nếu không GNOME đọc danh sách rỗng và ghi đè phím tắt của người dùng.
