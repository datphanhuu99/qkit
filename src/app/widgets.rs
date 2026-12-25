use gtk::prelude::*;

pub(crate) fn label(text: &str, class: &str) -> gtk::Label {
    let w = gtk::Label::new(Some(text));
    w.add_css_class(class);
    w
}
pub(crate) fn column(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}
pub(crate) fn margins(w: &impl IsA<gtk::Widget>, amount: i32) {
    w.set_margin_top(amount);
    w.set_margin_bottom(amount);
    w.set_margin_start(amount);
    w.set_margin_end(amount);
}

/// Ô số liệu: tiêu đề nhỏ, giá trị lớn, ghi chú.
pub(crate) struct Tile {
    pub root: gtk::Box,
    pub value: gtk::Label,
    pub sub: gtk::Label,
}
impl Tile {
    pub(crate) fn new(title: &str) -> Self {
        let root = column(4);
        root.add_css_class("qk-card");
        root.set_hexpand(true);
        let value = label("—", "qk-tile-value");
        let sub = label("", "qk-tile-sub");
        for l in [&value, &sub] {
            l.set_halign(gtk::Align::Start);
        }
        let t = label(title, "qk-tile-title");
        t.set_halign(gtk::Align::Start);
        root.append(&t);
        root.append(&value);
        root.append(&sub);
        Self { root, value, sub }
    }
    /// Đặt giá trị; `level`: "", "warn" hoặc "bad" (đổi màu chữ).
    pub(crate) fn set(&self, value: &str, sub: &str, level: &str) {
        self.value.set_label(value);
        self.sub.set_label(sub);
        for c in ["warn", "bad"] {
            self.value.remove_css_class(c);
        }
        if !level.is_empty() {
            self.value.add_css_class(level);
        }
    }
}

/// Khung trang: tiêu đề + mô tả ngắn, nội dung nối tiếp bên dưới.
pub(crate) fn page_shell(title: &str, subtitle: &str) -> gtk::Box {
    let page = column(16);
    page.add_css_class("qk-page");
    page.append(&label(title, "qk-h1"));
    if !subtitle.is_empty() {
        let s = label(subtitle, "qk-dim");
        s.set_halign(gtk::Align::Start);
        s.set_wrap(true);
        page.append(&s);
    }
    if let Some(first) = page.first_child() {
        first.set_halign(gtk::Align::Start);
    }
    page
}
