//! Các trang nhỏ: Pomodoro, Chụp ảnh, Cài đặt, và trang chờ tính năng.
use qkit::tr;
use super::{PageUi, scrolled};
use crate::{
    app::{
        Shared, Ui, dispatch,
        widgets::{column, label, page_shell},
    },
    pomodoro, settings,
    tray::{
        Command,
        config::{Icons, ThermalLabel},
    },
};
use gtk::{glib, prelude::*};
use std::rc::Rc;

/// Đặt lại giá trị điều khiển theo trạng thái `Ui` (chạy ở lần `update` đầu).
type Syncer = Box<dyn Fn(&Ui)>;

fn button(text: &str, ui: &Shared, command: Command) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    let weak = Rc::downgrade(ui);
    b.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            dispatch(&ui, command);
        }
    });
    b
}

pub(super) fn pomodoro(ui: &Shared) -> PageUi {
    let page = page_shell("Pomodoro", tr!("A little focus, a little rest."));
    let body = column(12);
    body.set_halign(gtk::Align::Start);
    body.set_width_request(380);
    let panel = pomodoro::Panel::append_to(&body);
    for (b, c) in [
        (panel.primary.clone(), Command::Toggle),
        (panel.break_button.clone(), Command::Break),
    ] {
        let weak = Rc::downgrade(ui);
        b.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                dispatch(&ui, c);
            }
        });
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&button(tr!("Reset cycle…"), ui, Command::Reset));
    let settings_button = gtk::Button::with_label(tr!("Durations…"));
    let weak = Rc::downgrade(ui);
    settings_button.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            settings::open(&ui);
        }
    });
    row.append(&settings_button);
    body.append(&row);
    page.append(&body);
    PageUi {
        root: scrolled(&page),
        update: None,
        panel: Some(panel),
    }
}

pub(super) fn screenshot(ui: &Shared) -> PageUi {
    let page = page_shell(
        tr!("Screenshot"),
        tr!("Capture the screen, then annotate, crop, and export to a file or the clipboard."),
    );
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let go = button(tr!("Take screenshot…"), ui, Command::Screenshot);
    go.add_css_class("suggested-action");
    row.append(&go);
    row.append(&button(tr!("Shortcuts…"), ui, Command::Shortcut));
    row.set_halign(gtk::Align::Start);
    page.append(&row);
    PageUi {
        root: scrolled(&page),
        update: None,
        panel: None,
    }
}

fn section(title: &str) -> gtk::Box {
    let b = column(10);
    b.add_css_class("qk-card");
    let t = label(title, "qk-tile-title");
    t.set_halign(gtk::Align::Start);
    b.append(&t);
    b
}

fn labelled(text: &str, w: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let l = gtk::Label::new(Some(text));
    l.set_hexpand(true);
    l.set_halign(gtk::Align::Start);
    row.append(&l);
    row.append(w);
    row
}

pub(super) fn settings(ui: &Shared) -> PageUi {
    let page = page_shell(tr!("Settings"), tr!("Top-bar icons, language, and heat alerts."));
    let language = section(tr!("LANGUAGE"));
    let lang_dd = gtk::DropDown::from_strings(&["English", "Tiếng Việt"]);
    lang_dd.set_selected(match qkit::i18n::lang() {
        qkit::i18n::Lang::En => 0,
        qkit::i18n::Lang::Vi => 1,
    });
    let lang_hint = label("", "qk-dim");
    lang_hint.set_wrap(true);
    lang_hint.set_halign(gtk::Align::Start);
    let hint = lang_hint.clone();
    lang_dd.connect_selected_notify(move |d| {
        let lang = if d.selected() == 1 { qkit::i18n::Lang::Vi } else { qkit::i18n::Lang::En };
        match settings::save_language(lang) {
            Ok(()) if lang == qkit::i18n::lang() => hint.set_label(""),
            Ok(()) => hint.set_label(qkit::i18n::translate_to(
                lang,
                "Restart QKit to apply the language everywhere.",
            )),
            Err(e) => hint.set_label(&e),
        }
    });
    language.append(&labelled(tr!("Language"), &lang_dd));
    language.append(&lang_hint);
    let icons = section(tr!("TOP-BAR ICONS"));
    type Setter = fn(&mut Icons, bool);
    type Getter = fn(&Icons) -> bool;
    // Giá trị ban đầu được nạp ở lần `update` đầu (lúc build `Ui` đang bị mượn nên chưa đọc được).
    let mut sync: Vec<Syncer> = vec![];
    let items: [(&str, Getter, Setter); 6] = [
        (tr!("Temperature / CPU"), |p| p.thermal, |p, v| p.thermal = v),
        (tr!("Performance mode"), |p| p.power, |p, v| p.power = v),
        (tr!("Fan"), |p| p.fan, |p, v| p.fan = v),
        (tr!("Hotspot (when on)"), |p| p.hotspot, |p, v| p.hotspot = v),
        (tr!("Music (when playing)"), |p| p.music, |p, v| p.music = v),
        (tr!("Open QKit [Q]"), |p| p.launcher, |p, v| p.launcher = v),
    ];
    for (text, get, set) in items {
        let c = gtk::CheckButton::with_label(text);
        let cc = c.clone();
        sync.push(Box::new(move |u| cc.set_active(get(&u.prefs))));
        let weak = Rc::downgrade(ui);
        c.connect_toggled(move |c| {
            if let Some(ui) = weak.upgrade()
                && let Ok(mut u) = ui.try_borrow_mut()
            {
                let mut p = u.prefs;
                set(&mut p, c.is_active());
                u.set_prefs(p);
            }
        });
        icons.append(&c);
    }
    let labels = gtk::DropDown::from_strings(&[
        tr!("Temp + CPU (44° 2%)"),
        tr!("Temp only (44°)"),
        tr!("CPU only (2%)"),
        tr!("No text"),
    ]);
    let l2 = labels.clone();
    sync.push(Box::new(move |u| {
        l2.set_selected(match u.prefs.thermal_label {
            ThermalLabel::Both => 0,
            ThermalLabel::Temp => 1,
            ThermalLabel::Cpu => 2,
            ThermalLabel::None => 3,
        });
    }));
    let weak = Rc::downgrade(ui);
    labels.connect_selected_notify(move |d| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.thermal_label = [
                ThermalLabel::Both,
                ThermalLabel::Temp,
                ThermalLabel::Cpu,
                ThermalLabel::None,
            ][d.selected().min(3) as usize];
            u.set_prefs(p);
        }
    });
    icons.append(&labelled(tr!("Text next to the temperature icon"), &labels));

    let alert = section(tr!("HEAT ALERT"));
    let sw = gtk::Switch::builder().valign(gtk::Align::Center).build();
    let s2 = sw.clone();
    sync.push(Box::new(move |u| s2.set_active(u.prefs.alert)));
    let weak = Rc::downgrade(ui);
    sw.connect_active_notify(move |s| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.alert = s.is_active();
            u.set_prefs(p);
        }
    });
    alert.append(&labelled(tr!("Enable alert"), &sw));
    let spin = gtk::SpinButton::with_range(60., 105., 1.);
    let sp2 = spin.clone();
    sync.push(Box::new(move |u| sp2.set_value(f64::from(u.prefs.alert_temp))));
    let weak = Rc::downgrade(ui);
    spin.connect_value_changed(move |s| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.alert_temp = s.value() as u32;
            u.set_prefs(p);
        }
    });
    alert.append(&labelled(tr!("Alert when CPU reaches (°C)"), &spin));
    let boost = gtk::CheckButton::with_label(tr!("Turn on Cooler Boost automatically when hot (needs helper)"));
    let b2 = boost.clone();
    sync.push(Box::new(move |u| b2.set_active(u.prefs.alert_boost)));
    let weak = Rc::downgrade(ui);
    boost.connect_toggled(move |c| {
        if let Some(ui) = weak.upgrade()
            && let Ok(mut u) = ui.try_borrow_mut()
        {
            let mut p = u.prefs;
            p.alert_boost = c.is_active();
            u.set_prefs(p);
        }
    });
    alert.append(&boost);

    let body = column(12);
    body.set_halign(gtk::Align::Start);
    body.set_width_request(460);
    body.append(&language);
    body.append(&icons);
    body.append(&alert);
    body.append(&shortcuts_section(ui, &mut sync));
    page.append(&body);
    let first = std::cell::Cell::new(true);
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(move |u: &Ui| {
            if first.replace(false) {
                for f in &sync {
                    f(u);
                }
            }
        })),
        panel: None,
    }
}

/// Cửa sổ nhỏ chờ người dùng bấm tổ hợp phím; trả về chuỗi gtk (vd "<Super>q") qua `done`.
fn capture_key(parent: &gtk::Window, title: &str, done: impl Fn(String) + 'static) {
    let w = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(tr!("Assign shortcut"))
        .resizable(false)
        .build();
    w.add_css_class("qk-win");
    let body = column(10);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    body.append(&label(title, "qk-tile-value"));
    body.append(&label(tr!("Press the new key combination (with Super, Ctrl or Alt). Esc to cancel."), "qk-dim"));
    w.set_child(Some(&body));
    let key = gtk::EventControllerKey::new();
    let wc = w.clone();
    key.connect_key_pressed(move |_, keyval, _, state| {
        use gtk::gdk::{Key, ModifierType as M};
        if keyval == Key::Escape {
            wc.close();
            return glib::Propagation::Stop;
        }
        let mods = state & gtk::accelerator_get_default_mod_mask();
        let modifier_only = matches!(
            keyval,
            Key::Super_L | Key::Super_R | Key::Control_L | Key::Control_R | Key::Alt_L | Key::Alt_R | Key::Shift_L | Key::Shift_R | Key::Meta_L | Key::Meta_R
        );
        if !modifier_only && mods.intersects(M::SUPER_MASK | M::CONTROL_MASK | M::ALT_MASK) {
            done(gtk::accelerator_name(keyval, mods).to_string());
            wc.close();
        }
        glib::Propagation::Stop
    });
    w.add_controller(key);
    w.present();
}

fn shortcuts_section(ui: &Shared, sync: &mut Vec<Syncer>) -> gtk::Box {
    use crate::app::shortcuts::{self, ACTIONS};
    let card = section(tr!("GLOBAL SHORTCUTS"));
    card.append(&label(
        tr!("Registered through GNOME (no keyboard hook). New keys are checked against system shortcuts."),
        "qk-dim",
    ));
    if let Some(l) = card.last_child() {
        l.set_halign(gtk::Align::Start);
        if let Some(l) = l.downcast_ref::<gtk::Label>() {
            l.set_wrap(true);
        }
    }
    let msg = label("", "qk-bad");
    msg.set_halign(gtk::Align::Start);
    msg.set_wrap(true);
    for (action, text, _) in ACTIONS {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let name = gtk::Label::new(Some(text));
        name.set_hexpand(true);
        name.set_halign(gtk::Align::Start);
        let keys = label("…", "qk-dim");
        let k2 = keys.clone();
        sync.push(Box::new(move |u| k2.set_label(&shortcuts::pretty(u.shortcuts.binding(action)))));
        let set = gtk::Button::with_label(tr!("Assign…"));
        let clear = gtk::Button::with_label(tr!("Clear"));
        for w in [name.upcast_ref::<gtk::Widget>(), keys.upcast_ref(), set.upcast_ref(), clear.upcast_ref()] {
            row.append(w);
        }
        card.append(&row);
        let apply = {
            let (weak, keys, msg) = (Rc::downgrade(ui), keys.clone(), msg.clone());
            Rc::new(move |binding: String| {
                let Some(ui) = weak.upgrade() else { return };
                let r = {
                    let Ok(mut u) = ui.try_borrow_mut() else { return };
                    shortcuts::assign(&mut u.shortcuts, action, &binding)
                };
                match r {
                    Ok(()) => {
                        keys.set_label(&shortcuts::pretty(&binding));
                        msg.set_label("");
                    }
                    Err(e) => msg.set_label(&e),
                }
            })
        };
        let a = apply.clone();
        clear.connect_clicked(move |_| a(String::new()));
        set.connect_clicked(move |b| {
            if let Some(parent) = b.root().and_downcast::<gtk::Window>() {
                let a = apply.clone();
                capture_key(&parent, text, move |accel| a(accel));
            }
        });
    }
    card.append(&msg);
    card
}
