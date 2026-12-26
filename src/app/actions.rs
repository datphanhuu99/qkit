//! Gọi helper từ giao diện: chạy ở luồng nền, kết quả quay về luồng GTK; lỗi hiện ở banner + thông báo.
use qkit::tr;
use super::Shared;
use gtk::{gio, glib, prelude::*};
use qkit::helper_proto::{EcCommand, Request, command};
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
            .unwrap_or_else(|_| Err(tr!("command interrupted").into()));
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

/// Áp dụng một đường cong lên EC; thành công thì ghi nhớ profile đang dùng (`name`).
pub(crate) fn apply_curve(ui: &Shared, name: Option<String>, values: Vec<u8>) {
    helper_call(
        ui,
        Request::Ec(EcCommand::Curve(values.clone())),
        Duration::from_secs(5),
        move |ui, r| {
            if r.is_ok()
                && let Ok(mut u) = ui.try_borrow_mut()
            {
                u.fans.active = name;
                u.fans.save();
                if let Some(Ok(e)) = u.ec.as_mut() {
                    e.cooler = values[0] == qkit::hw::ec::COOLER;
                    e.mode = values[0];
                    e.cpu_curve = values[1..8].to_vec();
                    e.gpu_curve = values[8..15].to_vec();
                }
                u.sync_hub();
            }
        },
    );
}

pub(crate) fn set_cooler(ui: &Shared, on: bool) {
    helper_call(
        ui,
        Request::Ec(EcCommand::CoolerBoost(on)),
        Duration::from_secs(5),
        move |ui, r| {
            if r.is_ok()
                && let Ok(mut u) = ui.try_borrow_mut()
            {
                if let Some(Ok(e)) = u.ec.as_mut() {
                    e.cooler = on;
                }
                u.sync_hub();
            }
        },
    );
}

pub(crate) fn set_battery(ui: &Shared, percent: u8) {
    helper_call(
        ui,
        Request::Ec(EcCommand::Battery(percent)),
        Duration::from_secs(5),
        move |ui, r| {
            if r.is_ok()
                && let Ok(mut u) = ui.try_borrow_mut()
                && let Some(Ok(e)) = u.ec.as_mut()
            {
                e.battery = percent;
            }
        },
    );
}
