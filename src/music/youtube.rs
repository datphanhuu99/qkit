//! YouTube qua yt-dlp. KHÔNG tự tải/cập nhật gì: chỉ khi người dùng bấm, và luôn kiểm SHA-256.
use crate::tr;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux";
pub const SUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const ASSET: &str = "yt-dlp_linux";
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(60);
/// Một playlist tối đa chừng này bài cho nhẹ.
pub const PLAYLIST_LIMIT: u32 = 200;
pub fn needs_ytdlp() -> &'static str {
    tr!("yt-dlp is needed to play YouTube: click \"Download yt-dlp\" on the Music page")
}

pub fn host_of(url: &str) -> String {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    host.split(':').next().unwrap_or("").to_ascii_lowercase()
}

pub fn is_youtube(url: &str) -> bool {
    let host = host_of(url);
    host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com")
}

/// Link playlist (`/playlist` hoặc có tham số `list=`).
pub fn is_playlist(url: &str) -> bool {
    if !is_youtube(url) {
        return false;
    }
    let rest = url.trim().split_once("://").map_or("", |(_, r)| r);
    let rest = rest.split('#').next().unwrap_or("");
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    path.split_once('/')
        .is_some_and(|(_, p)| p.trim_end_matches('/') == "playlist")
        || query
            .split('&')
            .any(|kv| kv.strip_prefix("list=").is_some_and(|v| !v.is_empty()))
}

pub fn playlist_args(url: &str) -> Vec<String> {
    [
        "--flat-playlist",
        "-J",
        "--playlist-end",
        &PLAYLIST_LIMIT.to_string(),
        "--",
        url,
    ]
    .map(String::from)
    .into()
}

/// (tiêu đề, link) từ `yt-dlp --flat-playlist -J`; video riêng tư/đã xoá bị bỏ.
pub fn parse_playlist(json: &str) -> Result<Vec<(String, String)>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let entries = v["entries"].as_array().ok_or(tr!("not a playlist"))?;
    let tracks: Vec<(String, String)> = entries
        .iter()
        .filter_map(|e| {
            let id = e["id"].as_str().filter(|s| !s.is_empty());
            let target = match e["url"].as_str().filter(|u| u.starts_with("http")) {
                Some(u) => u.to_string(),
                None => format!("https://www.youtube.com/watch?v={}", id?),
            };
            let title = e["title"].as_str().unwrap_or("").trim();
            if title.starts_with("[Private video]") || title.starts_with("[Deleted video]") {
                return None;
            }
            let title = if title.is_empty() {
                id.unwrap_or(&target)
            } else {
                title
            };
            Some((title.to_string(), target))
        })
        .collect();
    if tracks.is_empty() {
        Err(tr!("playlist has no playable video").into())
    } else {
        Ok(tracks)
    }
}

pub fn title_args(url: &str) -> Vec<String> {
    ["--no-playlist", "--print", "title", "--", url].map(String::from).into()
}

/// `bestaudio/best` cũng phủ livestream không có định dạng chỉ-âm-thanh.
pub fn resolve_args(url: &str) -> Vec<String> {
    ["-f", "bestaudio/best", "--no-playlist", "--print", "is_live", "--print", "urls", "--", url]
        .map(String::from)
        .into()
}

pub fn parse_resolved(out: &str) -> Option<(String, bool)> {
    let live = out.lines().any(|l| l.trim() == "True");
    let url = out.lines().map(str::trim).find(|l| l.starts_with("http"))?;
    Some((url.into(), live))
}

// ---------- quản lý yt-dlp ----------

pub fn managed_path() -> Option<PathBuf> {
    Some(dirs::data_dir()?.join("qkit/bin/yt-dlp"))
}
pub fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub fn find_in_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(program))
        .find(|p| is_executable(p))
}
/// yt-dlp trong PATH, nếu không thì bản QKit đã cài. Không bao giờ tải.
pub fn find_ytdlp() -> Option<PathBuf> {
    find_in_path("yt-dlp").or_else(|| managed_path().filter(|p| is_executable(p)))
}
pub fn require_ytdlp(found: Option<PathBuf>) -> Result<PathBuf, String> {
    found.ok_or_else(|| needs_ytdlp().into())
}

pub fn run(program: &OsStr, args: &[String], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .env_remove("GSK_RENDERER")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().ok_or(tr!("no output"))?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(tr!("timed out").into());
            }
        }
    };
    let text = reader.join().unwrap_or_default();
    if status.success() {
        Ok(text)
    } else {
        Err(tr!("exited with code {}", status))
    }
}

/// Link YouTube -> link media trực tiếp (+ cờ livestream). Chạy ở luồng nền.
pub fn resolve(ytdlp: &Path, url: &str) -> Result<(String, bool), String> {
    let out = run(ytdlp.as_os_str(), &resolve_args(url), RESOLVE_TIMEOUT)
        .map_err(|e| tr!("yt-dlp error: {}", e))?;
    parse_resolved(&out).ok_or_else(|| tr!("yt-dlp returned no stream").into())
}
pub fn fetch_title(ytdlp: &Path, url: &str) -> Option<String> {
    run(ytdlp.as_os_str(), &title_args(url), RESOLVE_TIMEOUT)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}
pub fn list_playlist(ytdlp: &Path, url: &str) -> Result<Vec<(String, String)>, String> {
    let out = run(ytdlp.as_os_str(), &playlist_args(url), RESOLVE_TIMEOUT)
        .map_err(|e| tr!("yt-dlp error: {}", e))?;
    parse_playlist(&out)
}

pub struct Status {
    pub path: Option<PathBuf>,
    pub from_path: bool,
    pub version: Option<String>,
}
/// Vị trí + phiên bản yt-dlp (chạy bản đó, gọi ở luồng nền).
pub fn status() -> Status {
    let path = find_ytdlp();
    let from_path = find_in_path("yt-dlp").is_some();
    let version = path.as_ref().and_then(|p| {
        run(p.as_os_str(), &["--version".into()], Duration::from_secs(20))
            .ok()
            .map(|v| v.trim().to_string())
    });
    Status { path, from_path, version }
}

// ---------- tải + kiểm SHA-256 (chỉ khi người dùng bấm) ----------

/// SHA-256 mong đợi (hex thường) của `name` trong file `SHA2-256SUMS`.
pub fn parse_sums(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim().trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn sha256_of(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| tr!("sha256sum is needed: {}", e))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let hash = text.split_whitespace().next().unwrap_or("");
    if out.status.success() && hash.len() == 64 {
        Ok(hash.to_ascii_lowercase())
    } else {
        Err(tr!("sha256sum failed").into())
    }
}

/// Kiểm file theo checksum đã công bố; lệch thì không cài gì.
pub fn verify(file: &Path, sums: &str, name: &str) -> Result<(), String> {
    let want = parse_sums(sums, name).ok_or(tr!("no checksum for yt-dlp"))?;
    if sha256_of(file)? == want {
        Ok(())
    } else {
        Err(tr!("checksum mismatch: download discarded").into())
    }
}

fn fetch(url: &str, dest: &Path) -> Result<(), String> {
    let dest_arg = dest.display().to_string();
    let limit = Duration::from_secs(320);
    if find_in_path("curl").is_some() {
        let args = ["-fsSL", "--proto-redir", "=https", "--max-time", "300", "-o", &dest_arg, url];
        run(OsStr::new("curl"), &args.map(String::from), limit).map(drop)
    } else if find_in_path("wget").is_some() {
        run(OsStr::new("wget"), &["-q", "-O", &dest_arg, url].map(String::from), limit).map(drop)
    } else {
        Err(tr!("curl or wget is needed").into())
    }
}

/// Tải và cài yt-dlp. CHỈ gọi sau yêu cầu rõ ràng của người dùng.
pub fn install_managed() -> Result<(), String> {
    install_from(YTDLP_URL, SUMS_URL, &managed_path().ok_or(tr!("no data directory"))?)
}

pub fn install_from(bin_url: &str, sums_url: &str, dest: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = dest.parent().ok_or(tr!("invalid path"))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // Thư mục tạm bị xoá ở mọi đường thoát, kể cả khi checksum sai.
    let tmp = tempfile::tempdir_in(dir).map_err(|e| e.to_string())?;
    let (bin, sums) = (tmp.path().join(ASSET), tmp.path().join("sums"));
    fetch(sums_url, &sums).map_err(|e| tr!("cannot download checksum: {}", e))?;
    fetch(bin_url, &bin).map_err(|e| tr!("cannot download yt-dlp: {}", e))?;
    let text = std::fs::read_to_string(&sums).map_err(|e| e.to_string())?;
    verify(&bin, &text, ASSET)?;
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
        .and_then(|()| std::fs::rename(&bin, dest))
        .map_err(|e| e.to_string())
}

pub fn remove_managed() -> Result<(), String> {
    let path = managed_path().ok_or(tr!("no data directory"))?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_youtube_hosts_only() {
        for u in [
            "https://www.youtube.com/watch?v=jfKfPfyJRdk",
            "https://youtu.be/abc",
            "https://music.youtube.com/watch?v=x",
            "http://YouTube.com/live/x",
        ] {
            assert!(is_youtube(u), "{u}");
        }
        for u in [
            "https://ice1.somafm.com/groovesalad-128-mp3",
            "https://notyoutube.com/x",
            "https://evil.com/youtube.com",
            "https://youtube.com.evil.com/",
            "youtube.com",
        ] {
            assert!(!is_youtube(u), "{u}");
        }
    }
    #[test]
    fn detects_playlists() {
        for u in [
            "https://www.youtube.com/playlist?list=PL1",
            "https://youtube.com/watch?v=x&list=PL1",
            "https://www.youtube.com/playlist/",
        ] {
            assert!(is_playlist(u), "{u}");
        }
        for u in [
            "https://www.youtube.com/watch?v=x",
            "https://example.com/playlist?list=1",
            "https://www.youtube.com/watch?v=x&list=",
        ] {
            assert!(!is_playlist(u), "{u}");
        }
    }
    #[test]
    fn parses_flat_playlist() {
        let json = r#"{"entries":[
            {"id":"a1","title":"One","url":"https://www.youtube.com/watch?v=a1"},
            {"id":"b2","title":"Two"},
            {"id":"c3","title":"[Private video]"},
            {"title":"no id"},
            {"id":"d4","title":""}]}"#;
        let t = parse_playlist(json).unwrap();
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].0, "One");
        assert_eq!(t[1].1, "https://www.youtube.com/watch?v=b2");
        assert_eq!(t[2].0, "d4");
        assert!(parse_playlist(r#"{"entries":[]}"#).is_err());
        assert!(parse_playlist("nope").is_err());
    }
    #[test]
    fn resolve_and_title_commands() {
        assert_eq!(resolve_args("U")[..4], ["-f", "bestaudio/best", "--no-playlist", "--print"]);
        assert_eq!(title_args("U"), ["--no-playlist", "--print", "title", "--", "U"]);
        assert_eq!(parse_resolved("False\nhttps://x/a\n"), Some(("https://x/a".into(), false)));
        assert_eq!(parse_resolved("True\nhttps://x/b\n"), Some(("https://x/b".into(), true)));
        assert_eq!(parse_resolved("False\n"), None);
    }
    #[test]
    fn parses_sums_file() {
        let h = "a".repeat(64);
        let text = format!("{h}  yt-dlp\n{} *yt-dlp_linux\n", "B".repeat(64));
        assert_eq!(parse_sums(&text, "yt-dlp_linux"), Some("b".repeat(64)));
        assert_eq!(parse_sums(&text, "yt-dlp"), Some(h));
        assert_eq!(parse_sums(&text, "other"), None);
        assert_eq!(parse_sums("zz  yt-dlp_linux", "yt-dlp_linux"), None);
    }
    #[test]
    fn verify_accepts_match_and_rejects_tamper() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("f");
        std::fs::write(&f, "hello\n").unwrap();
        let good = "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03";
        assert!(verify(&f, &format!("{good}  f"), "f").is_ok());
        let bad = format!("{}  f", "0".repeat(64));
        assert!(verify(&f, &bad, "f").unwrap_err().contains("mismatch"));
        assert!(verify(&f, "", "f").is_err());
    }
    #[test]
    fn missing_ytdlp_never_downloads() {
        assert_eq!(require_ytdlp(None), Err(needs_ytdlp().to_string()));
        assert_eq!(require_ytdlp(Some("/x".into())), Ok(PathBuf::from("/x")));
    }
    #[test]
    fn install_checks_checksum_and_leaves_nothing_on_mismatch() {
        if find_in_path("curl").is_none() && find_in_path("wget").is_none() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(src.join("bin"), "hello\n").unwrap();
        let good = "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03";
        std::fs::write(src.join("ok"), format!("{good}  yt-dlp_linux\n")).unwrap();
        std::fs::write(src.join("bad"), format!("{}  yt-dlp_linux\n", "1".repeat(64))).unwrap();
        let url = |n: &str| format!("file://{}", src.join(n).display());
        let dest = dir.path().join("out/yt-dlp");
        // curl dùng `--proto-redir =https` chỉ cho chuyển hướng, file:// vẫn đọc được.
        assert!(install_from(&url("bin"), &url("bad"), &dest).is_err());
        assert!(!dest.exists());
        assert_eq!(std::fs::read_dir(dest.parent().unwrap()).unwrap().count(), 0);
        install_from(&url("bin"), &url("ok"), &dest).unwrap();
        assert!(is_executable(&dest));
    }
}
