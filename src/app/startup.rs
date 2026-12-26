use qkit::tr;
use super::{Ui, dispatch, fallback::Fallback, refresh};
use crate::{
    pomodoro, settings,
    tray::{self, Command},
};
use futures_channel::mpsc;
use futures_util::StreamExt;
use gtk::{gio, glib, prelude::*};
use qkit::{
    Settings,
    sys::{Alert, History, Sample, Sampler},
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

fn load_style() {
    let provider = gtk::CssProvider::new();
    provider.load_from_data(concat!(
        include_str!("style.css"),
        include_str!("theme.css"),
        include_str!("../pomodoro/style.css"),
        include_str!("../screenshot/style.css"),
    ));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

pub(crate) fn build(app: &gtk::Application) {
    let style = OnceCell::new();
    app.connect_window_added(move |_, _| {
        style.get_or_init(load_style);
    });
    // Large image and rendering buffers can stay in glibc's free lists after
    // closing the last window. Wait for GTK to finish releasing the widgets.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    app.connect_window_removed(|app, _| {
        if app.windows().is_empty() {
            glib::idle_add_local_once(|| {
                // SAFETY: malloc_trim is thread-safe and takes only a padding size.
                unsafe { libc::malloc_trim(0) };
            });
        }
    });
    let (settings, load_error) = match settings::load() {
        Ok(s) => (s, None),
        Err(e) => (Settings::default(), Some(e)),
    };
    let (sender, mut receiver) = mpsc::unbounded();
    let hub = tray::Hub::new(sender.clone());
    let (tray, tray_error) = match tray::spawn(sender) {
        Ok(t) => (Some(t), None),
        Err(e) => (
            None,
            Some(tr!(
                "Tray unavailable: {}. Keep this window open. GNOME needs the AppIndicator extension.",
                e
            )),
        ),
    };
    let ui = Rc::new(RefCell::new(Ui {
        app: app.clone(),
        fallback: None,
        tick_source: None,
        timer: pomodoro::focus_timer(settings),
        capturing: false,
        tray,
        hub,
        quick: Default::default(),
        prefs: tray::config::Icons::load(),
        sampler: Sampler::new(),
        history: History::default(),
        sample: Sample::default(),
        gpu: None,
        ec: None,
        ec_pending: false,
        alert: Alert::default(),
        boosted: false,
        ticks: 0,
        helper: None,
        power: None,
        fans: qkit::fan::Store::load(),
        hotspot: None,
        hotspots: qkit::hotspot_store::Store::load(),
        hotspot_busy: false,
        music: super::music::Music::load(),
        shortcuts: super::shortcuts::Shortcuts::load(),
        monitor_source: None,
        tray_view: None,
        reset_pending: false,
        menu_message: load_error.clone().unwrap_or_default(),
        overlays: vec![],
        overlay_dismissed: false,
        settings_window: None,
    }));
    ui.borrow_mut().music.ui = Some(Rc::downgrade(&ui));
    if let Some(error) = tray_error {
        let fallback = Fallback::new(
            app,
            &ui,
            load_error.as_deref().unwrap_or(&error),
            true,
            tray::Page::Pomodoro,
        );
        fallback.window.present();
        ui.borrow_mut().fallback = Some(fallback);
    }
    // Lần đầu: tự gán phím không trùng; từ sau chỉ làm mới mục gsettings của QKit (đường dẫn exe có thể đổi).
    {
        let mut u = ui.borrow_mut();
        if !u.shortcuts.initialized {
            super::shortcuts::auto_assign(&mut u.shortcuts);
            u.shortcuts.save();
        }
        if let Err(e) = super::shortcuts::apply(&u.shortcuts) {
            eprintln!("qkit: {e}");
        }
    }
    // `qkit --action <tên>` (từ phím tắt GNOME) kích hoạt các action này trong tiến trình đang chạy.
    for (name, command) in [
        ("open", Command::Page(tray::Page::Overview)),
        ("power-cycle", Command::PowerCycle),
        ("music-toggle", Command::MusicToggle),
        ("hotspot-toggle", Command::HotspotToggle),
    ] {
        let action = gio::SimpleAction::new(&format!("act-{name}"), None);
        let weak = Rc::downgrade(&ui);
        action.connect_activate(move |_, _| {
            if let Some(ui) = weak.upgrade() {
                dispatch(&ui, command);
            }
        });
        app.add_action(&action);
    }
    let capture = gio::SimpleAction::new("screenshot", None);
    let weak = Rc::downgrade(&ui);
    capture.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            dispatch(&ui, Command::Screenshot);
        }
    });
    app.add_action(&capture);
    let action = gio::SimpleAction::new("show", None);
    let weak = Rc::downgrade(&ui);
    action.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            dispatch(&ui, Command::Show);
        }
    });
    app.add_action(&action);
    let weak = Rc::downgrade(&ui);
    app.connect_activate(move |_| {
        if let Some(ui) = weak.upgrade() {
            dispatch(&ui, Command::Show);
        }
    });

    let weak = Rc::downgrade(&ui);
    glib::spawn_future_local(async move {
        while let Some(command) = receiver.next().await {
            let Some(ui) = weak.upgrade() else { break };
            dispatch(&ui, command);
            if matches!(command, Command::Quit) {
                break;
            }
        }
    });
    refresh(&ui);
    super::monitor_tick(&ui);

    // Keep the app alive even with no windows, no tray host, or a paused timer.
    let lifetime = Cell::new(Some((ui, app.hold())));
    app.connect_shutdown(move |_| {
        if let Some((ui, _hold)) = lifetime.take() {
            let mut u = ui.borrow_mut();
            u.cancel_tick();
            u.close_overlays();
            u.music.halt();
            u.hub.shutdown();
            if let Some(source) = u.monitor_source.take() {
                source.remove();
            }
            if let Some(t) = u.tray.take() {
                t.shutdown();
            }
        }
    });
}
