//! Tiến trình phát không cửa sổ: mpv (ưu tiên, chỉnh âm lượng/tắt tiếng qua IPC) hoặc ffplay.
//! Tạm dừng = SIGSTOP/SIGCONT nhóm tiến trình (cùng cách cho cả hai). Thả đối tượng = dừng phát.
use crate::tr;
use std::{
    io::Write,
    os::unix::{net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Mpv,
    Ffplay,
}
impl Backend {
    pub fn program(self) -> &'static str {
        match self {
            Self::Mpv => "mpv",
            Self::Ffplay => "ffplay",
        }
    }
}
pub fn no_player() -> &'static str {
    tr!("mpv or ffplay is needed to play music: sudo apt install mpv")
}

pub fn detect() -> Option<(Backend, PathBuf)> {
    [Backend::Mpv, Backend::Ffplay]
        .into_iter()
        .find_map(|b| super::youtube::find_in_path(b.program()).map(|p| (b, p)))
}

/// Đối số cho tiến trình phát. `url`: link phát (mpv tự gọi yt-dlp cho YouTube; ffplay cần link đã resolve).
pub fn args(
    backend: Backend,
    url: &str,
    volume: u32,
    muted: bool,
    ytdlp: Option<&Path>,
    ipc: Option<&Path>,
) -> Vec<String> {
    let volume = if muted { 0 } else { volume.min(100) };
    match backend {
        Backend::Mpv => {
            let mut a = vec![
                "--no-video".to_string(),
                "--no-terminal".into(),
                "--really-quiet".into(),
                format!("--volume={}", volume),
                format!("--mute={}", if muted { "yes" } else { "no" }),
                "--ytdl-format=bestaudio/best".into(),
            ];
            if let Some(p) = ipc {
                a.push(format!("--input-ipc-server={}", p.display()));
            }
            if let Some(y) = ytdlp {
                a.push(format!("--script-opts=ytdl_hook-ytdl_path={}", y.display()));
            }
            a.extend(["--".to_string(), url.to_string()]);
            a
        }
        Backend::Ffplay => ["-nodisp", "-autoexit", "-loglevel", "quiet", "-volume", &volume.to_string(), url]
            .map(String::from)
            .into(),
    }
}

pub struct Player {
    child: Child,
    pub backend: Backend,
    ipc: Option<PathBuf>,
    started: Instant,
    paused: bool,
}

impl Player {
    pub fn spawn(
        program: &Path,
        backend: Backend,
        url: &str,
        volume: u32,
        muted: bool,
        ytdlp: Option<&Path>,
        ipc: Option<PathBuf>,
    ) -> Result<Self, String> {
        let ipc = ipc.filter(|_| backend == Backend::Mpv);
        if let Some(p) = &ipc {
            let _ = std::fs::remove_file(p);
        }
        let mut cmd = Command::new(program);
        cmd.args(args(backend, url, volume, muted, ytdlp, ipc.as_deref()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        // QKit tắt đường GL cho chính nó; trình phát/trình duyệt con không cần bị ảnh hưởng.
        for key in ["__EGL_VENDOR_LIBRARY_FILENAMES", "LIBGL_DRIVERS_PATH"] {
            if std::env::var_os(key).is_some_and(|v| v == "/dev/null") {
                cmd.env_remove(key);
            }
        }
        cmd.env_remove("GSK_RENDERER").env_remove("LIBGL_DEBUG");
        // QKit bị kill đột ngột thì trình phát cũng dừng, khỏi để nhạc chạy mồ côi.
        // SAFETY: chỉ gọi prctl (async-signal-safe) giữa fork và exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = cmd
            .spawn()
            .map_err(|e| tr!("cannot run {}: {}", backend.program(), e))?;
        Ok(Self {
            child,
            backend,
            ipc,
            started: Instant::now(),
            paused: false,
        })
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    fn signal(&self, sig: i32) {
        // SAFETY: gửi tín hiệu tới nhóm tiến trình do chính mình tạo (pgid = pid).
        unsafe { libc::kill(-(self.child.id() as i32), sig) };
    }
    pub fn pause(&mut self, on: bool) {
        if on != self.paused {
            self.signal(if on { libc::SIGSTOP } else { libc::SIGCONT });
            self.paused = on;
        }
    }
    /// Đổi âm lượng/tắt tiếng đang phát. `Ok(false)`: backend không hỗ trợ (ffplay) -> cần phát lại.
    pub fn set_volume(&self, volume: u32, muted: bool) -> Result<bool, String> {
        let Some(path) = &self.ipc else {
            return Ok(false);
        };
        let mut s = None;
        // mpv tạo socket hơi trễ sau khi chạy.
        for _ in 0..10 {
            if let Ok(c) = UnixStream::connect(path) {
                s = Some(c);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut s = s.ok_or(tr!("cannot connect to mpv IPC"))?;
        for cmd in [
            format!(r#"{{"command":["set_property","volume",{}]}}"#, volume.min(100)),
            format!(r#"{{"command":["set_property","mute",{muted}]}}"#),
        ] {
            writeln!(s, "{cmd}").map_err(|e| e.to_string())?;
        }
        Ok(true)
    }
    /// Đã thoát chưa: (trạng thái, đã phát bao lâu).
    pub fn try_exit(&mut self) -> Option<(ExitStatus, Duration)> {
        self.child
            .try_wait()
            .ok()
            .flatten()
            .map(|s| (s, self.started.elapsed()))
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        if self.paused {
            self.signal(libc::SIGCONT);
        }
        self.signal(libc::SIGTERM);
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(p) = &self.ipc {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, os::unix::fs::PermissionsExt, os::unix::net::UnixListener};

    #[test]
    fn mpv_and_ffplay_arguments() {
        let a = args(Backend::Mpv, "U", 70, false, Some(Path::new("/b/yt-dlp")), Some(Path::new("/s")));
        assert!(a.contains(&"--no-video".into()) && a.contains(&"--volume=70".into()));
        assert!(a.contains(&"--input-ipc-server=/s".into()));
        assert!(a.contains(&"--script-opts=ytdl_hook-ytdl_path=/b/yt-dlp".into()));
        assert_eq!(a[a.len() - 2..], ["--", "U"], "URL sau `--` để không bị hiểu thành cờ");
        let a = args(Backend::Mpv, "U", 70, true, None, None);
        assert!(a.contains(&"--volume=0".into()) && a.contains(&"--mute=yes".into()));
        let f = args(Backend::Ffplay, "U", 150, false, None, None);
        assert_eq!(f, ["-nodisp", "-autoexit", "-loglevel", "quiet", "-volume", "100", "U"]);
    }

    fn fake_player(dir: &Path, body: &str) -> PathBuf {
        let p = dir.join("fake");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }
    fn state_of(pid: u32) -> char {
        let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        s.rsplit(')').next().unwrap().trim().chars().next().unwrap()
    }

    #[test]
    fn pause_resume_and_stop_on_drop() {
        let d = tempfile::tempdir().unwrap();
        let prog = fake_player(d.path(), "exec sleep 30");
        let mut p = Player::spawn(&prog, Backend::Ffplay, "x", 50, false, None, None).unwrap();
        let pid = p.child.id();
        p.pause(true);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(state_of(pid), 'T', "SIGSTOP");
        assert!(p.paused() && p.try_exit().is_none());
        p.pause(false);
        std::thread::sleep(Duration::from_millis(150));
        assert_ne!(state_of(pid), 'T');
        drop(p);
        assert!(!Path::new(&format!("/proc/{pid}")).exists(), "dừng tiến trình khi thả");
    }
    #[test]
    fn reports_exit_and_play_time() {
        let d = tempfile::tempdir().unwrap();
        let prog = fake_player(d.path(), "exit 0");
        let mut p = Player::spawn(&prog, Backend::Ffplay, "x", 50, false, None, None).unwrap();
        let mut got = None;
        for _ in 0..50 {
            got = p.try_exit();
            if got.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(got.unwrap().0.success());
    }
    #[test]
    fn mpv_volume_goes_over_ipc_and_ffplay_asks_for_restart() {
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("ipc");
        let prog = fake_player(d.path(), "exec sleep 30");
        let p = Player::spawn(&prog, Backend::Mpv, "x", 50, false, None, Some(sock.clone())).unwrap();
        // Máy chủ giả đóng vai mpv (spawn đã xoá file socket cũ).
        let listener = UnixListener::bind(&sock).unwrap();
        let t = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let mut buf = String::new();
            let mut tmp = [0u8; 256];
            while buf.lines().count() < 2 {
                let n = c.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.push_str(&String::from_utf8_lossy(&tmp[..n]));
            }
            buf
        });
        assert_eq!(p.set_volume(35, true), Ok(true));
        let got = t.join().unwrap();
        assert!(got.contains(r#"["set_property","volume",35]"#) && got.contains(r#"["set_property","mute",true]"#), "{got}");
        let f = Player::spawn(&prog, Backend::Ffplay, "x", 50, false, None, None).unwrap();
        assert_eq!(f.set_volume(10, false), Ok(false));
    }
}
