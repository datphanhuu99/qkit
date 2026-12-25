//! Các trang của cửa sổ QKit. Mỗi trang trả về widget + hàm `update` (chỉ đọc `Ui`, gọi mỗi lần đo).
//! Quy tắc: `update` không được đặt giá trị điều khiển có handler `borrow_mut` lên `Ui` (sẽ panic).
mod battery;
mod fan;
mod hotspot;
mod misc;
mod music;
mod overview;
mod perf;

use super::{Shared, Ui};
use crate::tray::Page;
use gtk::prelude::*;

pub(crate) type Update = Box<dyn Fn(&Ui)>;
pub(crate) struct PageUi {
    pub root: gtk::Widget,
    pub update: Option<Update>,
    pub panel: Option<crate::pomodoro::Panel>,
}

pub(crate) fn build(page: Page, ui: &Shared) -> PageUi {
    match page {
        Page::Overview => overview::build(),
        Page::Perf => perf::build(ui),
        Page::Fan => fan::build(ui),
        Page::Hotspot => hotspot::build(ui),
        Page::Music => music::build(ui),
        Page::Battery => battery::build(ui),
        Page::Pomodoro => misc::pomodoro(ui),
        Page::Screenshot => misc::screenshot(ui),
        Page::Settings => misc::settings(ui),
    }
}

/// Bọc nội dung trang trong ô cuộn (cửa sổ nhỏ vẫn dùng được).
pub(crate) fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::Widget {
    let s = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .hexpand(true)
        .vexpand(true)
        .build();
    s.set_child(Some(child));
    s.upcast()
}
