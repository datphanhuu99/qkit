//! Trang Hiệu năng: 3 thẻ power mode + 3 thẻ GPU.
use super::{PageUi, scrolled};
use crate::{
    app::{
        Shared, Ui, dispatch,
        monitor::{gpu_title, power_title},
        widgets::{column, label, page_shell},
    },
    tray::Command,
};
use gtk::prelude::*;
use qkit::{
    helper_proto::{GpuMode, PowerMode},
    hw::power::describe,
};
use std::rc::Rc;

/// Thẻ bấm được: tiêu đề + mô tả.
fn choice(title: &str, text: &str, ui: &Shared, command: Command) -> gtk::Button {
    let b = gtk::Button::new();
    b.add_css_class("qk-choice");
    b.set_hexpand(true);
    let body = column(6);
    let t = label(title, "qk-choice-title");
    let d = label(text, "qk-dim");
    for l in [&t, &d] {
        l.set_halign(gtk::Align::Start);
        l.set_wrap(true);
        l.set_xalign(0.);
    }
    d.set_max_width_chars(28);
    body.append(&t);
    body.append(&d);
    b.set_child(Some(&body));
    let weak = Rc::downgrade(ui);
    b.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            dispatch(&ui, command);
        }
    });
    b
}

fn gpu_text(g: GpuMode) -> &'static str {
    match g {
        GpuMode::Intel => "Chỉ dùng GPU Intel. Tiết kiệm pin nhất, NVIDIA tắt hẳn.",
        GpuMode::OnDemand => "Intel là mặc định, NVIDIA chỉ bật khi ứng dụng yêu cầu.",
        GpuMode::Nvidia => "Luôn dùng NVIDIA. Mạnh nhất nhưng tốn pin.",
    }
}

pub(super) fn build(ui: &Shared) -> PageUi {
    let page = page_shell(
        "Hiệu năng",
        "Chọn một lần, QKit nhớ và khôi phục sau khi khởi động hoặc ngủ dậy.",
    );
    let modes = [PowerMode::Eco, PowerMode::Balanced, PowerMode::Performance];
    let mode_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    mode_row.set_homogeneous(true);
    let mode_buttons: Vec<_> = modes
        .iter()
        .map(|m| {
            let b = choice(power_title(*m), &describe(*m), ui, Command::Power(*m));
            mode_row.append(&b);
            b
        })
        .collect();
    let heading = |text: &str| {
        let l = label(text, "qk-tile-title");
        l.set_halign(gtk::Align::Start);
        l
    };
    page.append(&heading("CHẾ ĐỘ"));
    page.append(&mode_row);

    let gpus = [GpuMode::Intel, GpuMode::OnDemand, GpuMode::Nvidia];
    let gpu_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    gpu_row.set_homogeneous(true);
    let gpu_buttons: Vec<_> = gpus
        .iter()
        .map(|g| {
            let b = choice(gpu_title(*g), gpu_text(*g), ui, Command::Gpu(*g));
            gpu_row.append(&b);
            b
        })
        .collect();
    page.append(&heading("GPU"));
    page.append(&gpu_row);
    let note = label("", "qk-dim");
    note.set_wrap(true);
    note.set_halign(gtk::Align::Start);
    page.append(&note);

    let update = move |u: &Ui| {
        let ps = u.power.as_ref();
        for (b, m) in mode_buttons.iter().zip(modes) {
            set_selected(b, ps.is_some_and(|p| p.mode == Some(m)));
        }
        let chosen = ps.and_then(|p| p.gpu.or(p.gpu_active));
        for (b, g) in gpu_buttons.iter().zip(gpus) {
            set_selected(b, chosen == Some(g));
        }
        note.set_label(&match ps {
            None => "Cần cài helper để đổi chế độ (make install-helper).".to_string(),
            Some(p) => match (p.gpu, p.gpu_active) {
                (Some(want), Some(now)) if want != now => format!(
                    "Đã chọn GPU {} nhưng đang chạy {}: đăng xuất hoặc khởi động lại để áp dụng.",
                    gpu_title(want),
                    gpu_title(now)
                ),
                (_, Some(now)) => format!("GPU đang chạy: {}. Đổi GPU cần đăng xuất.", gpu_title(now)),
                _ => "Đổi GPU cần đăng xuất.".to_string(),
            },
        });
    };
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(update)),
        panel: None,
    }
}

fn set_selected(b: &gtk::Button, on: bool) {
    if on {
        b.add_css_class("selected");
    } else {
        b.remove_css_class("selected");
    }
}
