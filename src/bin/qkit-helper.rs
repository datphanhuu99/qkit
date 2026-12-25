//! qkit-helper: chạy root qua systemd, nhận lệnh whitelist qua Unix socket.
//! Người gọi được kiểm bằng SO_PEERCRED: chỉ root hoặc uid ghi trong /etc/qkit/helper.conf
//! (dòng `allowed_uid=1000`, do installer tạo).
use qkit::helper_proto::{CONFIG, MAX_LINE, Request, Response, SOCKET, VERSION};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{fs::PermissionsExt, net::UnixListener, net::UnixStream},
    },
    path::Path,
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

fn execute(request: Request) -> Response {
    match request {
        Request::Ping => Response::Ok("pong".into()),
        Request::Version => Response::Ok(VERSION.into()),
        // Khung sẵn: phần cứng được nối ở QK-8..11.
        Request::PowerMode(_) | Request::Gpu(_) | Request::Hotspot(_) | Request::Ec(_) => {
            Response::Error("chưa hỗ trợ".into())
        }
    }
}

fn serve(stream: UnixStream, config: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let reply = if peer_uid(&stream).is_none_or(|uid| !allowed_uids(config).contains(&uid)) {
        Response::Error("không được phép".into())
    } else {
        let mut line = String::new();
        match BufReader::new((&stream).take(MAX_LINE)).read_line(&mut line) {
            Ok(n) if n > 0 => match serde_json::from_str::<Request>(&line) {
                Ok(r) => execute(r),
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
    // Chỉ để thử nghiệm: qkit-helper [--socket PATH] [--config PATH]
    let mut socket = SOCKET.to_string();
    let mut config = CONFIG.to_string();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--socket" => socket = args.next().unwrap_or(socket),
            "--config" => config = args.next().unwrap_or(config),
            _ => {}
        }
    }
    let path = Path::new(&socket);
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    // Quyền truy cập do SO_PEERCRED quyết định; socket mở để người dùng đã cài kết nối được.
    fs::set_permissions(path, fs::Permissions::from_mode(0o666))?;
    for stream in listener.incoming().flatten() {
        let config = config.clone();
        std::thread::spawn(move || serve(stream, &config));
    }
    Ok(())
}
