//! Trang Tổng quan: CPU, RAM, nhiệt, GPU, quạt, pin + đồ thị 60 mẫu gần nhất.
use qkit::tr;
use super::{PageUi, scrolled};
use crate::app::{
    Ui,
    widgets::{Tile, column, label, page_shell},
};
use gtk::{cairo, prelude::*};
use std::{cell::RefCell, f64::consts::PI, rc::Rc};

type Series = Rc<RefCell<(Vec<f32>, Vec<f32>)>>;

// Màu vẽ đồ thị = token tối (tokens.json base.dark) + primary QKit; CSS dùng cùng giá trị trong theme.css.
const GRID: (f64, f64, f64) = (0.227, 0.255, 0.290);
const TEXT: (f64, f64, f64) = (0.639, 0.675, 0.722);
const PRIMARY: (f64, f64, f64) = (0.659, 0.722, 1.0);
const WARNING: (f64, f64, f64) = (0.910, 0.761, 0.478);

fn level(temp: u32, alert: u32) -> &'static str {
    if temp >= alert {
        "bad"
    } else if temp + 10 >= alert {
        "warn"
    } else {
        ""
    }
}

fn draw(cr: &cairo::Context, w: i32, h: i32, series: &Series) {
    let (w, h) = (f64::from(w), f64::from(h));
    let (left, bottom) = (36., 18.);
    let (pw, ph) = (w - left - 8., h - bottom - 8.);
    cr.set_line_width(1.);
    cr.set_font_size(11.);
    for pct in [0., 25., 50., 75., 100.] {
        let y = 8. + ph * (1. - pct / 100.);
        cr.set_source_rgb(GRID.0, GRID.1, GRID.2);
        cr.move_to(left, y);
        cr.line_to(left + pw, y);
        let _ = cr.stroke();
        cr.set_source_rgb(TEXT.0, TEXT.1, TEXT.2);
        cr.move_to(4., y + 4.);
        let _ = cr.show_text(&format!("{pct:.0}"));
    }
    let s = series.borrow();
    for (data, color) in [(&s.0, PRIMARY), (&s.1, WARNING)] {
        if data.len() < 2 {
            continue;
        }
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.set_line_width(2.);
        cr.set_line_join(cairo::LineJoin::Round);
        let step = pw / (qkit::sys::HISTORY as f64 - 1.);
        let x0 = left + pw - step * (data.len() as f64 - 1.);
        for (i, v) in data.iter().enumerate() {
            let (x, y) = (x0 + step * i as f64, 8. + ph * (1. - f64::from(*v).clamp(0., 100.) / 100.));
            if i == 0 {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        let _ = cr.stroke();
    }
    // Chú thích
    for (i, (text, color)) in [("CPU %", PRIMARY), (tr!("Temp °C"), WARNING)].into_iter().enumerate() {
        let x = left + 8. + 90. * i as f64;
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.arc(x, h - 6., 4., 0., 2. * PI);
        let _ = cr.fill();
        cr.set_source_rgb(TEXT.0, TEXT.1, TEXT.2);
        cr.move_to(x + 9., h - 2.);
        let _ = cr.show_text(text);
    }
}

pub(super) fn build() -> PageUi {
    let page = page_shell(tr!("Overview"), tr!("Machine stats, updated every second while the window is open."));
    let grid = gtk::Grid::builder()
        .column_spacing(12)
        .row_spacing(12)
        .column_homogeneous(true)
        .build();
    let (cpu, ram, temp) = (Tile::new("CPU"), Tile::new("RAM"), Tile::new(tr!("CPU TEMP")));
    let (gpu, fan, bat) = (Tile::new("GPU"), Tile::new(tr!("FAN")), Tile::new(tr!("BATTERY")));
    let hw = qkit::sys::Hardware::get();
    let tiles = [(&cpu, true), (&ram, true), (&temp, true), (&gpu, hw.nvidia), (&fan, hw.msi), (&bat, true)];
    for (i, (t, _)) in tiles.into_iter().filter(|(_, show)| *show).enumerate() {
        grid.attach(&t.root, (i % 3) as i32, (i / 3) as i32, 1, 1);
    }
    page.append(&grid);
    let graph_card = column(8);
    graph_card.add_css_class("qk-card");
    let title = label(tr!("LAST 60 SAMPLES"), "qk-tile-title");
    title.set_halign(gtk::Align::Start);
    graph_card.append(&title);
    let series: Series = Rc::default();
    let area = gtk::DrawingArea::builder()
        .content_height(190)
        .hexpand(true)
        .build();
    let s = series.clone();
    area.set_draw_func(move |_, cr, w, h| draw(cr, w, h, &s));
    graph_card.append(&area);
    page.append(&graph_card);
    let hint = label("", "qk-dim");
    hint.set_halign(gtk::Align::Start);
    hint.set_wrap(true);
    page.append(&hint);

    let update = move |u: &Ui| {
        let s = &u.sample;
        cpu.set(&s.cpu.map_or("—".into(), |v| format!("{v}%")), "", "");
        ram.set(
            &s.ram_used_mb
                .map_or("—".into(), |v| format!("{:.1} GB", v as f64 / 1024.)),
            &s.ram_total_mb
                .map_or(String::new(), |t| tr!("of {} GB", format!("{:.0}", t as f64 / 1024.))),
            "",
        );
        let alert = u.prefs.alert_temp;
        match s.temp {
            Some(t) => temp.set(&format!("{t}°C"), &tr!("alert at {}°C", alert), level(t, alert)),
            None => temp.set("—", "", ""),
        }
        match (u.gpu_latest(), qkit::sys::nvidia_loaded()) {
            (Some((load, t)), _) => gpu.set(&format!("{load}%"), &format!("{t}°C"), ""),
            (None, true) => gpu.set("…", tr!("measuring"), ""),
            (None, false) => gpu.set(tr!("Disabled"), tr!("Intel iGPU in use"), ""),
        }
        match &u.ec {
            Some(Ok(e)) => fan.set(
                &format!("{} / {}", e.cpu_rpm, e.gpu_rpm),
                tr!("rpm CPU / GPU"),
                "",
            ),
            Some(Err(_)) | None => fan.set("—", tr!("helper needed to read fans"), ""),
        }
        bat.set(
            &s.battery.map_or("—".into(), |v| format!("{v}%")),
            &format!(
                "{}{}",
                s.battery_status.as_deref().map_or("", |st| match st {
                    "Charging" => tr!("Charging"),
                    "Discharging" => tr!("Discharging"),
                    "Full" => tr!("Full"),
                    _ => tr!("Idle"),
                }),
                s.battery_watts
                    .filter(|w| *w > 0.05)
                    .map_or(String::new(), |w| format!(" · {w:.1} W"))
            ),
            "",
        );
        *series.borrow_mut() = (
            u.history.cpu.iter().copied().collect(),
            u.history.temp.iter().copied().collect(),
        );
        area.queue_draw();
        hint.set_label(match &u.ec {
            Some(Err(e)) => e,
            _ => "",
        });
    };
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(update)),
        panel: None,
    }
}
