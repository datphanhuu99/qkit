//! Gọi helper từ giao diện: chạy ở luồng nền, kết quả quay về luồng GTK; lỗi hiện ở banner + thông báo.
use super::Shared;
use gtk::{gio, glib, prelude::*};
use qkit::helper_proto::{Request, command};
use std::{rc::Rc, time::Duration};

pub(crate) fn notify(ui: &Shared, id: &str, title: &str, body: &str) {
    let n = gio::Notification::new(title);
    n.set_body(Some(body));
    ui.borrow().app.send_notification(Some(id), &n);
}

/// Gửi `request`; xong thì gọi `done(ui, kết quả)`. Cửa sổ mở thì lỗi hiện ở banner, đóng thì thành thông báo.
pub(crate) fn helper_call(
    ui: &Shared,
    request: Request,
    wait: Duration,
    done: impl FnOnce(&Shared, &Result<String, String>) + 'static,
) {
    let weak = Rc::downgrade(ui);
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || command(&request, wait))
            .await
            .unwrap_or_else(|_| Err("lệnh bị ngắt".into()));
        let Some(ui) = weak.upgrade() else { return };
        match &r {
            Err(e) => {
                let open = ui.borrow().window_open();
                if open {
                    ui.borrow().set_status(e);
                } else {
                    notify(&ui, "helper-error", "QKit", e);
                }
            }
            Ok(_) => ui.borrow().set_status(""),
        }
        done(&ui, &r);
        super::monitor::refresh_state(&ui);
    });
}
