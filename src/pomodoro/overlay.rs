use qkit::tr;
use crate::{
    app::{
        Shared, dispatch,
        widgets::{column, label, margins},
    },
    tray::Command,
};
use gtk::{glib, prelude::*};
use qkit::{Phase, State};
use std::{rc::Rc, time::Instant};

pub(crate) fn sync_overlays(ui: &Shared) {
    let mut u = ui.borrow_mut();
    if u.timer.phase == Phase::Focus
        || u.timer.state == State::Ready
        || !u.timer.settings.break_overlay
        || u.overlay_dismissed
        || !u.overlays.is_empty()
    {
        return;
    }
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let monitors = display.monitors();
    for i in 0..monitors.n_items() {
        let Some(monitor) = monitors.item(i).and_downcast::<gtk::gdk::Monitor>() else {
            continue;
        };
        let window = gtk::Window::builder()
            .application(&u.app)
            .title(tr!("Time for a break"))
            .decorated(false)
            .build();
        window.add_css_class("break-overlay");
        let content = column(0);
        content.set_valign(gtk::Align::Center);
        content.set_halign(gtk::Align::Center);
        margins(&content, 24);
        content.set_margin_top(64);

        let cup = gtk::DrawingArea::new();
        cup.set_content_width(48);
        cup.set_content_height(40);
        cup.set_halign(gtk::Align::Center);
        cup.set_margin_bottom(26);
        cup.set_draw_func(|_, cr, _, _| {
            cr.set_source_rgb(1., 1., 1.);
            cr.move_to(7., 4.);
            cr.line_to(35., 4.);
            cr.line_to(35., 14.);
            cr.arc(21., 14., 14., 0., std::f64::consts::PI);
            cr.close_path();
            let _ = cr.fill();
            cr.set_line_width(4.);
            cr.arc(
                36.,
                12.,
                7.,
                -std::f64::consts::FRAC_PI_2,
                std::f64::consts::FRAC_PI_2,
            );
            let _ = cr.stroke();
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.move_to(3., 34.);
            cr.line_to(40., 34.);
            cr.set_line_width(5.);
            let _ = cr.stroke();
        });
        content.append(&cup);
        content.append(&label(tr!("Break Time"), "break-title"));
        let subtitle = label(
            tr!("Let's relax — look away from the screen, stretch, breathe."),
            "break-subtitle",
        );
        subtitle.set_wrap(true);
        subtitle.set_justify(gtk::Justification::Center);
        content.append(&subtitle);

        let dial = gtk::Overlay::new();
        dial.set_halign(gtk::Align::Center);
        dial.set_margin_top(28);
        dial.set_margin_bottom(28);
        let ring = gtk::DrawingArea::new();
        ring.set_content_width(180);
        ring.set_content_height(180);
        let weak = Rc::downgrade(ui);
        ring.set_draw_func(move |_, cr, width, height| {
            let Some(ui) = weak.upgrade() else { return };
            let remaining = 1. - ui.borrow().timer.progress(Instant::now());
            let radius = f64::from(width.min(height)) / 2. - 4.;
            let (x, y) = (f64::from(width) / 2., f64::from(height) / 2.);
            cr.set_line_width(8.);
            cr.set_source_rgba(1., 1., 1., 0.16);
            cr.arc(x, y, radius, 0., std::f64::consts::TAU);
            let _ = cr.stroke();
            if remaining > 0. {
                cr.set_source_rgb(1., 1., 1.);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.arc(
                    x,
                    y,
                    radius,
                    -std::f64::consts::FRAC_PI_2,
                    -std::f64::consts::FRAC_PI_2 + remaining * std::f64::consts::TAU,
                );
                let _ = cr.stroke();
            }
        });
        dial.set_child(Some(&ring));
        let display = u.timer.display(Instant::now());
        let clock = label(
            display.strip_prefix('0').unwrap_or(&display),
            "overlay-timer",
        );
        dial.add_overlay(&clock);
        content.append(&dial);
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        controls.set_halign(gtk::Align::Center);
        let snooze = gtk::Button::with_label("☾  Snooze 5m");
        let skip = gtk::Button::with_label(tr!("ϟ  Back to focus"));
        for b in [&snooze, &skip] {
            b.add_css_class("break-action");
            controls.append(b);
        }
        content.append(&controls);
        let hint = label(tr!("Press Esc to get back to focus"), "break-hint");
        hint.set_margin_top(26);
        content.append(&hint);
        window.set_child(Some(&content));
        let weak = Rc::downgrade(ui);
        snooze.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                dispatch(&ui, Command::Snooze);
            }
        });
        let weak = Rc::downgrade(ui);
        skip.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                dispatch(&ui, Command::Break);
            }
        });
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(ui);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                if let Some(ui) = weak.upgrade() {
                    dispatch(&ui, Command::Break);
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(keys);
        let weak = Rc::downgrade(ui);
        window.connect_close_request(move |_| {
            if let Some(ui) = weak.upgrade() {
                dismiss_overlays(&ui);
            }
            glib::Propagation::Stop
        });
        window.fullscreen_on_monitor(&monitor);
        window.present();
        u.overlays.push((window, clock, ring));
    }
}
fn dismiss_overlays(ui: &Shared) {
    let mut u = ui.borrow_mut();
    u.overlay_dismissed = true;
    u.close_overlays();
    u.present_fallback();
}
