use gtk::{glib, prelude::*};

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

fn is_editing(window: &impl IsA<gtk::Window>) -> Option<gtk::Widget> {
    let focus = GtkWindowExt::focus(window)?;
    (focus.is::<gtk::Text>() || focus.is::<gtk::TextView>()).then_some(focus)
}

/// Gắn vào mọi cửa sổ có ô nhập: bấm bất kỳ đâu ngoài ô (nền, nút, thanh tiêu đề, thanh bên) hoặc Esc/Enter
/// thì chốt giá trị và bỏ focus ngay (ô nhập không "giữ" focus mãi). Chạy ở pha capture trên chính cửa sổ.
pub(crate) fn release_focus_on_outside_click(window: &impl IsA<gtk::Window>) {
    let win: gtk::Window = window.clone().upcast();
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let w = win.clone();
    click.connect_pressed(move |_, _, x, y| {
        let Some(focus) = is_editing(&w) else {
            return;
        };
        // Ô nhập (Text) nằm trong Entry/SpinButton: bấm vào cả widget cha cũng là "bên trong".
        let editable = focus.parent().filter(|p| p.is::<gtk::Editable>()).unwrap_or_else(|| focus.clone());
        let inside = w
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_some_and(|p| p == editable || p.is_ancestor(&editable));
        if !inside {
            GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
        }
    });
    win.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let w = win.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        use gtk::gdk::Key;
        let Some(focus) = is_editing(&w) else {
            return glib::Propagation::Proceed;
        };
        match key {
            Key::Escape => {
                GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
                glib::Propagation::Stop
            }
            // Enter: để ô tự chốt (activate) rồi mới bỏ focus; TextView xuống dòng nên bỏ qua.
            Key::Return | Key::KP_Enter if focus.is::<gtk::Text>() => {
                let w = w.clone();
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    GtkWindowExt::set_focus(&w, gtk::Widget::NONE);
                    glib::ControlFlow::Break
                });
                glib::Propagation::Proceed
            }
            _ => glib::Propagation::Proceed,
        }
    });
    win.add_controller(keys);
}
