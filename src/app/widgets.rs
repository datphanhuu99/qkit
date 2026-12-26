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
