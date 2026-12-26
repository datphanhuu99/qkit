//! Số liệu máy đọc trực tiếp /proc, /sys (không spawn tiến trình mỗi lần đo) + lịch sử 60 mẫu.
use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

pub const HISTORY: usize = 60;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sample {
    pub cpu: Option<u32>,
    pub temp: Option<u32>,
    pub ram_used_mb: Option<u64>,
    pub ram_total_mb: Option<u64>,
    pub battery: Option<u32>,
    pub battery_status: Option<String>,
    pub battery_watts: Option<f32>,
}

pub struct Sampler {
    root: PathBuf,
    temp: Option<PathBuf>,
    cpu: Option<(u64, u64)>,
}

fn read(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Phần trăm CPU từ hai lần đọc dòng `cpu` của /proc/stat.
pub fn cpu_percent(stat: &str, prev: Option<(u64, u64)>) -> (Option<u32>, Option<(u64, u64)>) {
    let Some(line) = stat.lines().next() else {
        return (None, prev);
    };
    let f: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|n| n.parse().ok())
        .collect();
    let total: u64 = f.iter().take(8).sum();
    let idle = f.get(3).copied().unwrap_or(0) + f.get(4).copied().unwrap_or(0);
    let pct = prev.and_then(|(pt, pi)| {
        let (dt, di) = (total.saturating_sub(pt), idle.saturating_sub(pi));
        (dt > 0).then(|| (100 * dt.saturating_sub(di) / dt) as u32)
    });
    (pct, Some((total, idle)))
}

/// (đã dùng, tổng) MB từ /proc/meminfo.
pub fn ram_mb(meminfo: &str) -> Option<(u64, u64)> {
    let get = |key: &str| {
        meminfo
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|r| r.split_whitespace().next()?.parse::<u64>().ok())
    };
    let total = get("MemTotal:")?;
    let avail = get("MemAvailable:")?;
    Some(((total.saturating_sub(avail)) / 1024, total / 1024))
}

impl Sampler {
    pub fn new() -> Self {
        Self::with_root("/")
    }
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let zones: Vec<PathBuf> = fs::read_dir(root.join("sys/class/thermal"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("thermal_zone"))
            })
            .collect();
        let pkg = zones
            .iter()
            .find(|z| read(&z.join("type")).is_some_and(|t| t == "x86_pkg_temp"));
        Self {
            temp: pkg.or(zones.first()).map(|z| z.join("temp")),
            root,
            cpu: None,
        }
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
    pub fn sample(&mut self) -> Sample {
        let (cpu, state) = cpu_percent(
            &read(&self.p("proc/stat")).unwrap_or_default(),
            self.cpu,
        );
        self.cpu = state;
        let temp = self
            .temp
            .as_ref()
            .and_then(|p| read(p)?.parse::<u32>().ok())
            .map(|m| m / 1000);
        let ram = ram_mb(&read(&self.p("proc/meminfo")).unwrap_or_default());
        let mut s = Sample {
            cpu,
            temp,
            ram_used_mb: ram.map(|r| r.0),
            ram_total_mb: ram.map(|r| r.1),
            ..Sample::default()
        };
        self.battery(&mut s);
        s
    }
    fn battery(&self, s: &mut Sample) {
        let Some(bat) = fs::read_dir(self.p("sys/class/power_supply"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("BAT"))
            })
        else {
            return;
        };
        s.battery = read(&bat.join("capacity")).and_then(|v| v.parse().ok());
        s.battery_status = read(&bat.join("status"));
        let num = |n: &str| read(&bat.join(n)).and_then(|v| v.parse::<f64>().ok());
        s.battery_watts = num("power_now")
            .or_else(|| Some(num("current_now")? * num("voltage_now")? / 1e6))
            .map(|uw| (uw / 1e6) as f32);
    }
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f32>,
    pub temp: VecDeque<f32>,
}
impl History {
    pub fn push(&mut self, s: &Sample) {
        for (q, v) in [(&mut self.cpu, s.cpu), (&mut self.temp, s.temp)] {
            if let Some(v) = v {
                if q.len() == HISTORY {
                    q.pop_front();
                }
                q.push_back(v as f32);
            }
        }
    }
}

/// GPU NVIDIA: một tiến trình `nvidia-smi -l 2` sống lâu (không spawn mỗi tick), chỉ chạy khi
/// cửa sổ mở và driver đã nạp. Thả đối tượng = dừng tiến trình.
pub struct GpuMonitor {
    child: Child,
    pub latest: Arc<Mutex<Option<(u32, u32)>>>,
}
pub fn nvidia_loaded() -> bool {
    Path::new("/proc/driver/nvidia/version").exists()
}
pub fn parse_gpu(line: &str) -> Option<(u32, u32)> {
    let mut it = line.split(',').map(|v| v.trim().parse::<u32>());
    Some((it.next()?.ok()?, it.next()?.ok()?))
}
impl GpuMonitor {
    pub fn start() -> Option<Self> {
        if !nvidia_loaded() {
            return None;
        }
        let mut child = Command::new("nvidia-smi")
            .args([
                "--query-gpu=utilization.gpu,temperature.gpu",
                "--format=csv,noheader,nounits",
                "-l",
                "2",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let out = child.stdout.take()?;
        let latest = Arc::new(Mutex::new(None));
        let shared = latest.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let (Some(v), Ok(mut g)) = (parse_gpu(&line), shared.lock()) {
                    *g = Some(v);
                }
            }
        });
        Some(Self { child, latest })
    }
}
impl Drop for GpuMonitor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Cảnh báo nhiệt có độ trễ 5°C để không nhấp nháy quanh ngưỡng.
#[derive(Default)]
pub struct Alert {
    pub active: bool,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Edge {
    Steady,
    Raised,
    Cleared,
}
impl Alert {
    pub fn update(&mut self, temp: Option<u32>, threshold: u32, enabled: bool) -> Edge {
        let hot = enabled && temp.is_some_and(|t| t >= threshold);
        let cooled = !enabled || temp.is_none_or(|t| t + 5 < threshold);
        if !self.active && hot {
            self.active = true;
            Edge::Raised
        } else if self.active && cooled {
            self.active = false;
            Edge::Cleared
        } else {
            Edge::Steady
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percent_from_two_reads() {
        let a = "cpu  100 0 100 800 0 0 0 0 0 0\n";
        let b = "cpu  200 0 200 900 0 0 0 0 0 0\n";
        let (none, st) = cpu_percent(a, None);
        assert_eq!(none, None);
        // delta total 300, idle 100 -> 66%
        assert_eq!(cpu_percent(b, st).0, Some(66));
    }
    #[test]
    fn ram_and_gpu_parse() {
        let m = "MemTotal:       16384000 kB\nMemFree: 1 kB\nMemAvailable:    8192000 kB\n";
        assert_eq!(ram_mb(m), Some((8000, 16000)));
        assert_eq!(parse_gpu("37, 52"), Some((37, 52)));
        assert_eq!(parse_gpu("[N/A], 52"), None);
    }
    #[test]
    fn alert_has_hysteresis() {
        let mut a = Alert::default();
        assert_eq!(a.update(Some(89), 90, true), Edge::Steady);
        assert_eq!(a.update(Some(90), 90, true), Edge::Raised);
        assert_eq!(a.update(Some(87), 90, true), Edge::Steady);
        assert_eq!(a.update(Some(84), 90, true), Edge::Cleared);
        assert_eq!(a.update(Some(99), 90, false), Edge::Steady);
    }
    #[test]
    fn history_keeps_last_sixty() {
        let mut h = History::default();
        for i in 0..70 {
            h.push(&Sample {
                cpu: Some(i),
                ..Sample::default()
            });
        }
        assert_eq!(h.cpu.len(), HISTORY);
        assert_eq!(h.cpu.back(), Some(&69.0));
    }
    #[test]
    fn sampler_reads_fake_tree() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        let w = |p: &str, v: &str| {
            let f = r.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, v).unwrap();
        };
        w("sys/class/thermal/thermal_zone0/type", "x86_pkg_temp\n");
        w("sys/class/thermal/thermal_zone0/temp", "52000\n");
        w("sys/class/power_supply/BAT1/capacity", "80\n");
        w("sys/class/power_supply/BAT1/status", "Discharging\n");
        w("sys/class/power_supply/BAT1/power_now", "12500000\n");
        w("proc/meminfo", "MemTotal: 2048 kB\nMemAvailable: 1024 kB\n");
        w("proc/stat", "cpu 1 0 1 8 0 0 0 0\n");
        let s = Sampler::with_root(r).sample();
        assert_eq!(s.temp, Some(52));
        assert_eq!(s.battery, Some(80));
        assert_eq!(s.battery_watts, Some(12.5));
        assert_eq!(s.ram_total_mb, Some(2));
    }
}

/// Phần cứng đặc thù mà QKit điều khiển được. Máy khác thì các trang/icon tương ứng ẩn đi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hardware {
    /// Laptop MSI: quạt, Cooler Boost, ngưỡng sạc (EC) dùng offset riêng của MSI.
    pub msi: bool,
    /// Có GPU NVIDIA (PCI vendor 0x10de).
    pub nvidia: bool,
}
impl Hardware {
    /// Dò dưới `root` (thật là "/"; test hoặc `QKIT_HW_ROOT` trỏ cây giả).
    pub fn detect_in(root: &Path) -> Self {
        let dmi = |f: &str| fs::read_to_string(root.join("sys/class/dmi/id").join(f)).unwrap_or_default();
        let msi = ["sys_vendor", "board_vendor"]
            .iter()
            .any(|f| dmi(f).to_ascii_lowercase().contains("micro-star"));
        let nvidia = fs::read_dir(root.join("sys/bus/pci/devices"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| fs::read_to_string(e.path().join("vendor")).is_ok_and(|v| v.trim() == "0x10de"));
        Self { msi, nvidia }
    }
    /// Kết quả dò một lần cho cả tiến trình.
    pub fn get() -> Self {
        static HW: std::sync::OnceLock<Hardware> = std::sync::OnceLock::new();
        *HW.get_or_init(|| {
            let root = std::env::var_os("QKIT_HW_ROOT").map_or_else(|| PathBuf::from("/"), PathBuf::from);
            Self::detect_in(&root)
        })
    }
}

#[cfg(test)]
mod hardware_tests {
    use super::*;

    #[test]
    fn detects_msi_and_nvidia_and_absence() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        assert_eq!(Hardware::detect_in(r), Hardware { msi: false, nvidia: false });
        fs::create_dir_all(r.join("sys/class/dmi/id")).unwrap();
        fs::write(r.join("sys/class/dmi/id/sys_vendor"), "Micro-Star International Co., Ltd.\n").unwrap();
        fs::create_dir_all(r.join("sys/bus/pci/devices/0000:01:00.0")).unwrap();
        fs::write(r.join("sys/bus/pci/devices/0000:01:00.0/vendor"), "0x10de\n").unwrap();
        assert_eq!(Hardware::detect_in(r), Hardware { msi: true, nvidia: true });
    }
}
