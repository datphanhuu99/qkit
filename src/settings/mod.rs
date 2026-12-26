use qkit::tr;
mod config;
pub(crate) use config::{APP_ID, load, load_language, save, save_language};

use crate::{
    app::{
        Shared,
        widgets::{column, label, release_focus_on_outside_click},
    },
    screenshot,
};
use gtk::{glib, prelude::*};
use qkit::Settings;
use std::rc::Rc;

pub(crate) fn open(ui: &Shared) {
    let u = ui.borrow();
    if let Some(w) = &u.settings_window {
        w.present();
        return;
    }
    let Some(parent) = u.fallback_window() else {
        return;
    };
    let w = gtk::Window::builder()
        .application(&u.app)
        .transient_for(parent)
        .title(tr!("QKit settings"))
        .modal(true)
        .default_width(420)
        .resizable(false)
        .build();
    let settings = u.timer.settings.clone();
    drop(u);
    let content = column(16);
    content.add_css_class("app-content");
    content.append(&label(tr!("Make time for yourself"), "title"));
    let grid = gtk::Grid::builder()
        .column_spacing(20)
        .row_spacing(12)
        .build();
    let mut spins = vec![];
    for (i, (text, value, maximum)) in [
        (tr!("Focus (minutes)"), settings.focus_minutes, 180),
        (tr!("Short break (minutes)"), settings.short_break_minutes, 180),
        (tr!("Long break (minutes)"), settings.long_break_minutes, 180),
        (tr!("Focus sessions per long break"), settings.sessions, 12),
    ]
    .into_iter()
    .enumerate()
    {
        let l = gtk::Label::new(Some(text));
        l.set_halign(gtk::Align::Start);
        let spin = gtk::SpinButton::with_range(1., maximum as f64, 1.);
        spin.set_value(value as f64);
        spin.set_hexpand(true);
        l.set_mnemonic_widget(Some(&spin));
        spin.set_tooltip_text(Some(text));
        grid.attach(&l, 0, i as i32, 1, 1);
        grid.attach(&spin, 1, i as i32, 1, 1);
        spins.push(spin);
    }
    content.append(&grid);
    let overlay = gtk::CheckButton::with_label(tr!("Full-screen reminders during breaks"));
    overlay.set_active(settings.break_overlay);
    let login = gtk::CheckButton::with_label(tr!("Launch at login"));
    login.set_active(settings.launch_on_login);
    content.append(&overlay);
    content.append(&login);
    let shortcut = gtk::Button::with_label(tr!("Screenshot shortcut…"));
    let parent = w.downgrade();
    shortcut.connect_clicked(move |_| {
        if let Some(w) = parent.upgrade() {
            screenshot::open_shortcut(&w.application().unwrap(), Some(&w));
        }
    });
    content.append(&shortcut);
    let hint = label(
        tr!("Active and paused sessions keep their remaining time."),
        "caption",
    );
    hint.set_wrap(true);
    content.append(&hint);
    let error = label("", "status");
    error.set_wrap(true);
    content.append(&error);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(tr!("Cancel"));
    let save = gtk::Button::with_label(tr!("Save settings"));
    save.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&save);
    content.append(&buttons);
    w.set_child(Some(&content));
    release_focus_on_outside_click(&w);
    let window = w.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(w) = window.upgrade() {
            w.close();
        }
    });
    let weak = Rc::downgrade(ui);
    let window = w.downgrade();
    save.connect_clicked(move |_| {
        let Some(window) = window.upgrade() else {
            return;
        };
        for spin in &spins {
            spin.update();
        }
        let settings = Settings {
            focus_minutes: spins[0].value_as_int() as u32,
            short_break_minutes: spins[1].value_as_int() as u32,
            long_break_minutes: spins[2].value_as_int() as u32,
            sessions: spins[3].value_as_int() as u32,
            auto_advance: true,
            break_overlay: overlay.is_active(),
            launch_on_login: login.is_active(),
        };
        if let Err(e) = config::save(&settings) {
            error.set_label(&e);
            return;
        }
        if let Some(ui) = weak.upgrade() {
            {
                let mut u = ui.borrow_mut();
                u.timer
                    .apply_settings(settings)
                    .expect("validated settings");
                u.set_status(tr!("Settings saved"));
            }
            crate::app::refresh(&ui);
        }
        window.close();
    });
    let weak = Rc::downgrade(ui);
    w.connect_close_request(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.borrow_mut().settings_window = None;
        }
        glib::Propagation::Proceed
    });
    ui.borrow_mut().settings_window = Some(w.clone());
    w.present();
}
