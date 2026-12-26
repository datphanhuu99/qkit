//! Vòng đo: ~2s/lần khi cửa sổ đóng, 1s/lần khi mở. Đọc /proc,/sys trực tiếp, không spawn tiến trình mỗi tick.
//! Cập nhật icon thanh trên, cảnh báo nhiệt và trang trong cửa sổ.
use super::{Shared, Ui, music::PlayState};
use crate::tray::{
    Action, BadgeKind, BadgeView, Command,
    config::{Icons, ThermalLabel},
};
use gtk::{gio, glib, prelude::*};
use qkit::{
    helper_proto::{EcCommand, EcStatus, GpuMode, HotspotCmd, HotspotStatus, PowerMode, PowerStatus, Request, command, query},
    sys::{Edge, GpuMonitor},
};
use std::time::Duration;

impl Ui {
    pub(crate) fn window_open(&self) -> bool {
        self.fallback_window().is_some_and(|w| w.is_visible())
    }
    pub(crate) fn gpu_latest(&self) -> Option<(u32, u32)> {
        let g = self.gpu.as_ref()?;
        g.latest.lock().ok().and_then(|v| *v)
    }
    pub(crate) fn set_prefs(&mut self, prefs: Icons) {
        if prefs != self.prefs {
            self.prefs = prefs;
            prefs.save();
            self.sync_hub();
        }
    }

    /// Profile đang dùng: cái người dùng chọn gần nhất, nếu không thì cái trùng đúng EC hiện tại.
    pub(crate) fn active_profile(&self) -> Option<String> {
        if self.fans.active.is_some() {
            return self.fans.active.clone();
        }
        let Some(Ok(e)) = &self.ec else { return None };
        let mut v = vec![e.mode];
        v.extend(&e.cpu_curve);
        v.extend(&e.gpu_curve);
        self.fans
            .profiles
            .iter()
            .find(|p| p.ec_values == v)
            .map(|p| p.name.clone())
    }

    fn music_view(&self) -> BadgeView {
        let m = &self.music;
        let tip = "Nhấp giữa: phát/tạm dừng · cuộn: âm lượng · nhấp trái: menu".to_string();
        if m.list.is_empty() {
            return BadgeView::default();
        }
        let title = m.title();
        let short: String = title.chars().take(16).collect();
        let playing = m.state == PlayState::Playing;
        let act = |label: &str, command| Action {
            label: label.into(),
            command,
            checked: None,
        };
        BadgeView {
            visible: self.prefs.music,
            label: if self.quick.vol_flash.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
                format!("{}%", m.volume)
            } else if !m.active() {
                String::new()
            } else if title.chars().count() > 16 {
                format!("{short}…")
            } else {
                short
            },
            guide: String::new(),
            tip,
            dim: !m.active(),
            info: vec![if m.active() {
                format!("{}: {title}", if playing { "Đang phát" } else { "Tạm dừng" })
            } else {
                format!("Chưa phát · âm lượng {}%", m.volume)
            }],
            actions: vec![
                act(if playing { "Tạm dừng" } else { "Phát" }, Command::MusicToggle),
                act("Bài kế", Command::MusicNext),
                act("Bài trước", Command::MusicPrev),
                Action {
                    label: "Tắt tiếng".into(),
                    command: Command::MusicMute,
                    checked: Some(m.muted),
                },
                act("Dừng", Command::MusicStop),
            ],
            alert: false,
        }
    }

    fn hotspot_view(&self) -> BadgeView {
        let tip = "Nhấp giữa: bật/tắt hotspot (profile gần nhất) · nhấp trái: menu".to_string();
        let Some(h) = self.hotspot.as_ref().filter(|h| h.active) else {
            return BadgeView {
                visible: self.prefs.hotspot,
                tip,
                dim: true,
                info: vec!["Hotspot đang tắt".into()],
                actions: vec![Action {
                    label: "Bật hotspot".into(),
                    command: Command::HotspotToggle,
                    checked: None,
                }],
                ..BadgeView::default()
            };
        };
        let mut info = vec![
            format!("Đang phát \"{}\" (profile {})", h.ssid, h.profile),
            format!("Thiết bị: {}", h.clients.len()),
        ];
        info.extend(h.clients.iter().map(|c| {
            format!(
                "{} · {}",
                if c.host == "?" { &c.mac } else { &c.host },
                c.ip
            )
        }));
        BadgeView {
            visible: self.prefs.hotspot,
            label: h.clients.len().to_string(),
            guide: "99".into(),
            tip,
            info,
            actions: vec![Action {
                label: "Tắt hotspot".into(),
                command: Command::HotspotOff,
                checked: None,
            }],
            ..BadgeView::default()
        }
    }

    fn fan_view(&self) -> BadgeView {
        let s = &self.sample;
        let p = &self.prefs;
        let temp = if p.thermal && p.thermal_label != ThermalLabel::None {
            s.temp.map_or(String::new(), |t| format!("{t}° "))
        } else {
            String::new()
        };
        let mut v = BadgeView {
            visible: p.fan,
            guide: "100° Performance".into(),
            tip: "Cuộn: đổi profile quạt · nhấp giữa: Cooler Boost · nhấp trái: menu".into(),
            alert: self.alert.active,
            label: temp.trim_end().to_string(),
            info: vec![
                format!("Nhiệt CPU: {}", s.temp.map_or("?".into(), |c| format!("{c}°C"))),
                format!("CPU: {}", s.cpu.map_or("?".into(), |c| format!("{c}%"))),
            ],
            ..BadgeView::default()
        };
        if self.alert.active {
            v.info.insert(0, format!("Nóng! Từ {}°C", p.alert_temp));
        }
        let Some(Ok(ec)) = &self.ec else {
            v.info.push("Quạt: cần helper (make install-helper)".into());
            return v;
        };
        let active = self.active_profile();
        let name = active
            .clone()
            .unwrap_or_else(|| qkit::fan::mode_name(ec.mode).to_string());
        let shown = match self.quick.fan.and_then(|i| self.fans.profiles.get(i)) {
            Some(p) => format!("{} …", p.name),
            None if ec.cooler => "Boost".into(),
            None => name.clone(),
        };
        v.label = format!("{temp}{shown}");
        v.info.push(format!("Profile: {name}"));
        v.info.push(format!("Quạt: CPU {} · GPU {} v/p", ec.cpu_rpm, ec.gpu_rpm));
        for (i, p) in self.fans.profiles.iter().enumerate() {
            v.actions.push(Action {
                label: p.name.clone(),
                command: Command::FanProfile(i),
                checked: Some(!ec.cooler && active.as_deref() == Some(&p.name)),
            });
        }
        v.actions.push(Action {
            label: "Cooler Boost".into(),
            command: Command::CoolerBoost,
            checked: Some(ec.cooler),
        });
        v
    }

    fn power_view(&self) -> BadgeView {
        let mut v = BadgeView {
            visible: self.prefs.power,
            guide: "Perf …".into(),
            tip: "Cuộn hoặc nhấp giữa: đổi Eco/Balanced/Performance · nhấp trái: menu".into(),
            ..BadgeView::default()
        };
        let Some(ps) = &self.power else {
            v.info = vec!["Cần helper (make install-helper)".into()];
            return v;
        };
        let mode_name = |m: PowerMode| match m {
            PowerMode::Eco => "Eco",
            PowerMode::Balanced => "Bal",
            PowerMode::Performance => "Perf",
        };
        v.label = match self.quick.power {
            Some(m) => format!("{} …", mode_name(m)),
            None => ps.mode.map_or(String::new(), |m| mode_name(m).into()),
        };
        v.info = vec![
            format!("Chế độ: {}", ps.mode.map_or("chưa chọn", |m| power_title(m))),
            format!("GPU: {}", ps.gpu_active.map_or("?", gpu_title)),
        ];
        if ps.gpu.is_some() && ps.gpu != ps.gpu_active {
            v.info.push(format!(
                "Đã chọn {}: đăng xuất để áp dụng",
                ps.gpu.map_or("?", gpu_title)
            ));
        }
        for m in [PowerMode::Eco, PowerMode::Balanced, PowerMode::Performance] {
            v.actions.push(Action {
                label: format!("Chế độ {}", power_title(m)),
                command: Command::Power(m),
                checked: Some(ps.mode == Some(m)),
            });
        }
        for g in [GpuMode::Intel, GpuMode::OnDemand, GpuMode::Nvidia] {
            v.actions.push(Action {
                label: format!("GPU {}", gpu_title(g)),
                command: Command::Gpu(g),
                checked: Some(ps.gpu.or(ps.gpu_active) == Some(g)),
            });
        }
        v
    }

    pub(crate) fn sync_hub(&mut self) {
        let p = self.prefs;
        let helper = match &self.helper {
            Some(v) => format!("Helper: v{v} đang chạy"),
            None => "Helper: chưa cài (make install-helper)".into(),
        };
        let wanted = [
            (BadgeKind::Power, self.power_view()),
            (BadgeKind::Fan, self.fan_view()),
            (BadgeKind::Hotspot, self.hotspot_view()),
            (BadgeKind::Music, self.music_view()),
            (
                BadgeKind::Launcher,
                BadgeView {
                    visible: p.launcher,
                    tip: "Nhấp giữa hoặc nhấp trái > Mở QKit: mở cửa sổ".into(),
                    info: vec![helper],
                    ..BadgeView::default()
                },
            ),
        ];
        self.hub.sync(wanted);
    }
}

fn raise_alert(ui: &Shared, temp: u32, boost: bool) {
    let u = ui.borrow();
    let n = gio::Notification::new("QKit: máy đang nóng");
    n.set_body(Some(&format!(
        "CPU {temp}°C.{}",
        if boost {
            " Đã thử bật Cooler Boost."
        } else {
            ""
        }
    )));
    u.app.send_notification(Some("heat"), &n);
}

/// Chỉ hỏi trạng thái hotspot (số thiết bị) — nhẹ, dùng khi đang phát.
pub(crate) fn refresh_hotspot(ui: &Shared) {
    let weak = std::rc::Rc::downgrade(ui);
    glib::spawn_future_local(async move {
        let h = gio::spawn_blocking(|| {
            query::<HotspotStatus>(&Request::Hotspot(HotspotCmd::Status), Duration::from_secs(5)).ok()
        })
        .await
        .unwrap_or(None);
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
            && h.is_some()
        {
            u.hotspot = h;
            u.sync_hub();
        }
    });
}

/// Hỏi helper còn sống không + trạng thái power/GPU (không chặn giao diện).
pub(crate) fn refresh_state(ui: &Shared) {
    let weak = std::rc::Rc::downgrade(ui);
    glib::spawn_future_local(async move {
        let (v, p, e, h) = gio::spawn_blocking(|| {
            let v = qkit::helper_proto::helper_version();
            let p = v
                .as_ref()
                .and_then(|_| query::<PowerStatus>(&Request::PowerStatus, Duration::from_secs(3)).ok());
            let e = v
                .as_ref()
                .map(|_| query::<EcStatus>(&Request::Sensors, Duration::from_secs(3)));
            let h = v.as_ref().and_then(|_| {
                query::<HotspotStatus>(&Request::Hotspot(HotspotCmd::Status), Duration::from_secs(5)).ok()
            });
            (v, p, e, h)
        })
        .await
        .unwrap_or((None, None, None, None));
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            u.helper = v;
            u.power = p;
            u.hotspot = h;
            if e.is_some() {
                u.ec = e;
            }
            u.sync_hub();
        }
    });
}

fn fetch_ec(ui: &Shared) {
    let weak = std::rc::Rc::downgrade(ui);
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(|| {
            query::<EcStatus>(&Request::Sensors, Duration::from_millis(800))
        })
        .await
        .unwrap_or_else(|_| Err("đọc EC lỗi".into()));
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            u.ec = Some(r);
            u.ec_pending = false;
        }
    });
}

pub(crate) fn tick(ui: &Shared) {
    let (delay, boost, temp_hot) = {
        let mut u = ui.borrow_mut();
        if let Some(old) = u.monitor_source.take() {
            old.remove();
        }
        let s = u.sampler.sample();
        u.history.push(&s);
        u.sample = s;
        u.ticks += 1;
        if u.hotspot.as_ref().is_some_and(|h| h.active) && u.ticks.is_multiple_of(5) {
            drop(u);
            refresh_hotspot(ui);
            u = ui.borrow_mut();
        }
        if u.ticks % 15 == 1 {
            refresh_state(ui);
        }
        let open = u.window_open();
        // GPU NVIDIA: một tiến trình sống lâu, chỉ khi cửa sổ mở.
        if open && u.gpu.is_none() {
            u.gpu = GpuMonitor::start();
        } else if !open {
            u.gpu = None;
        }
        let (t, limit, enabled) = (u.sample.temp, u.prefs.alert_temp, u.prefs.alert);
        let edge = u.alert.update(t, limit, enabled);
        let mut boost = None;
        if edge == Edge::Raised && u.prefs.alert_boost {
            boost = Some(true);
            u.boosted = true;
        } else if edge == Edge::Cleared && u.boosted {
            boost = Some(false);
            u.boosted = false;
        }
        let hot = (edge == Edge::Raised).then_some(u.sample.temp.unwrap_or(0));
        if open && !u.ec_pending {
            u.ec_pending = true;
            drop(u);
            fetch_ec(ui);
            u = ui.borrow_mut();
        }
        u.sync_hub();
        if open && let Some(f) = &u.fallback {
            let pages = f.pages();
            for update in pages.iter() {
                update(&u);
            }
        }
        (if open { 1 } else { 2 }, boost, hot)
    };
    if let Some(t) = temp_hot {
        raise_alert(ui, t, boost == Some(true));
    }
    if let Some(on) = boost {
        glib::spawn_future_local(async move {
            let _ = gio::spawn_blocking(move || {
                command(
                    &Request::Ec(EcCommand::CoolerBoost(on)),
                    Duration::from_secs(3),
                )
            })
            .await;
        });
    }
    let weak = std::rc::Rc::downgrade(ui);
    let source = glib::timeout_add_seconds_local_once(delay, move || {
        if let Some(ui) = weak.upgrade() {
            ui.borrow_mut().monitor_source = None;
            tick(&ui);
        }
    });
    ui.borrow_mut().monitor_source = Some(source);
}

pub(crate) fn power_title(m: PowerMode) -> &'static str {
    match m {
        PowerMode::Eco => "Eco",
        PowerMode::Balanced => "Cân bằng",
        PowerMode::Performance => "Hiệu năng",
    }
}
pub(crate) fn gpu_title(g: GpuMode) -> &'static str {
    match g {
        GpuMode::Intel => "Intel",
        GpuMode::OnDemand => "On-demand",
        GpuMode::Nvidia => "NVIDIA",
    }
}

/// Làm mới giao diện ngay sau một thao tác (trì hoãn một nhịp để thoát khỏi tín hiệu hiện tại).
pub(crate) fn tick_soon(ui: &Shared) {
    let ui = ui.clone();
    glib::idle_add_local_once(move || tick(&ui));
}
