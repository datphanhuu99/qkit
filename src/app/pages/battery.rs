//! Trang Pin: ngưỡng sạc 50-100% (ghi EC 0xef qua helper).
use qkit::tr;
use super::{PageUi, scrolled};
use crate::app::{
    Shared, Ui, actions,
    widgets::{column, label, page_shell},
};
use gtk::prelude::*;
use qkit::hw::ec::{BATTERY_MAX, BATTERY_MIN};
use std::{cell::Cell, rc::Rc};

pub(super) fn build(ui: &Shared) -> PageUi {
    let page = page_shell(
        tr!("Battery"),
        tr!("Limit the charge level to make the battery last longer. Charging stops at this threshold."),
    );
    let card = column(12);
    card.add_css_class("qk-card");
    card.set_width_request(520);
    card.set_halign(gtk::Align::Start);
    let current = label(tr!("Current limit: …"), "qk-tile-value");
    current.set_halign(gtk::Align::Start);
    card.append(&current);
    let scale = gtk::Scale::with_range(
        gtk::Orientation::Horizontal,
        f64::from(BATTERY_MIN),
        f64::from(BATTERY_MAX),
        5.,
    );
    scale.set_draw_value(false);
    scale.set_value(80.);
    for m in [50., 60., 70., 80., 90., 100.] {
        scale.add_mark(m, gtk::PositionType::Bottom, Some(&format!("{m:.0}")));
    }
    card.append(&scale);
    let pending = label(tr!("Will set: 80%"), "qk-dim");
    pending.set_halign(gtk::Align::Start);
    scale.connect_value_changed({
        let pending = pending.clone();
        move |s| pending.set_label(&tr!("Will set: {}%", format!("{:.0}", s.value())))
    });
    card.append(&pending);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let apply = gtk::Button::with_label(tr!("Apply"));
    apply.add_css_class("suggested-action");
    row.append(&apply);
    for p in [60u8, 80, 100] {
        let b = gtk::Button::with_label(&format!("{p}%"));
        let (weak, scale) = (Rc::downgrade(ui), scale.clone());
        b.connect_clicked(move |_| {
            scale.set_value(f64::from(p));
            if let Some(ui) = weak.upgrade() {
                actions::set_battery(&ui, p);
            }
        });
        row.append(&b);
    }
    card.append(&row);
    let note = label("", "qk-dim");
    note.set_wrap(true);
    note.set_halign(gtk::Align::Start);
    card.append(&note);
    page.append(&card);
    let weak = Rc::downgrade(ui);
    let s = scale.clone();
    apply.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            actions::set_battery(&ui, s.value().round() as u8);
        }
    });
    let synced = Rc::new(Cell::new(false));
    let update = move |u: &Ui| match &u.ec {
        Some(Ok(e)) => {
            current.set_label(&tr!("Current limit: {}%", e.battery));
            // Đặt thanh trượt theo EC một lần, để không giành chuột của người dùng.
            if !synced.replace(true) {
                scale.set_value(f64::from(e.battery));
            }
            note.set_label("");
        }
        _ => note.set_label(tr!("The helper is needed to read and change the charge limit (make install-helper).")),
    };
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(update)),
        panel: None,
    }
}
