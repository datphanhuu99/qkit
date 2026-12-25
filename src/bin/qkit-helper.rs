//! qkit-helper: chạy root qua systemd, nhận lệnh whitelist qua Unix socket.
//! Người gọi được kiểm bằng SO_PEERCRED: chỉ root hoặc uid ghi trong /etc/qkit/helper.conf
//! (dòng `allowed_uid=1000`, do installer tạo).
use qkit::{
    helper_proto::{CONFIG, MAX_LINE, Request, Response, SOCKET},
    hw::{self, Ctx},
};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{fs::PermissionsExt, net::UnixListener, net::UnixStream},
    },
    path::Path,
    sync::Arc,
    time::Duration,
};

fn allowed_uids(config: &str) -> Vec<u32> {
    let mut v = vec![0];
    if let Ok(text) = fs::read_to_string(config) {
        v.extend(
            text.lines()
                .filter_map(|l| l.trim().strip_prefix("allowed_uid="))
                .filter_map(|n| n.trim().parse::<u32>().ok()),
        );
    }
    v
}

fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: cred/len là bộ nhớ hợp lệ, đúng kích thước cho SO_PEERCRED.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut cred).cast(),
            &raw mut len,
        )
    };
    (rc == 0).then_some(cred.uid)
}

/// Tên người dùng từ uid (đọc /etc/passwd, không cần thư viện NSS).
fn user_name(uid: u32) -> Option<String> {
    fs::read_to_string("/etc/passwd").ok()?.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.get(2)?.parse::<u32>().ok()? == uid).then(|| f[0].to_string())
    })
}

fn serve(stream: UnixStream, config: &str, ctx: &Ctx) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    // Lệnh phần cứng (hotspot bật) có thể mất vài chục giây.
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let uid = peer_uid(&stream);
    let reply = if uid.is_none_or(|u| !allowed_uids(config).contains(&u)) {
        Response::Error("không được phép".into())
    } else {
        let mut line = String::new();
        match BufReader::new((&stream).take(MAX_LINE)).read_line(&mut line) {
            Ok(n) if n > 0 => match serde_json::from_str::<Request>(&line) {
                Ok(r) => {
                    let name = uid.and_then(user_name);
                    hw::execute(ctx, r, name.as_deref().zip(uid))
                },
                Err(_) => Response::Error("lệnh không hợp lệ".into()),
            },
            _ => Response::Error("không đọc được lệnh".into()),
        }
    };
    if let Ok(mut out) = serde_json::to_vec(&reply) {
        out.push(b'\n');
        let _ = (&stream).write_all(&out);
    }
}

fn main() -> std::io::Result<()> {
    // Cờ chỉ để thử nghiệm/cài đặt: --socket P --config P --dry-run --ec-file P
    let mut socket = SOCKET.to_string();
    let mut config = CONFIG.to_string();
    let mut ctx = Ctx::default();
    let mut reapply_once = false;
    let mut cleanup_once = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--socket" => socket = args.next().unwrap_or(socket),
            "--config" => config = args.next().unwrap_or(config),
            "--ec-file" => ctx.ec_file = args.next().unwrap_or_default().into(),
            "--dry-run" => ctx.dry_run = true,
            "--state-dir" => ctx.state_dir = args.next().unwrap_or_default().into(),
            "--run-dir" => ctx.run_dir = args.next().unwrap_or_default().into(),
            "--hotspot-cleanup" => cleanup_once = true,
            "--root" => ctx.root = args.next().unwrap_or_default().into(),
            // Khôi phục một lần rồi thoát (gọi từ systemd sau ngủ dậy).
            "--reapply" => reapply_once = true,
            _ => {}
        }
    }
    if cleanup_once {
        eprintln!("qkit-helper: {}", hw::hotspot_cleanup(&ctx));
        return Ok(());
    }
    if reapply_once {
        for line in hw::reapply(&ctx) {
            eprintln!("qkit-helper: {line}");
        }
        return Ok(());
    }
    let path = Path::new(&socket);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    // Quyền truy cập do SO_PEERCRED quyết định; socket mở để người dùng đã cài kết nối được.
    fs::set_permissions(path, fs::Permissions::from_mode(0o666))?;
    let ctx = Arc::new(ctx);
    let idle = ctx.clone();
    std::thread::spawn(move || hw::idle_watch(&idle));
    // Khôi phục mode/quạt/ngưỡng sạc sau khi boot (chờ module ec_sys và power-profiles-daemon lên).
    let boot = ctx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        for line in hw::reapply(&boot) {
            eprintln!("qkit-helper: {line}");
        }
    });
    for stream in listener.incoming().flatten() {
        let (config, ctx) = (config.clone(), ctx.clone());
        std::thread::spawn(move || serve(stream, &config, &ctx));
    }
    Ok(())
}
