//! Trang Nhạc: dán link YouTube, danh sách bài, điều khiển, âm lượng/tắt tiếng, quản lý yt-dlp.
use qkit::tr;
use super::{PageUi, scrolled};
use crate::app::{
    Shared, Ui,
    music::{self, PlayState},
    widgets::{column, label, page_shell},
};
use gtk::{gio, glib, prelude::*};
use qkit::music::{
    playlist::{Repeat, Track},
    youtube,
};
use std::{cell::{Cell, RefCell}, rc::Rc};

type Key = (Vec<Track>, Option<usize>, PlayState);

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(tip));
    b.add_css_class("flat");
    b
}

fn describe(s: &youtube::Status) -> String {
    match (&s.path, &s.version) {
        (None, _) => tr!("yt-dlp: not installed").into(),
        (Some(p), v) => format!(
            "yt-dlp {} ({}: {})",
            v.as_deref().unwrap_or(tr!("unknown version")),
            if s.from_path { tr!("in PATH") } else { tr!("managed by QKit") },
            p.display()
        ),
    }
}

/// Khu quản lý yt-dlp: không tải gì nếu người dùng không bấm; luôn kiểm SHA-256.
fn ytdlp_section() -> gtk::Box {
    let card = column(8);
    card.add_css_class("qk-card");
    let title = label("YT-DLP", "qk-tile-title");
    title.set_halign(gtk::Align::Start);
    let status = label(tr!("yt-dlp: checking…"), "qk-dim");
    status.set_halign(gtk::Align::Start);
    status.set_wrap(true);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let install = gtk::Button::with_label(tr!("Download yt-dlp"));
    let remove = gtk::Button::with_label(tr!("Remove QKit's copy"));
    row.append(&install);
    row.append(&remove);
    card.append(&title);
    card.append(&status);
    card.append(&row);

    let refresh = {
        let (status, install, remove) = (status.clone(), install.clone(), remove.clone());
        Rc::new(move |note: Option<String>| {
            status.set_label(tr!("yt-dlp: checking…"));
            for b in [&install, &remove] {
                b.set_sensitive(false);
            }
            let (status, install, remove) = (status.clone(), install.clone(), remove.clone());
            glib::spawn_future_local(async move {
                let s = gio::spawn_blocking(youtube::status).await.ok();
                let Some(s) = s else { return };
                let managed = youtube::managed_path().is_some_and(|p| p.exists());
                status.set_label(&match note {
                    Some(n) => format!("{n}\n{}", describe(&s)),
                    None => describe(&s),
                });
                install.set_label(if managed { tr!("Update yt-dlp") } else { tr!("Download yt-dlp") });
                install.set_sensitive(true);
                remove.set_sensitive(managed);
            });
        })
    };
    refresh(None);
    {
        let (refresh, status, install, remove) = (refresh.clone(), status.clone(), install.clone(), remove.clone());
        install.clone().connect_clicked(move |b| {
            let managed = youtube::managed_path().is_some_and(|p| p.exists());
            let dialog = gtk::MessageDialog::builder()
                .modal(true)
                .message_type(gtk::MessageType::Question)
                .buttons(gtk::ButtonsType::None)
                .text(if managed { tr!("Update yt-dlp?") } else { tr!("Download yt-dlp?") })
                .secondary_text(
                    tr!("QKit will download yt-dlp_linux and SHA2-256SUMS from github.com/yt-dlp/yt-dlp, verify the SHA-256, \
                     then install it to ~/.local/share/qkit/bin/yt-dlp. QKit downloads nothing unless you click."),
                )
                .build();
            dialog.set_transient_for(b.root().and_downcast::<gtk::Window>().as_ref());
            dialog.add_button(tr!("Cancel"), gtk::ResponseType::Cancel);
            dialog.add_button(tr!("Download"), gtk::ResponseType::Accept);
            dialog.set_default_response(gtk::ResponseType::Cancel);
            let (refresh, status, install, remove) = (refresh.clone(), status.clone(), install.clone(), remove.clone());
            dialog.connect_response(move |d, r| {
                if r == gtk::ResponseType::Accept {
                    status.set_label(tr!("yt-dlp: downloading and verifying…"));
                    install.set_sensitive(false);
                    remove.set_sensitive(false);
                    let refresh = refresh.clone();
                    glib::spawn_future_local(async move {
                        let r = gio::spawn_blocking(youtube::install_managed)
                            .await
                            .unwrap_or_else(|_| Err(tr!("interrupted").into()));
                        refresh(Some(match r {
                            Ok(()) => tr!("Installed; checksum verified.").to_string(),
                            Err(e) => tr!("Error: {}", e),
                        }));
                    });
                }
                d.close();
            });
            dialog.present();
        });
    }
    {
        let refresh = refresh.clone();
        remove.connect_clicked(move |_| {
            refresh(Some(match youtube::remove_managed() {
                Ok(()) => tr!("Removed QKit's copy.").to_string(),
                Err(e) => tr!("Error: {}", e),
            }));
        });
    }
    card
}

pub(super) fn build(ui: &Shared) -> PageUi {
    let page = page_shell(
        tr!("Music"),
        tr!("Play YouTube audio in the background: no ads, no video window. Keyboard media keys work."),
    );

    // Thêm link
    let add_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let entry = gtk::Entry::builder()
        .placeholder_text(tr!("Paste a YouTube video or playlist link…"))
        .hexpand(true)
        .build();
    let add = gtk::Button::with_label(tr!("Add"));
    add.add_css_class("suggested-action");
    add_row.append(&entry);
    add_row.append(&add);
    page.append(&add_row);
    let do_add = {
        let (weak, entry) = (Rc::downgrade(ui), entry.clone());
        Rc::new(move || {
            if let Some(ui) = weak.upgrade() {
                music::add_link(&ui, &entry.text());
                entry.set_text("");
                crate::app::monitor_tick_soon(&ui);
            }
        })
    };
    {
        let f = do_add.clone();
        add.connect_clicked(move |_| f());
        let f = do_add.clone();
        entry.connect_activate(move |_| f());
    }
    let msg = label("", "qk-dim");
    msg.set_halign(gtk::Align::Start);
    msg.set_wrap(true);
    page.append(&msg);

    // Điều khiển
    let card = column(10);
    card.add_css_class("qk-card");
    let now = label(tr!("Not playing"), "qk-tile-value");
    now.set_halign(gtk::Align::Start);
    now.set_ellipsize(gtk::pango::EllipsizeMode::End);
    now.set_max_width_chars(48);
    card.append(&now);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let prev = gtk::Button::with_label("⏮");
    let play = gtk::Button::with_label(tr!("Play"));
    play.add_css_class("suggested-action");
    let nextb = gtk::Button::with_label("⏭");
    let stopb = gtk::Button::with_label(tr!("Stop"));
    prev.set_tooltip_text(Some(tr!("Previous")));
    nextb.set_tooltip_text(Some(tr!("Next")));
    let repeat = gtk::Button::with_label(tr!("Repeat: …"));
    let shuffle = gtk::Button::with_label(tr!("Shuffle: …"));
    for b in [&prev, &play, &nextb, &stopb, &repeat, &shuffle] {
        controls.append(b);
    }
    card.append(&controls);
    let vol_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let mute = gtk::Button::with_label(tr!("Mute"));
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0., 100., 5.);
    scale.set_hexpand(true);
    scale.set_draw_value(true);
    scale.set_value_pos(gtk::PositionType::Right);
    vol_row.append(&mute);
    vol_row.append(&scale);
    card.append(&vol_row);
    let note = label("", "qk-dim");
    note.set_halign(gtk::Align::Start);
    note.set_wrap(true);
    card.append(&note);
    page.append(&card);

    for (b, f) in [
        (&prev, music::prev as fn(&Shared)),
        (&play, music::toggle),
        (&nextb, music::next),
        (&stopb, music::stop),
        (&repeat, music::cycle_repeat),
        (&shuffle, music::toggle_shuffle),
        (&mute, music::toggle_mute),
    ] {
        let weak = Rc::downgrade(ui);
        b.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                f(&ui);
                crate::app::monitor_tick_soon(&ui);
            }
        });
    }
    {
        let weak = Rc::downgrade(ui);
        scale.connect_value_changed(move |s| {
            if let Some(ui) = weak.upgrade()
                && let Ok(cur) = ui.try_borrow()
                && cur.music.volume != s.value() as u32
            {
                drop(cur);
                music::set_volume(&ui, s.value() as u32);
            }
        });
    }

    // Danh sách
    let list_card = column(6);
    list_card.add_css_class("qk-card");
    let list_title = label(tr!("PLAYLIST"), "qk-tile-title");
    list_title.set_halign(gtk::Align::Start);
    list_card.append(&list_title);
    let rows = column(2);
    list_card.append(&rows);
    page.append(&list_card);
    page.append(&ytdlp_section());

    let key: Rc<RefCell<Option<Key>>> = Rc::default();
    let first = Rc::new(Cell::new(true));
    let weak = Rc::downgrade(ui);
    let update = move |u: &Ui| {
        let m = &u.music;
        if first.replace(false) {
            scale.set_value(f64::from(m.volume));
        }
        msg.set_label(&m.message);
        let title = m.title();
        now.set_label(match m.state {
            PlayState::Stopped => tr!("Not playing"),
            _ => &title,
        });
        play.set_label(if m.state == PlayState::Playing { tr!("Pause") } else { tr!("Play") });
        repeat.set_label(match m.repeat {
            Repeat::Off => tr!("Repeat: off"),
            Repeat::All => tr!("Repeat: all"),
            Repeat::One => tr!("Repeat: one"),
        });
        shuffle.set_label(if m.list.shuffle() { tr!("Shuffle: on") } else { tr!("Shuffle: off") });
        mute.set_label(if m.muted { tr!("Unmute") } else { tr!("Mute") });
        note.set_label(m.player_hint());
        add.set_sensitive(!m.busy);
        let k = (m.list.tracks().to_vec(), m.list.current(), m.state);
        if key.borrow().as_ref() == Some(&k) {
            return;
        }
        while let Some(c) = rows.first_child() {
            rows.remove(&c);
        }
        if k.0.is_empty() {
            rows.append(&label(tr!("No tracks yet. Paste a link above and click Add."), "qk-dim"));
        }
        for (i, t) in k.0.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let current = k.1 == Some(i) && k.2 != PlayState::Stopped;
            let name = label(&format!("{}{}", if current { "▶ " } else { "" }, t.title), if current { "phase" } else { "qk-dim" });
            name.set_hexpand(true);
            name.set_halign(gtk::Align::Start);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            name.set_max_width_chars(60);
            row.append(&name);
            for (icon, tip, act) in [
                ("media-playback-start-symbolic", tr!("Play this track"), 0),
                ("go-up-symbolic", tr!("Up"), 1),
                ("go-down-symbolic", tr!("Down"), 2),
                ("user-trash-symbolic", tr!("Remove"), 3),
            ] {
                let b = icon_button(icon, tip);
                let weak = weak.clone();
                b.connect_clicked(move |_| {
                    if let Some(ui) = weak.upgrade() {
                        match act {
                            0 => music::start(&ui, i),
                            1 => music::move_track(&ui, i, true),
                            2 => music::move_track(&ui, i, false),
                            _ => music::remove(&ui, i),
                        }
                        crate::app::monitor_tick_soon(&ui);
                    }
                });
                row.append(&b);
            }
            rows.append(&row);
        }
        *key.borrow_mut() = Some(k);
    };
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(update)),
        panel: None,
    }
}
