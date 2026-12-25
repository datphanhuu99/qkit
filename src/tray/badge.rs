//! Các icon phụ (🌡 số liệu, ⚡ power, [Q] mở QKit) tạo từ cùng một tiến trình.
use super::{Command, icon};
use futures_channel::mpsc::UnboundedSender;
use ksni::{MenuItem, blocking::TrayMethods, menu::StandardItem};
use std::{fs, path::PathBuf, thread, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Thermal,
    Power,
    Launcher,
}
impl Kind {
    fn slug(self) -> &'static str {
        match self {
            Kind::Thermal => "thermal",
            Kind::Power => "power",
            Kind::Launcher => "launcher",
        }
    }
}

pub struct Badge {
    kind: Kind,
    icons: Vec<ksni::Icon>,
    label: String,
    guide: String,
    info: Vec<String>,
    sender: UnboundedSender<Command>,
}
impl Badge {
    fn show(&self) {
        let _ = self.sender.unbounded_send(Command::Show);
    }
}
impl ksni::Tray for Badge {
    fn id(&self) -> String {
        format!("{}.{}", crate::settings::APP_ID, self.kind.slug())
    }
    fn title(&self) -> String {
        format!("QKit {}", self.kind.slug())
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }
    fn x_ayatana_label(&self) -> String {
        self.label.clone()
    }
    fn x_ayatana_label_guide(&self) -> String {
        self.guide.clone()
    }
    // Nhấp giữa (SecondaryActivate) và nhấp đúp (Activate) mở thẳng cửa sổ; nhấp trái luôn mở menu.
    fn activate(&mut self, _: i32, _: i32) {
        self.show();
    }
    fn secondary_activate(&mut self, _: i32, _: i32) {
        self.show();
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: "Mở QKit".into(),
                activate: Box::new(|t: &mut Self| t.show()),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
        ];
        items.extend(self.info.iter().map(|l| {
            StandardItem {
                label: l.clone(),
                enabled: false,
                ..Default::default()
            }
            .into()
        }));
        items
    }
}

/// Số liệu đọc trực tiếp /proc, /sys; không spawn tiến trình.
struct Sampler {
    temp: Option<PathBuf>,
    cpu: Option<(u64, u64)>,
}
impl Sampler {
    fn new() -> Self {
        let zones: Vec<PathBuf> = fs::read_dir("/sys/class/thermal")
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
            .find(|z| fs::read_to_string(z.join("type")).is_ok_and(|t| t.trim() == "x86_pkg_temp"));
        Self {
            temp: pkg.or(zones.first()).map(|z| z.join("temp")),
            cpu: None,
        }
    }
    fn temp(&self) -> Option<u32> {
        let milli: u32 = fs::read_to_string(self.temp.as_ref()?)
            .ok()?
            .trim()
            .parse()
            .ok()?;
        Some(milli / 1000)
    }
    fn cpu(&mut self) -> Option<u32> {
        let stat = fs::read_to_string("/proc/stat").ok()?;
        let f: Vec<u64> = stat
            .lines()
            .next()?
            .split_whitespace()
            .skip(1)
            .filter_map(|n| n.parse().ok())
            .collect();
        let total: u64 = f.iter().take(8).sum();
        let idle = f.get(3)? + f.get(4).copied().unwrap_or(0);
        let prev = self.cpu.replace((total, idle))?;
        let (dt, di) = (total.saturating_sub(prev.0), idle.saturating_sub(prev.1));
        (dt > 0).then(|| (100 * (dt - di) / dt) as u32)
    }
}

fn spawn_one(
    kind: Kind,
    label: &str,
    guide: &str,
    info: Vec<String>,
    sender: &UnboundedSender<Command>,
) -> Option<ksni::blocking::Handle<Badge>> {
    let icons = match kind {
        Kind::Thermal => icon::thermometer(),
        Kind::Power => icon::bolt(),
        Kind::Launcher => icon::launcher(),
    };
    Badge {
        kind,
        icons,
        label: label.into(),
        guide: guide.into(),
        info,
        sender: sender.clone(),
    }
    .assume_sni_available(true)
    .spawn()
    .map_err(|e| eprintln!("qkit: không tạo được icon {kind:?}: {e}"))
    .ok()
}

/// Tạo các icon đã bật; luồng nền cập nhật số liệu mỗi ~2s.
pub fn spawn(
    cfg: super::config::Icons,
    sender: UnboundedSender<Command>,
) -> Vec<ksni::blocking::Handle<Badge>> {
    let thermal = cfg
        .thermal
        .then(|| {
            spawn_one(
                Kind::Thermal,
                "",
                "100° 100%",
                vec!["Đang đo…".into()],
                &sender,
            )
        })
        .flatten();
    let power = cfg
        .power
        .then(|| {
            spawn_one(
                Kind::Power,
                "",
                "",
                vec!["Chế độ hiệu năng: sắp có".into()],
                &sender,
            )
        })
        .flatten();
    let launcher = cfg
        .launcher
        .then(|| {
            spawn_one(
                Kind::Launcher,
                "",
                "",
                vec!["Trợ giúp: chuột giữa mở thẳng".into()],
                &sender,
            )
        })
        .flatten();
    if thermal.is_some() || launcher.is_some() {
        let (t, l) = (thermal.clone(), launcher.clone());
        thread::spawn(move || {
            let mut sampler = Sampler::new();
            let mut tick = 0u32;
            loop {
                let cpu = sampler.cpu();
                let temp = sampler.temp();
                if tick.is_multiple_of(10) {
                    let helper = match qkit::helper_proto::helper_version() {
                        Some(v) => format!("Helper: v{v} đang chạy"),
                        None => "Helper: chưa cài (make install-helper)".into(),
                    };
                    if let Some(l) = &l {
                        let h = helper.clone();
                        l.update(|b| b.info = vec![h]);
                    }
                }
                tick += 1;
                if let Some(t) = &t {
                    let label = match (temp, cpu) {
                        (Some(c), Some(p)) => format!("{c}° {p}%"),
                        (Some(c), None) => format!("{c}°"),
                        (None, Some(p)) => format!("{p}%"),
                        _ => String::new(),
                    };
                    let info = vec![
                        format!(
                            "Nhiệt CPU: {}",
                            temp.map_or("?".into(), |c| format!("{c}°C"))
                        ),
                        format!("CPU: {}", cpu.map_or("?".into(), |p| format!("{p}%"))),
                    ];
                    t.update(|b| {
                        if b.label != label || b.info != info {
                            b.label = label;
                            b.info = info;
                        }
                    });
                }
                thread::sleep(Duration::from_secs(2));
            }
        });
    }
    [thermal, power, launcher].into_iter().flatten().collect()
}
