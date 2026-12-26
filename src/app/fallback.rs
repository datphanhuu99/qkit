//! Cửa sổ chính QKit: thanh bên (dark) + các trang. Cũng là cửa sổ dự phòng khi thanh trên mất.
use qkit::tr;
use super::{
    Shared, dispatch,
    pages::{self, Update},
    widgets::{column, label, release_focus_on_outside_click},
};
use crate::{
    pomodoro,
    tray::{Command, Page},
};
use gtk::{glib, prelude::*};
use std::rc::Rc;

pub(super) struct Fallback {
    pub window: gtk::ApplicationWindow,
    pub panel: pomodoro::Panel,
    banner: gtk::Label,
    list: gtk::ListBox,
    pages: Rc<Vec<Update>>,
}

impl Fallback {
    pub fn new(
        app: &gtk::Application,
        ui: &Shared,
        message: &str,
        quit_on_close: bool,
        start: Page,
    ) -> Self {
        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title("QKit")
            .default_width(980)
            .default_height(660)
            .build();
        window.add_css_class("qk-win");

        let side = column(4);
        side.add_css_class("qk-side");
        side.set_width_request(200);
        let brand = label("QKit", "qk-brand");
        brand.set_halign(gtk::Align::Start);
        side.append(&brand);
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.set_vexpand(true);
        side.append(&list);
        let quit = gtk::Button::with_label(tr!("Quit QKit"));
        quit.add_css_class("flat");
        side.append(&quit);

        let stack = gtk::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        let mut updates = vec![];
        let mut panel = None;
        for page in Page::visible() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.append(&gtk::Image::from_icon_name(page.icon()));
            row.append(&gtk::Label::new(Some(page.title())));
            list.append(&row);
            let built = pages::build(page, ui);
            stack.add_named(&built.root, Some(page.title()));
            updates.extend(built.update);
            panel = panel.or(built.panel);
        }
        let weak_stack = stack.downgrade();
        list.connect_row_selected(move |_, row| {
            if let (Some(row), Some(stack)) = (row, weak_stack.upgrade())
                && let Some(page) = Page::visible().get(row.index() as usize).copied()
            {
                stack.set_visible_child_name(page.title());
            }
        });

        let banner = label(message, "qk-banner");
        banner.set_wrap(true);
        banner.set_halign(gtk::Align::Start);
        banner.set_visible(!message.is_empty());
        let content = column(0);
        let wrap = column(8);
        wrap.set_margin_start(28);
        wrap.set_margin_end(28);
        wrap.set_margin_top(12);
        wrap.append(&banner);
        content.append(&wrap);
        content.append(&stack);

        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.append(&side);
        root.append(&content);
        window.set_child(Some(&root));
        release_focus_on_outside_click(&window);

        let weak = Rc::downgrade(ui);
        quit.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                dispatch(&ui, Command::Quit);
            }
        });
        let weak = Rc::downgrade(ui);
        window.connect_close_request(move |_| {
            if let Some(ui) = weak.upgrade() {
                if quit_on_close {
                    ui.borrow().app.quit();
                } else if let Ok(mut u) = ui.try_borrow_mut() {
                    // Cửa sổ mở từ icon: đóng là bỏ (giải phóng GTK), tiến trình vẫn chạy ở thanh trên.
                    u.fallback = None;
                }
            }
            glib::Propagation::Proceed
        });
        let this = Self {
            window,
            panel: panel.expect("the Pomodoro page always exists"),
            banner,
            list,
            pages: Rc::new(updates),
        };
        this.select(start);
        this
    }

    pub fn select(&self, page: Page) {
        if let Some(row) = self.list.row_at_index(page_index(page)) {
            self.list.select_row(Some(&row));
        }
    }

    pub fn set_message(&self, message: &str) {
        self.banner.set_label(message);
        self.banner.set_visible(!message.is_empty());
    }

    pub fn pages(&self) -> Rc<Vec<Update>> {
        self.pages.clone()
    }
}

fn page_index(page: Page) -> i32 {
    Page::visible().iter().position(|p| *p == page).unwrap_or(0) as i32
}
