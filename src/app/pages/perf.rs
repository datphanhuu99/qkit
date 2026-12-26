//! Trang Hiệu năng: 3 thẻ power mode + 3 thẻ GPU.
use qkit::tr;
use super::{PageUi, scrolled};
use crate::{
    app::{
        Shared, Ui, actions, dispatch,
        monitor::{gpu_title, power_title},
        widgets::{column, label, page_shell},
    },
    tray::Command,
};
use gtk::prelude::*;
use qkit::{
    helper_proto::{GpuMode, PowerMode, Request},
    hw::power::describe,
};
use std::{rc::Rc, time::Duration};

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
        GpuMode::Intel => tr!("Intel GPU only. Best battery life; NVIDIA is fully off."),
        GpuMode::OnDemand => tr!("Intel by default; NVIDIA turns on only when an app asks for it."),
        GpuMode::Nvidia => tr!("Always use NVIDIA. Fastest but drains the battery."),
    }
}

pub(super) fn build(ui: &Shared) -> PageUi {
    let page = page_shell(
        tr!("Performance"),
        tr!("Choose once; QKit remembers it and restores it after boot or resume."),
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
    page.append(&heading(tr!("MODE")));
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
    let has_gpu = qkit::sys::Hardware::get().nvidia;
    if has_gpu {
        page.append(&heading("GPU"));
        page.append(&gpu_row);
    }
    let note = label("", "qk-dim");
    note.set_wrap(true);
    note.set_halign(gtk::Align::Start);
    page.append(&note);
    let load = gtk::Button::with_label(tr!("Load driver now"));
    load.add_css_class("qk-choice");
    load.set_halign(gtk::Align::Start);
    load.set_visible(false);
    let weak = Rc::downgrade(ui);
    load.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            actions::helper_call(&ui, Request::GpuLoad, Duration::from_secs(30), |ui, r| {
                if let Ok(m) = r {
                    actions::notify(ui, "gpu", "QKit: NVIDIA", m);
                }
            });
        }
    });
    page.append(&load);

    let update = move |u: &Ui| {
        let ps = u.power.as_ref();
        for (b, m) in mode_buttons.iter().zip(modes) {
            set_selected(b, ps.is_some_and(|p| p.mode == Some(m)));
        }
        let chosen = ps.and_then(|p| p.gpu.or(p.gpu_active));
        for (b, g) in gpu_buttons.iter().zip(gpus) {
            set_selected(b, chosen == Some(g));
        }
        let want_nv = has_gpu && ps.is_some_and(|p| p.gpu.or(p.gpu_active).is_some_and(|g| g != GpuMode::Intel));
        let down = ps.is_some_and(|p| p.nvidia_driver == Some(false) || p.nvidia_smi == Some(false));
        load.set_visible(want_nv && down);
        note.set_label(&match ps {
            None => tr!("The helper is needed to change modes (make install-helper).").to_string(),
            Some(p) => {
                let mut t = match (p.gpu.filter(|_| has_gpu), p.gpu_active.filter(|_| has_gpu)) {
                    (Some(want), Some(now)) if want != now => tr!(
                        "GPU {} is selected but the display runs on {}: {}.",
                        gpu_title(want),
                        gpu_title(now),
                        if want == GpuMode::Intel { tr!("restart to turn NVIDIA fully off") } else { tr!("log out to apply") }
                    ),
                    (_, Some(now)) => tr!("Running GPU: {}.", gpu_title(now)),
                    _ => String::new(),
                };
                match (want_nv, p.nvidia_driver, p.nvidia_smi) {
                    (true, Some(false), _) | (true, _, Some(false)) => {
                        t.push_str(tr!(" NVIDIA is selected but the driver is not running: click \"Load driver now\"."))
                    }
                    (true, Some(true), Some(true)) => {
                        t.push_str(tr!(" The NVIDIA driver is running; use `prime-run <command>` to run an app on NVIDIA."))
                    }
                    _ => {}
                }
                t.trim().to_string()
            }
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
