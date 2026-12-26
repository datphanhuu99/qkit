//! Điều khiển nhanh từ icon trên thanh (cuộn chuột): âm lượng, profile quạt, chế độ power.
//! Quạt/power chờ người dùng ngừng cuộn một chút rồi mới gửi helper (nhãn icon hiện giá trị đang chọn).
use super::{Shared, actions, music};
use crate::tray::Command;
use gtk::glib;
use qkit::helper_proto::{PowerMode, Request};
use std::time::{Duration, Instant};

const SETTLE: Duration = Duration::from_millis(1000);
const FLASH: Duration = Duration::from_secs(3);
const VOLUME_STEP: i32 = 5;

#[derive(Default)]
pub(crate) struct Quick {
    pub(crate) vol_flash: Option<Instant>,
    pub(crate) power: Option<PowerMode>,
    pub(crate) fan: Option<usize>,
    power_timer: Option<glib::SourceId>,
    fan_timer: Option<glib::SourceId>,
}

pub(crate) fn step_volume(cur: u32, d: i32) -> u32 {
    (cur as i32 + d * VOLUME_STEP).clamp(0, 100) as u32
}
/// Đổi profile quạt, quay vòng; chưa có profile đang dùng thì vào đầu/cuối danh sách.
pub(crate) fn step_index(cur: Option<usize>, n: usize, d: i32) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match cur {
        Some(i) => (i as i32 + d).rem_euclid(n as i32) as usize,
        None if d > 0 => 0,
        None => n - 1,
    })
}
/// Eco < Balanced < Performance, dừng ở hai đầu.
pub(crate) fn step_power(cur: Option<PowerMode>, d: i32) -> PowerMode {
    const ORDER: [PowerMode; 3] = [PowerMode::Eco, PowerMode::Balanced, PowerMode::Performance];
    let i = cur.and_then(|m| ORDER.iter().position(|x| *x == m)).unwrap_or(1) as i32;
    ORDER[(i + d).clamp(0, 2) as usize]
}

pub(crate) fn command(ui: &Shared, c: Command) {
    match c {
        Command::MusicVolume(d) => volume(ui, d),
        Command::FanStep(d) => fan(ui, d),
        Command::PowerStep(d) => power(ui, d),
        _ => {}
    }
}

fn volume(ui: &Shared, d: i32) {
    let v = {
        let u = ui.borrow();
        if u.music.list.is_empty() {
            return;
        }
        step_volume(u.music.volume, d)
    };
    music::set_volume(ui, v);
    ui.borrow_mut().quick.vol_flash = Some(Instant::now());
    ui.borrow_mut().sync_hub();
    let ui = ui.clone();
    glib::timeout_add_local_once(FLASH + Duration::from_millis(100), move || {
        if let Ok(mut u) = ui.try_borrow_mut() {
            u.sync_hub();
        }
    });
}

fn fan(ui: &Shared, d: i32) {
    {
        let mut u = ui.borrow_mut();
        let names: Vec<String> = u.fans.profiles.iter().map(|p| p.name.clone()).collect();
        let cur = u.quick.fan.or_else(|| {
            let a = u.active_profile()?;
            names.iter().position(|n| *n == a)
        });
        let Some(next) = step_index(cur, names.len(), d) else { return };
        u.quick.fan = Some(next);
        if let Some(s) = u.quick.fan_timer.take() {
            s.remove();
        }
        let weak = std::rc::Rc::downgrade(ui);
        u.quick.fan_timer = Some(glib::timeout_add_local_once(SETTLE, move || {
            let Some(ui) = weak.upgrade() else { return };
            let p = {
                let mut u = ui.borrow_mut();
                u.quick.fan_timer = None;
                u.quick.fan.take().and_then(|i| u.fans.profiles.get(i).cloned())
            };
            if let Some(p) = p {
                actions::apply_curve(&ui, Some(p.name), p.ec_values);
            }
            ui.borrow_mut().sync_hub();
        }));
        u.sync_hub();
    }
}

fn power(ui: &Shared, d: i32) {
    let mut u = ui.borrow_mut();
    let cur = u.quick.power.or_else(|| u.power.as_ref().and_then(|p| p.mode));
    u.quick.power = Some(step_power(cur, d));
    if let Some(s) = u.quick.power_timer.take() {
        s.remove();
    }
    let weak = std::rc::Rc::downgrade(ui);
    u.quick.power_timer = Some(glib::timeout_add_local_once(SETTLE, move || {
        let Some(ui) = weak.upgrade() else { return };
        let m = {
            let mut u = ui.borrow_mut();
            u.quick.power_timer = None;
            u.quick.power.take()
        };
        if let Some(m) = m {
            actions::helper_call(&ui, Request::PowerMode(m), Duration::from_secs(20), |_, _| {});
        }
        ui.borrow_mut().sync_hub();
    }));
    u.sync_hub();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_clamps() {
        assert_eq!(step_volume(98, 1), 100);
        assert_eq!(step_volume(3, -1), 0);
        assert_eq!(step_volume(50, 1), 55);
    }
    #[test]
    fn fan_wraps() {
        assert_eq!(step_index(Some(2), 3, 1), Some(0));
        assert_eq!(step_index(Some(0), 3, -1), Some(2));
        assert_eq!(step_index(None, 3, 1), Some(0));
        assert_eq!(step_index(None, 3, -1), Some(2));
        assert_eq!(step_index(None, 0, 1), None);
    }
    #[test]
    fn power_stops_at_ends() {
        assert_eq!(step_power(Some(PowerMode::Performance), 1), PowerMode::Performance);
        assert_eq!(step_power(Some(PowerMode::Eco), -1), PowerMode::Eco);
        assert_eq!(step_power(Some(PowerMode::Eco), 1), PowerMode::Balanced);
        assert_eq!(step_power(None, 1), PowerMode::Performance);
    }
}
