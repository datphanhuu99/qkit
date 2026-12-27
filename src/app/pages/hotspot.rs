//! Trang Hotspot: công tắc bật/tắt, QR Wi-Fi, thiết bị đang kết nối, quản lý profile.
use qkit::tr;
use super::{PageUi, scrolled};
use crate::{
    app::{
        Shared, Ui, dispatch,
        widgets::{column, label, page_shell},
    },
    tray::Command,
};
use gtk::{cairo, glib, prelude::*};
use qkit::{
    helper_proto::HotspotProfile,
    hotspot_store::{self, Store, WIFI_HOTSPOT_PROFILES, wifi_qr_text},
};
use qrcode::{Color, QrCode};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const QR_PX: i32 = 200;

fn draw_qr(cr: &cairo::Context, text: &str) {
    cr.set_source_rgb(1., 1., 1.);
    let _ = cr.paint();
    let Ok(code) = QrCode::new(text.as_bytes()) else {
        return;
    };
    let n = code.width();
    let quiet = 2;
    let cell = f64::from(QR_PX) / (n + 2 * quiet) as f64;
    cr.set_source_rgb(0., 0., 0.);
    for (i, c) in code.to_colors().into_iter().enumerate() {
        if c == Color::Dark {
            let (x, y) = ((i % n + quiet) as f64, (i / n + quiet) as f64);
            cr.rectangle(x * cell, y * cell, cell + 0.5, cell + 0.5);
        }
    }
    let _ = cr.fill();
}

struct Form {
    name: gtk::Entry,
    ssid: gtk::Entry,
    password: gtk::Entry,
    open: gtk::CheckButton,
    band: gtk::DropDown,
    channel: gtk::SpinButton,
    idle: gtk::SpinButton,
}
impl Form {
    fn load(&self, name: &str, p: &HotspotProfile) {
        self.name.set_text(name);
        self.ssid.set_text(&p.ssid);
        self.password.set_text(&p.password);
        self.open.set_active(p.password.is_empty());
        self.band.set_selected(u32::from(p.band == "5"));
        self.channel.set_value(f64::from(p.channel));
        self.idle.set_value(f64::from(p.idle_minutes));
    }
    fn read(&self, base: Option<&HotspotProfile>) -> (String, HotspotProfile) {
        let mut p = base
            .cloned()
            .unwrap_or_else(|| hotspot_store::default_profile(""));
        p.ssid = self.ssid.text().to_string();
        p.password = if self.open.is_active() {
            String::new()
        } else {
            self.password.text().to_string()
        };
        p.band = if self.band.selected() == 1 { "5" } else { "2.4" }.into();
        p.channel = self.channel.value() as u32;
        p.idle_minutes = self.idle.value() as u32;
        (self.name.text().trim().to_string(), p)
    }
}

pub(super) fn build(ui: &Shared) -> PageUi {
    let page = page_shell(
        "Hotspot",
        tr!("Share Wi-Fi from this computer while staying on your current Wi-Fi (wlo1 + ap0)."),
    );

    // --- Công tắc ---
    let top = column(10);
    top.add_css_class("qk-card");
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let status = label(tr!("Off"), "qk-tile-value");
    status.set_hexpand(true);
    status.set_halign(gtk::Align::Start);
    let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
    let choose = gtk::DropDown::from_strings(&[]);
    row.append(&status);
    row.append(&choose);
    row.append(&switch);
    top.append(&row);
    let detail = label("", "qk-dim");
    detail.set_halign(gtk::Align::Start);
    detail.set_wrap(true);
    top.append(&detail);
    page.append(&top);

    let updating = Rc::new(Cell::new(false));
    {
        let (weak, choose, updating) = (Rc::downgrade(ui), choose.clone(), updating.clone());
        switch.connect_state_set(move |_, want| {
            if updating.get() {
                return glib::Propagation::Proceed;
            }
            if let Some(ui) = weak.upgrade() {
                if want {
                    dispatch(&ui, Command::HotspotOn(choose.selected() as usize));
                } else {
                    dispatch(&ui, Command::HotspotOff);
                }
            }
            // Trạng thái thật do `update` đặt sau khi helper trả lời.
            glib::Propagation::Stop
        });
    }

    // --- QR + thiết bị ---
    let mid = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let qr_card = column(8);
    qr_card.add_css_class("qk-card");
    qr_card.append(&label(tr!("SCAN TO CONNECT"), "qk-tile-title"));
    if let Some(l) = qr_card.last_child() {
        l.set_halign(gtk::Align::Start);
    }
    let qr_text: Rc<RefCell<String>> = Rc::default();
    let qr = gtk::DrawingArea::builder()
        .content_width(QR_PX)
        .content_height(QR_PX)
        .build();
    let t = qr_text.clone();
    qr.set_draw_func(move |_, cr, _, _| draw_qr(cr, &t.borrow()));
    qr_card.append(&qr);
    let qr_note = label("", "qk-dim");
    qr_card.append(&qr_note);
    mid.append(&qr_card);
    let dev_card = column(6);
    dev_card.add_css_class("qk-card");
    dev_card.set_hexpand(true);
    let dev_title = label(tr!("CONNECTED DEVICES"), "qk-tile-title");
    dev_title.set_halign(gtk::Align::Start);
    dev_card.append(&dev_title);
    let dev_list = column(4);
    dev_card.append(&dev_list);
    mid.append(&dev_card);
    page.append(&mid);

    // --- Profile ---
    let prof_card = column(10);
    prof_card.add_css_class("qk-card");
    let ptitle = label("PROFILE", "qk-tile-title");
    ptitle.set_halign(gtk::Align::Start);
    prof_card.append(&ptitle);
    let list = gtk::FlowBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.set_column_spacing(8);
    list.set_row_spacing(8);
    prof_card.append(&list);
    let grid = gtk::Grid::builder().column_spacing(12).row_spacing(8).build();
    let form = Rc::new(Form {
        name: gtk::Entry::builder().placeholder_text("home").hexpand(true).build(),
        ssid: gtk::Entry::builder().max_length(32).hexpand(true).build(),
        password: gtk::Entry::builder().visibility(false).hexpand(true).build(),
        open: gtk::CheckButton::with_label(tr!("Open network (no password)")),
        band: gtk::DropDown::from_strings(&["2.4 GHz", "5 GHz"]),
        channel: gtk::SpinButton::with_range(1., 196., 1.),
        idle: gtk::SpinButton::with_range(0., 240., 5.),
    });
    let show = gtk::ToggleButton::with_label(tr!("Show"));
    let pass_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    pass_row.append(&form.password);
    pass_row.append(&show);
    {
        let pw = form.password.clone();
        show.connect_toggled(move |b| {
            pw.set_visibility(b.is_active());
            b.set_label(if b.is_active() { tr!("Hide") } else { tr!("Show") });
        });
        let pw = form.password.clone();
        form.open.connect_toggled(move |b| pw.set_sensitive(!b.is_active()));
        // Đổi băng tần: kênh cũ ngoài dải của băng mới thì đặt kênh mặc định, tránh lưu bị từ chối.
        let ch = form.channel.clone();
        form.band.connect_selected_notify(move |d| {
            let (lo, hi, def) = if d.selected() == 1 { (36., 196., 149.) } else { (1., 14., 6.) };
            if !(lo..=hi).contains(&ch.value()) {
                ch.set_value(def);
            }
        });
    }
    for (i, (text, w)) in [
        (tr!("Profile name"), form.name.clone().upcast::<gtk::Widget>()),
        ("SSID", form.ssid.clone().upcast()),
        (tr!("Password"), pass_row.clone().upcast()),
        ("", form.open.clone().upcast()),
        (tr!("Band"), form.band.clone().upcast()),
        (tr!("Channel"), form.channel.clone().upcast()),
        (tr!("Auto-off after (minutes, 0 = never)"), form.idle.clone().upcast()),
    ]
    .into_iter()
    .enumerate()
    {
        let l = gtk::Label::new(Some(text));
        l.set_halign(gtk::Align::Start);
        grid.attach(&l, 0, i as i32, 1, 1);
        grid.attach(&w, 1, i as i32, 1, 1);
    }
    prof_card.append(&grid);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let save = gtk::Button::with_label(tr!("Save profile"));
    save.add_css_class("suggested-action");
    let delete = gtk::Button::with_label(tr!("Delete"));
    let import = gtk::Button::with_label(tr!("Import from wifi-hotspot"));
    for b in [&save, &delete, &import] {
        buttons.append(b);
    }
    prof_card.append(&buttons);
    let msg = label("", "qk-dim");
    msg.set_halign(gtk::Align::Start);
    msg.set_wrap(true);
    prof_card.append(&msg);
    page.append(&prof_card);

    // --- Hành động form ---
    let refresh = {
        let weak = Rc::downgrade(ui);
        move || {
            if let Some(ui) = weak.upgrade() {
                glib::idle_add_local_once(move || crate::app::monitor_tick(&ui));
            }
        }
    };
    {
        let (weak, form, msg, refresh) = (Rc::downgrade(ui), form.clone(), msg.clone(), refresh.clone());
        save.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let existing = ui.borrow().hotspots.profiles.get(form.name.text().trim()).cloned();
            let (name, p) = form.read(existing.as_ref());
            let r = ui.borrow_mut().hotspots.put(&name, p);
            match r {
                Ok(()) => {
                    ui.borrow().hotspots.save();
                    msg.set_label(&tr!("Saved \"{}\".", name));
                    refresh();
                }
                Err(e) => msg.set_label(&e),
            }
        });
    }
    {
        let (weak, form, msg, refresh) = (Rc::downgrade(ui), form.clone(), msg.clone(), refresh.clone());
        delete.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let name = form.name.text().trim().to_string();
            let r = ui.borrow_mut().hotspots.remove(&name);
            match r {
                Ok(()) => {
                    ui.borrow().hotspots.save();
                    msg.set_label(&tr!("Deleted \"{}\".", name));
                    refresh();
                }
                Err(e) => msg.set_label(&e),
            }
        });
    }
    {
        let (weak, msg, refresh) = (Rc::downgrade(ui), msg.clone(), refresh.clone());
        import.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(path) = dirs::home_dir().map(|h| h.join(WIFI_HOTSPOT_PROFILES)) else { return };
            if !path.exists() {
                msg.set_label(&tr!("Not found: {}", path.display()));
                return;
            }
            let (n, skipped) = ui.borrow_mut().hotspots.import(&path);
            ui.borrow().hotspots.save();
            let mut t = tr!("Imported {} profile(s).", n);
            if !skipped.is_empty() {
                t.push_str(&tr!(" Skipped: {}", skipped.join("; ")));
            }
            msg.set_label(&t);
            refresh();
        });
    }

    // --- Cập nhật ---
    let rendered: Rc<RefCell<Option<Store>>> = Rc::default();
    let first = Rc::new(Cell::new(true));
    let weak = Rc::downgrade(ui);
    let update = {
        let (choose, switch, status, detail, qr, qr_text, qr_note, dev_list, list, form, updating) = (
            choose.clone(),
            switch.clone(),
            status.clone(),
            detail.clone(),
            qr.clone(),
            qr_text.clone(),
            qr_note.clone(),
            dev_list.clone(),
            list.clone(),
            form.clone(),
            updating.clone(),
        );
        move |u: &Ui| {
            let active = u.hotspot.as_ref().filter(|h| h.active);
            // Danh sách profile (dropdown + thẻ) khi đổi
            if rendered.borrow().as_ref() != Some(&u.hotspots) {
                *rendered.borrow_mut() = Some(u.hotspots.clone());
                let names = u.hotspots.names();
                let sel = choose.selected();
                choose.set_model(Some(&gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>())));
                let want = u
                    .hotspots
                    .last
                    .as_ref()
                    .and_then(|l| names.iter().position(|n| n == l))
                    .unwrap_or(sel as usize);
                choose.set_selected(want.min(names.len().saturating_sub(1)) as u32);
                while let Some(c) = list.first_child() {
                    list.remove(&c);
                }
                for n in &names {
                    let b = gtk::Button::with_label(n);
                    let (form, p, n) = (form.clone(), u.hotspots.profiles[n].clone(), n.clone());
                    b.connect_clicked(move |_| form.load(&n, &p));
                    list.insert(&b, -1);
                }
                if first.replace(false)
                    && let Some(n) = names.get(choose.selected() as usize)
                {
                    form.load(n, &u.hotspots.profiles[n]);
                }
            }
            updating.set(true);
            switch.set_active(active.is_some());
            switch.set_state(active.is_some());
            updating.set(false);
            switch.set_sensitive(!u.hotspot_busy && u.helper.is_some());
            choose.set_sensitive(active.is_none() && !u.hotspot_busy);
            match (active, u.hotspot_busy, &u.helper) {
                (_, true, _) => {
                    status.set_label(tr!("Working…"));
                    detail.set_label(tr!("Starting the hotspot takes a few seconds."));
                }
                (_, _, None) => {
                    status.set_label(tr!("No helper"));
                    detail.set_label(tr!("The helper is needed to start the hotspot (make install-helper)."));
                }
                (Some(h), _, _) => {
                    status.set_label(&tr!("Broadcasting \"{}\"", h.ssid));
                    detail.set_label(&tr!("Profile {} · {} · {} device(s)", h.profile, h.address, h.clients.len()));
                }
                (None, _, _) => {
                    status.set_label(tr!("Off"));
                    detail.set_label(tr!("Choose a profile, then turn on the switch."));
                }
            }
            // QR theo profile đang phát, hoặc profile đang chọn
            let shown = active
                .and_then(|h| u.hotspots.profiles.get(&h.profile))
                .or_else(|| {
                    u.hotspots
                        .names()
                        .get(choose.selected() as usize)
                        .and_then(|n| u.hotspots.profiles.get(n))
                });
            *qr_text.borrow_mut() = shown.map(wifi_qr_text).unwrap_or_default();
            qr_note.set_label(shown.map_or("", |p| if p.password.is_empty() { tr!("Open network") } else { "WPA2" }));
            qr.queue_draw();
            while let Some(c) = dev_list.first_child() {
                dev_list.remove(&c);
            }
            match active {
                Some(h) if !h.clients.is_empty() => {
                    for c in &h.clients {
                        let name = if c.host == "?" { tr!("(no name)") } else { &c.host };
                        let l = label(
                            &format!("{name}   {}   {}   {}   {}", c.ip, c.mac, c.signal, c.time),
                            "qk-dim",
                        );
                        l.set_halign(gtk::Align::Start);
                        dev_list.append(&l);
                    }
                }
                Some(_) => dev_list.append(&label(tr!("No devices yet."), "qk-dim")),
                None => dev_list.append(&label(tr!("Turn on the hotspot to see devices."), "qk-dim")),
            }
            if let Some(l) = dev_list.last_child() {
                l.set_halign(gtk::Align::Start);
            }
        }
    };
    let _ = weak;
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(update)),
        panel: None,
    }
}
