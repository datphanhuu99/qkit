use qkit::tr;
mod actions;
mod fallback;
mod monitor;
mod mpris;
mod music;
mod pages;
mod quick;
pub(crate) mod shortcuts;
mod startup;
pub(crate) mod widgets;

use crate::{pomodoro, screenshot, settings, tray};
use fallback::Fallback;
use gtk::{gio, glib, prelude::*};
use qkit::{Phase, Settings, State, Timer};
pub(crate) use startup::build;
pub(crate) use monitor::{tick as monitor_tick, tick_soon as monitor_tick_soon};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};
use qkit::helper_proto::Request;
use tray::{Command, Page};
use qkit::{
    helper_proto::{EcStatus, HotspotCmd, HotspotStatus, PowerStatus},
    sys::{Alert, GpuMonitor, History, Sample, Sampler},
};

pub(crate) type Shared = Rc<RefCell<Ui>>;
pub(crate) struct Ui {
    pub(crate) app: gtk::Application,
    fallback: Option<Fallback>,
    tick_source: Option<glib::SourceId>,
    pub(crate) timer: Timer,
    tray: Option<ksni::blocking::Handle<tray::Tray>>,
    hub: tray::Hub,
    pub(crate) quick: quick::Quick,
    pub(crate) prefs: tray::config::Icons,
    sampler: Sampler,
    pub(crate) history: History,
    pub(crate) sample: Sample,
    gpu: Option<GpuMonitor>,
    pub(crate) ec: Option<Result<EcStatus, String>>,
    ec_pending: bool,
    alert: Alert,
    boosted: bool,
    ticks: u32,
    helper: Option<String>,
    pub(crate) power: Option<PowerStatus>,
    pub(crate) fans: qkit::fan::Store,
    pub(crate) hotspot: Option<HotspotStatus>,
    pub(crate) hotspots: qkit::hotspot_store::Store,
    pub(crate) hotspot_busy: bool,
    pub(crate) music: music::Music,
    pub(crate) shortcuts: shortcuts::Shortcuts,
    monitor_source: Option<glib::SourceId>,
    tray_view: Option<tray::View>,
    reset_pending: bool,
    menu_message: String,
    capturing: bool,
    pub(crate) overlays: Vec<(gtk::Window, gtk::Label, gtk::DrawingArea)>,
    pub(crate) overlay_dismissed: bool,
    pub(crate) settings_window: Option<gtk::Window>,
}

impl Ui {
    pub(crate) fn fallback_window(&self) -> Option<&gtk::ApplicationWindow> {
        self.fallback.as_ref().map(|f| &f.window)
    }

    pub(crate) fn present_fallback(&self) {
        if !self.capturing
            && let Some(window) = self.fallback_window()
        {
            window.present();
        }
    }

    pub(crate) fn set_status(&self, message: &str) {
        if let Some(fallback) = &self.fallback {
            fallback.set_message(message);
        }
    }

    fn cancel_tick(&mut self) {
        if let Some(source) = self.tick_source.take() {
            source.remove();
        }
    }

    fn render(&mut self, now: Instant) {
        let display = self.timer.display(now);
        let state = match self.timer.state {
            State::Ready => tr!("Ready"),
            State::Running => tr!("Running"),
            State::Paused => tr!("Paused"),
        };
        if let Some(fallback) = &self.fallback
            && fallback.window.is_visible()
        {
            fallback.panel.refresh(&self.timer, now, &display, state);
            fallback
                .window
                .set_title(Some(&format!("{display} — QKit")));
        }
        if let Some(tray) = &self.tray {
            let view = tray::View {
                title: format!("{} · {display} · {state}", self.timer.phase.label()),
                primary: self.timer.primary_label().into(),
                on_break: self.timer.phase != Phase::Focus,
                completed: self.timer.completed,
                settings: self.timer.settings.clone(),
                reset_pending: self.reset_pending,
                message: self.menu_message.clone(),
            };
            if self.tray_view.as_ref() != Some(&view) {
                tray.update(|t| t.view = view.clone());
                self.tray_view = Some(view);
            }
        }
        if self.timer.phase == Phase::Focus || !self.timer.settings.break_overlay {
            self.close_overlays();
        } else {
            for (_, time, ring) in &self.overlays {
                time.set_label(display.strip_prefix('0').unwrap_or(&display));
                ring.queue_draw();
            }
        }
    }

    fn save_menu_settings(&mut self, settings: Settings) {
        match settings::save(&settings) {
            Ok(()) => {
                self.timer
                    .apply_settings(settings)
                    .expect("validated settings");
                self.menu_message.clear();
            }
            Err(error) => {
                self.set_status(&error);
                self.menu_message = error;
            }
        }
    }
    pub(crate) fn close_overlays(&mut self) {
        for (window, _, _) in self.overlays.drain(..) {
            window.destroy();
        }
    }
    fn completed(&mut self, phase: Phase) {
        self.overlay_dismissed = false;
        let n = gio::Notification::new(&tr!("{} complete", phase.label()));
        n.set_body(Some(&tr!("{} is starting.", self.timer.phase.label())));
        n.set_default_action("app.show");
        self.app.send_notification(Some("session-complete"), &n);
    }
}

// The display rounds up to whole seconds. Align each wakeup with the next
// change, including after a fractional pause or a delayed main-loop callback.
fn next_tick(timer: &Timer, now: Instant) -> Option<Duration> {
    if timer.state != State::Running {
        return None;
    }
    let remaining = timer.remaining(now);
    let nanos = remaining.subsec_nanos();
    let millis = if nanos == 0 && !remaining.is_zero() {
        1000
    } else {
        nanos.div_ceil(1_000_000)
    };
    Some(Duration::from_millis(millis.into()))
}

pub(crate) fn refresh(ui: &Shared) {
    {
        let mut u = ui.borrow_mut();
        u.cancel_tick();
        let now = Instant::now();
        if let Some(phase) = u.timer.tick(now) {
            u.completed(phase);
        }
        if let Some(delay) = next_tick(&u.timer, now) {
            let weak = Rc::downgrade(ui);
            u.tick_source = Some(glib::timeout_add_local_once(delay, move || {
                if let Some(ui) = weak.upgrade() {
                    ui.borrow_mut().tick_source = None;
                    refresh(&ui);
                }
            }));
        }
        u.render(now);
    }
    pomodoro::sync_overlays(ui);
}

/// Phím tắt/menu "đổi tiếp" và "bật/tắt" tuỳ trạng thái hiện tại: quy về lệnh cụ thể.
fn resolve(ui: &Shared, command: Command) -> Command {
    let u = ui.borrow();
    match command {
        Command::PowerCycle => {
            use qkit::helper_proto::PowerMode::{Balanced, Eco, Performance};
            Command::Power(match u.power.as_ref().and_then(|p| p.mode) {
                Some(Eco) => Balanced,
                Some(Balanced) => Performance,
                _ => Eco,
            })
        }
        Command::HotspotToggle => {
            if u.hotspot.as_ref().is_some_and(|h| h.active) {
                Command::HotspotOff
            } else {
                let names = u.hotspots.names();
                let last = u.hotspots.last.as_ref().and_then(|l| names.iter().position(|n| n == l));
                Command::HotspotOn(last.unwrap_or(0))
            }
        }
        other => other,
    }
}

pub(crate) fn dispatch(ui: &Shared, command: Command) {
    let command = resolve(ui, command);
    if matches!(command, Command::Show | Command::Page(_)) {
        // Làm mới số liệu ngay khi mở, khỏi chờ nhịp đo kế tiếp.
        glib::idle_add_local_once({
            let ui = ui.clone();
            move || monitor_tick(&ui)
        });
    }
    if matches!(command, Command::Reset) && ui.borrow().fallback.is_some() {
        pomodoro::reset_dialog(ui);
        return;
    }
    {
        let mut u = ui.borrow_mut();
        let now = Instant::now();
        let before = u.timer.phase;
        let done = match command {
            Command::Show | Command::Page(_) => {
                let page = if let Command::Page(p) = command {
                    p
                } else {
                    Page::Overview
                };
                if u.fallback.is_none() {
                    u.fallback = Some(Fallback::new(&u.app, ui, "", false, page));
                } else if let Some(f) = &u.fallback {
                    f.select(page);
                }
                u.present_fallback();
                None
            }
            // Quạt/Cooler Boost chỉ có trên laptop MSI: máy khác bỏ qua, không báo lỗi.
            Command::FanStep(_) | Command::FanProfile(_) | Command::CoolerBoost
                if !qkit::sys::Hardware::get().msi =>
            {
                return;
            }
            Command::MusicVolume(_) | Command::FanStep(_) | Command::PowerStep(_) => {
                drop(u);
                quick::command(ui, command);
                return;
            }
            Command::FanProfile(i) => {
                if let Some(p) = u.fans.profiles.get(i).cloned() {
                    actions::apply_curve(ui, Some(p.name), p.ec_values);
                }
                return;
            }
            // Đã quy về lệnh cụ thể ở `resolve`.
            Command::PowerCycle | Command::HotspotToggle => return,
            Command::MusicToggle
            | Command::MusicNext
            | Command::MusicPrev
            | Command::MusicMute
            | Command::MusicStop => {
                drop(u);
                music::command(ui, command);
                return;
            }
            Command::HotspotOn(i) => {
                let name = u.hotspots.names().get(i).cloned();
                if let Some((name, profile)) =
                    name.and_then(|n| u.hotspots.profiles.get(&n).cloned().map(|p| (n, p)))
                {
                    u.hotspot_busy = true;
                    let chosen = name.clone();
                    actions::helper_call(
                        ui,
                        Request::Hotspot(HotspotCmd::On {
                            name,
                            profile: Box::new(profile),
                        }),
                        Duration::from_secs(90),
                        move |ui, r| {
                            if let Ok(mut u) = ui.try_borrow_mut() {
                                u.hotspot_busy = false;
                                if r.is_ok() {
                                    u.hotspots.last = Some(chosen);
                                    u.hotspots.save();
                                }
                            }
                        },
                    );
                }
                return;
            }
            Command::HotspotOff => {
                u.hotspot_busy = true;
                actions::helper_call(
                    ui,
                    Request::Hotspot(HotspotCmd::Off),
                    Duration::from_secs(30),
                    |ui, _| {
                        if let Ok(mut u) = ui.try_borrow_mut() {
                            u.hotspot_busy = false;
                        }
                    },
                );
                return;
            }
            Command::CoolerBoost => {
                let on = u
                    .ec
                    .as_ref()
                    .and_then(|e| e.as_ref().ok())
                    .is_some_and(|e| e.cooler);
                actions::set_cooler(ui, !on);
                return;
            }
            Command::Power(mode) => {
                actions::helper_call(
                    ui,
                    Request::PowerMode(mode),
                    Duration::from_secs(20),
                    |_, _| {},
                );
                return;
            }
            Command::Gpu(mode) => {
                // `u` đang mượn mut: gửi thông báo/gọi helper sau khi nhả (tránh panic RefCell).
                let ui = ui.clone();
                glib::idle_add_local_once(move || {
                    actions::notify(
                        &ui,
                        "gpu",
                        tr!("QKit: switching GPU"),
                        tr!("Ubuntu is updating the initramfs and loading the driver; this can take 1-3 minutes."),
                    );
                    actions::helper_call(&ui, Request::Gpu(mode), Duration::from_secs(660), |ui, r| {
                        if let Ok(msg) = r {
                            actions::notify(ui, "gpu", tr!("QKit: GPU switched"), msg);
                        }
                    });
                });
                return;
            }
            Command::Shortcut => {
                screenshot::open_shortcut(&u.app, None);
                return;
            }
            Command::Screenshot => {
                if !u.capturing {
                    u.capturing = true;
                    if let Some(window) = u.fallback_window() {
                        window.hide();
                    }
                    let ui = ui.clone();
                    screenshot::start(u.app.clone(), move || {
                        ui.borrow_mut().capturing = false;
                        ui.borrow().present_fallback();
                        refresh(&ui);
                    });
                }
                return;
            }
            Command::Quit => {
                // Thoát QKit thì tắt luôn hotspot đang phát (helper dọn ap0, NAT, UFW).
                if u.hotspot.as_ref().is_some_and(|h| h.active) {
                    let _ = qkit::helper_proto::command(
                        &Request::Hotspot(HotspotCmd::Off),
                        Duration::from_secs(15),
                    );
                }
                u.music.halt();
                u.close_overlays();
                u.app.quit();
                return;
            }
            Command::Toggle => u.timer.toggle(now),
            Command::Snooze => u.timer.snooze_break(now),
            Command::Break => {
                if u.timer.phase == Phase::Focus {
                    u.timer.break_now(now)
                } else {
                    u.timer.skip_break(now)
                }
            }
            Command::TrayOffline => {
                if u.fallback.is_none() {
                    u.fallback = Some(Fallback::new(
                        &u.app,
                        ui,
                        tr!("The tray lost its connection. Keep this window open to control QKit."),
                        true,
                        Page::Pomodoro,
                    ));
                }
                u.present_fallback();
                None
            }
            Command::TrayOnline => {
                if let Some(fallback) = u.fallback.take() {
                    fallback.window.destroy();
                }
                None
            }
            Command::Reset => {
                u.reset_pending = true;
                None
            }
            Command::CancelReset => {
                u.reset_pending = false;
                None
            }
            Command::ConfirmReset => {
                if u.reset_pending {
                    pomodoro::restart_cycle(&mut u.timer, now);
                    u.reset_pending = false;
                    u.overlay_dismissed = false;
                }
                None
            }
            Command::Set(field, value) => {
                let mut settings = u.timer.settings.clone();
                match field {
                    tray::DurationField::Focus => settings.focus_minutes = value,
                    tray::DurationField::ShortBreak => settings.short_break_minutes = value,
                    tray::DurationField::LongBreak => settings.long_break_minutes = value,
                    tray::DurationField::Sessions => settings.sessions = value,
                }
                u.save_menu_settings(settings);
                None
            }
            Command::ToggleFlag(flag) => {
                let mut settings = u.timer.settings.clone();
                match flag {
                    tray::Flag::Overlay => settings.break_overlay = !settings.break_overlay,
                    tray::Flag::Login => settings.launch_on_login = !settings.launch_on_login,
                }
                u.save_menu_settings(settings);
                None
            }
        };
        if before != u.timer.phase {
            u.overlay_dismissed = false;
            u.close_overlays();
        }
        if let Some(phase) = done {
            u.completed(phase);
        }
    }
    refresh(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_wakes_on_display_boundaries_without_drift() {
        let mut timer = Timer::new(Settings::default()).unwrap();
        let start = Instant::now();
        timer.toggle(start);
        assert_eq!(next_tick(&timer, start), Some(Duration::from_secs(1)));
        // A late callback must not shift all subsequent display updates.
        let late = start + Duration::from_millis(2_350);
        assert_eq!(next_tick(&timer, late), Some(Duration::from_millis(650)));
        let expiry = start + Duration::from_secs(25 * 60);
        let last = expiry - Duration::from_micros(50);
        assert_eq!(next_tick(&timer, last), Some(Duration::from_millis(1)));
        assert_eq!(timer.tick(expiry), Some(Phase::Focus));
        assert_eq!(next_tick(&timer, expiry), Some(Duration::from_secs(1)));
    }

    #[test]
    fn inactive_timer_sleeps_and_resume_preserves_fractional_time() {
        let mut timer = Timer::new(Settings::default()).unwrap();
        let start = Instant::now();
        assert_eq!(next_tick(&timer, start), None);
        timer.toggle(start);
        timer.toggle(start + Duration::from_millis(250));
        let later = start + Duration::from_secs(90);
        assert_eq!(next_tick(&timer, later), None);
        timer.toggle(later);
        assert_eq!(next_tick(&timer, later), Some(Duration::from_millis(750)));
    }
}
