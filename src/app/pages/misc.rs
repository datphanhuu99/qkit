//! Các trang nhỏ: Pomodoro, Chụp ảnh, Cài đặt, và trang chờ tính năng.
use super::{PageUi, scrolled};
use crate::{
    app::{
        Shared, dispatch,
        widgets::{column, label, page_shell},
    },
    pomodoro, settings,
    tray::{
        Command, Page,
        config::{Icons, ThermalLabel},
    },
};
use gtk::prelude::*;
use std::rc::Rc;

fn button(text: &str, ui: &Shared, command: Command) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    let weak = Rc::downgrade(ui);
    b.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            dispatch(&ui, command);
        }
    });
    b
}

pub(super) fn pomodoro(ui: &Shared) -> PageUi {
    let page = page_shell("Pomodoro", "Một chút tập trung, một chút nghỉ ngơi.");
    let body = column(12);
    body.set_halign(gtk::Align::Start);
    body.set_width_request(380);
    let panel = pomodoro::Panel::append_to(&body);
    for (b, c) in [
        (panel.primary.clone(), Command::Toggle),
        (panel.break_button.clone(), Command::Break),
    ] {
        let weak = Rc::downgrade(ui);
        b.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                dispatch(&ui, c);
            }
        });
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&button("Đặt lại chu kỳ…", ui, Command::Reset));
    let settings_button = gtk::Button::with_label("Thời lượng…");
    let weak = Rc::downgrade(ui);
    settings_button.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            settings::open(&ui);
        }
    });
    row.append(&settings_button);
    body.append(&row);
    page.append(&body);
    PageUi {
        root: scrolled(&page),
        update: None,
        panel: Some(panel),
    }
}

pub(super) fn screenshot(ui: &Shared) -> PageUi {
    let page = page_shell(
        "Chụp ảnh",
        "Chụp màn hình rồi chú thích, cắt, xuất ra file hoặc clipboard.",
    );
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let go = button("Chụp ảnh…", ui, Command::Screenshot);
    go.add_css_class("suggested-action");
    row.append(&go);
    row.append(&button("Phím tắt…", ui, Command::Shortcut));
    row.set_halign(gtk::Align::Start);
    page.append(&row);
    PageUi {
        root: scrolled(&page),
        update: None,
        panel: None,
    }
}

pub(super) fn soon(page_id: Page) -> PageUi {
    let page = page_shell(page_id.title(), "Tính năng này sẽ có trong bản kế tiếp.");
    PageUi {
        root: scrolled(&page),
        update: None,
        panel: None,
    }
}

fn section(title: &str) -> gtk::Box {
    let b = column(10);
    b.add_css_class("qk-card");
    let t = label(title, "qk-tile-title");
    t.set_halign(gtk::Align::Start);
    b.append(&t);
    b
}

fn labelled(text: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let l = gtk::Label::new(Some(text));
    l.set_hexpand(true);
    l.set_halign(gtk::Align::Start);
    row.append(&l);
    row.append(w);
    row
}

pub(super) fn settings(ui: &Shared) -> PageUi {
    let page = page_shell("Cài đặt", "Icon trên thanh trên, cảnh báo nhiệt.");
    let prefs = ui.try_borrow().map(|u| u.prefs).unwrap_or_default();

    let icons = section("ICON TRÊN THANH TRÊN");
    type Setter = fn(&mut Icons, bool);
    let items: [(&str, bool, Setter); 6] = [
        ("Nhiệt độ / CPU", prefs.thermal, |p, v| p.thermal = v),
        ("Chế độ hiệu năng", prefs.power, |p, v| p.power = v),
        ("Quạt", prefs.fan, |p, v| p.fan = v),
        ("Hotspot (khi bật)", prefs.hotspot, |p, v| p.hotspot = v),
        ("Nhạc (khi phát)", prefs.music, |p, v| p.music = v),
        ("Mở QKit [Q]", prefs.launcher, |p, v| p.launcher = v),
    ];
    for (text, on, set) in items {
        let c = gtk::CheckButton::with_label(text);
        c.set_active(on);
        let weak = Rc::downgrade(ui);
        c.connect_toggled(move |c| {
            if let Some(ui) = weak.upgrade()
                && let Ok(mut u) = ui.try_borrow_mut()
            {
                let mut p = u.prefs;
                set(&mut p, c.is_active());
                u.set_prefs(p);
            }
        });
        icons.append(&c);
    }
    let labels = gtk::DropDown::from_strings(&[
        "Nhiệt + CPU (44° 2%)",
        "Chỉ nhiệt (44°)",
        "Chỉ CPU (2%)",
        "Không chữ",
    ]);
    labels.set_selected(match prefs.thermal_label {
        ThermalLabel::Both => 0,
        ThermalLabel::Temp => 1,
        ThermalLabel::Cpu => 2,
        ThermalLabel::None => 3,
    });
    let weak = Rc::downgrade(ui);
    labels.connect_selected_notify(move |d| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.thermal_label = [
                ThermalLabel::Both,
                ThermalLabel::Temp,
                ThermalLabel::Cpu,
                ThermalLabel::None,
            ][d.selected().min(3) as usize];
            u.set_prefs(p);
        }
    });
    icons.append(&labelled("Chữ cạnh icon nhiệt", &labels));

    let alert = section("CẢNH BÁO NHIỆT");
    let sw = gtk::Switch::builder()
        .active(prefs.alert)
        .valign(gtk::Align::Center)
        .build();
    let weak = Rc::downgrade(ui);
    sw.connect_active_notify(move |s| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.alert = s.is_active();
            u.set_prefs(p);
        }
    });
    alert.append(&labelled("Bật cảnh báo", &sw));
    let spin = gtk::SpinButton::with_range(60., 105., 1.);
    spin.set_value(f64::from(prefs.alert_temp));
    let weak = Rc::downgrade(ui);
    spin.connect_value_changed(move |s| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.alert_temp = s.value() as u32;
            u.set_prefs(p);
        }
    });
    alert.append(&labelled("Cảnh báo khi CPU từ (°C)", &spin));
    let boost = gtk::CheckButton::with_label("Tự bật Cooler Boost khi nóng (cần helper)");
    boost.set_active(prefs.alert_boost);
    let weak = Rc::downgrade(ui);
    boost.connect_toggled(move |c| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.alert_boost = c.is_active();
            u.set_prefs(p);
        }
    });
    alert.append(&boost);

    let body = column(12);
    body.set_halign(gtk::Align::Start);
    body.set_width_request(460);
    body.append(&icons);
    body.append(&alert);
    page.append(&body);
    PageUi {
        root: scrolled(&page),
        update: None,
        panel: None,
    }
}
