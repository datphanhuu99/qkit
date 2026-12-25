use super::{
    Shared, dispatch,
    widgets::{column, label},
};
use crate::{pomodoro, settings, tray::Command};
use gtk::{glib, prelude::*};
use std::rc::Rc;

pub(super) struct Fallback {
    pub window: gtk::ApplicationWindow,
    pub panel: pomodoro::Panel,
    pub status: gtk::Label,
}

impl Fallback {
    pub fn new(app: &gtk::Application, ui: &Shared, message: &str, quit_on_close: bool) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("QKit")
            .default_width(400)
            .resizable(false)
            .build();
        let outer = column(20);
        outer.add_css_class("app-content");
        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let name = label("QKit", "title");
        name.set_hexpand(true);
        name.set_halign(gtk::Align::Start);
        heading.append(&name);
        let settings_button = gtk::Button::with_label("Settings");
        let capture = gtk::Button::from_icon_name("camera-photo-symbolic");
        capture.set_tooltip_text(Some("Take screenshot…"));
        heading.append(&capture);
        heading.append(&settings_button);
        outer.append(&heading);
        outer.append(&label(
            "A little focus. A little breathing room.",
            "caption",
        ));
        let panel = pomodoro::Panel::append_to(&outer);
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let reset = gtk::Button::with_label("Reset cycle…");
        reset.set_hexpand(true);
        let quit = gtk::Button::with_label("Quit");
        footer.append(&reset);
        footer.append(&quit);
        outer.append(&footer);
        let status = label(message, "caption");
        status.set_wrap(true);
        status.set_max_width_chars(42);
        outer.append(&status);
        window.set_child(Some(&outer));
        let buttons = [
            (capture, Command::Screenshot),
            (panel.primary.clone(), Command::Toggle),
            (panel.break_button.clone(), Command::Break),
            (reset, Command::Reset),
            (quit, Command::Quit),
        ];
        for (button, command) in buttons {
            let weak = Rc::downgrade(ui);
            button.connect_clicked(move |_| {
                if let Some(ui) = weak.upgrade() {
                    dispatch(&ui, command);
                }
            });
        }
        let weak = Rc::downgrade(ui);
        settings_button.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                settings::open(&ui);
            }
        });
        let weak = Rc::downgrade(ui);
        window.connect_close_request(move |_| {
            if let Some(ui) = weak.upgrade() {
                if quit_on_close {
                    ui.borrow().app.quit();
                } else if let Ok(mut u) = ui.try_borrow_mut() {
                    // Cửa sổ mở từ icon: đóng là bỏ, tiến trình vẫn chạy ở thanh trên.
                    u.fallback = None;
                }
            }
            glib::Propagation::Proceed
        });
        Self {
            window,
            panel,
            status,
        }
    }
}
