//! Chạy lệnh/ghi file có chế độ dry-run: chỉ ghi lại việc SẼ làm, không đụng máy.
//! `root` cho phép trỏ /sys, /proc sang cây giả khi test.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub struct Runner {
    pub dry_run: bool,
    pub root: PathBuf,
    /// Các việc đã (hoặc sẽ, nếu dry-run) làm — dùng cho test và để trả lời người dùng.
    pub log: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn shell_quote(v: &str) -> String {
    if !v.is_empty()
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@%_+=:,./-".contains(c))
    {
        v.to_string()
    } else {
        format!("'{}'", v.replace('\'', "'\"'\"'"))
    }
}

impl Runner {
    pub fn new(dry_run: bool) -> Self {
        Self::with_root(dry_run, "/")
    }
    pub fn with_root(dry_run: bool, root: impl Into<PathBuf>) -> Self {
        Self {
            dry_run,
            root: root.into(),
            log: vec![],
            warnings: vec![],
        }
    }
    /// Đường dẫn tuyệt đối đặt dưới `root`.
    pub fn path(&self, abs: &str) -> PathBuf {
        self.root.join(abs.trim_start_matches('/'))
    }
    pub fn read(&self, abs: &str) -> Option<String> {
        fs::read_to_string(self.path(abs))
            .ok()
            .map(|s| s.trim().to_string())
    }
    pub fn exists(&self, abs: &str) -> bool {
        self.path(abs).exists()
    }
    /// Có lệnh `prog` trong PATH (+ sbin, vì helper chạy từ systemd) không.
    pub fn which(&self, prog: &str) -> bool {
        let path = std::env::var("PATH").unwrap_or_default();
        path.split(':')
            .chain(["/usr/sbin", "/sbin", "/usr/bin", "/bin"])
            .any(|d| Path::new(d).join(prog).is_file())
    }
    pub fn warn(&mut self, m: impl Into<String>) {
        self.warnings.push(m.into());
    }

    /// Lệnh làm thay đổi máy: dry-run chỉ ghi log. `check`: lỗi nếu mã thoát khác 0.
    pub fn run(&mut self, args: &[&str], check: bool) -> Result<String, String> {
        self.log.push(
            args.iter()
                .map(|a| shell_quote(a))
                .collect::<Vec<_>>()
                .join(" "),
        );
        if self.dry_run {
            return Ok(String::new());
        }
        exec(args, check, Duration::from_secs(30))
    }
    /// Như `run` nhưng chờ lâu hơn (prime-select chạy update-initramfs, có thể mất vài phút).
    pub fn run_slow(&mut self, args: &[&str], check: bool, timeout: Duration) -> Result<String, String> {
        self.log.push(
            args.iter()
                .map(|a| shell_quote(a))
                .collect::<Vec<_>>()
                .join(" "),
        );
        if self.dry_run {
            return Ok(String::new());
        }
        exec(args, check, timeout)
    }
    /// Lệnh tự chạy nền (hostapd -B, dnsmasq): không giữ pipe, chỉ chờ lệnh khởi động xong.
    pub fn daemon(&mut self, args: &[&str]) -> Result<(), String> {
        self.log.push(
            args.iter()
                .map(|a| shell_quote(a))
                .collect::<Vec<_>>()
                .join(" "),
        );
        if self.dry_run {
            return Ok(());
        }
        let (prog, rest) = args.split_first().ok_or("lệnh rỗng")?;
        let status = Command::new(prog)
            .args(rest)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("không chạy được {prog}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{prog} khởi động lỗi ({status})"))
        }
    }
    /// Lệnh chỉ đọc: luôn chạy thật trừ dry-run (khi đó trả về `canned`).
    pub fn query(&self, args: &[&str], canned: &str) -> Result<String, String> {
        if self.dry_run {
            return Ok(canned.to_string());
        }
        exec(args, false, Duration::from_secs(5))
    }
    /// Ghi một giá trị vào file sysfs.
    pub fn write(&mut self, abs: &str, value: &str) -> Result<(), String> {
        self.log.push(format!("write {} {abs}", shell_quote(value)));
        if self.dry_run {
            return Ok(());
        }
        fs::write(self.path(abs), format!("{value}\n")).map_err(|e| format!("không ghi được {abs}: {e}"))
    }
    /// Gửi SIGTERM nếu tiến trình đúng tên (tránh giết nhầm PID tái sử dụng).
    pub fn stop_pid(&mut self, pid: Option<u32>, name: &str) {
        let Some(pid) = pid.filter(|p| *p > 1) else {
            return;
        };
        if self.dry_run {
            self.log.push(format!("kill {pid} # {name}"));
        } else if comm(pid).as_deref() == Some(name) {
            self.log.push(format!("kill {pid} # {name}"));
            // SAFETY: kill chỉ gửi tín hiệu tới PID đã kiểm tên.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }
}

pub fn comm(pid: u32) -> Option<String> {
    fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim().to_string())
}

fn exec(args: &[&str], check: bool, timeout: Duration) -> Result<String, String> {
    use std::io::Read;
    let (prog, rest) = args.split_first().ok_or("lệnh rỗng")?;
    let mut child = Command::new(prog)
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("không chạy được {prog}: {e}"))?;
    // Đọc song song để lệnh in nhiều (iptables-save) không kẹt vì đầy pipe.
    let mut out = child.stdout.take().ok_or("không có stdout")?;
    let mut err = child.stderr.take().ok_or("không có stderr")?;
    let t_out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.read_to_string(&mut s);
        s
    });
    let t_err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = err.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{prog}: quá thời gian"));
            }
        }
    };
    let (stdout, stderr) = (t_out.join().unwrap_or_default(), t_err.join().unwrap_or_default());
    if check && !status.success() {
        let detail = [stderr.trim(), stdout.trim()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or("lệnh lỗi");
        return Err(format!("{}: {detail}", args.join(" ")));
    }
    Ok(stdout)
}

pub fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
