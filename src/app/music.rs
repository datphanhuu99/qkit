//! Nhạc nền: động cơ phát (mpv/ffplay), thêm link, danh sách; chạy trên luồng GTK, việc nặng ở luồng nền.
use qkit::tr;
use super::Shared;
use crate::tray::Command;
use gtk::{gio, glib};
use qkit::music::{
    library::Library,
    player::{self, Backend, Player},
    playlist::{Playlist, Repeat, Track},
    youtube,
};
use std::{path::PathBuf, rc::Rc, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PlayState {
    Stopped,
    Playing,
    Paused,
}

pub(crate) struct Music {
    pub list: Playlist,
    pub volume: u32,
    pub muted: bool,
    pub repeat: Repeat,
    pub state: PlayState,
    /// Thông báo/lỗi gần nhất cho trang Nhạc.
    pub message: String,
    /// Đang resolve/thêm link (chặn thao tác trùng).
    pub busy: bool,
    pub(super) player: Option<Player>,
    backend: Option<(Backend, PathBuf)>,
    generation: u64,
    poll: Option<glib::SourceId>,
    pub(super) mpris: Option<super::mpris::Mpris>,
    /// Để MPRIS gọi ngược về giao diện.
    pub(super) ui: Option<std::rc::Weak<std::cell::RefCell<super::Ui>>>,
}

impl Music {
    pub(crate) fn load() -> Self {
        let lib = Library::load();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        Self {
            list: Playlist::new(lib.tracks, lib.shuffle, seed),
            volume: lib.volume,
            muted: lib.muted,
            repeat: lib.repeat,
            state: PlayState::Stopped,
            message: String::new(),
            busy: false,
            player: None,
            backend: player::detect(),
            generation: 0,
            poll: None,
            mpris: None,
            ui: None,
        }
    }
    pub(crate) fn save(&self) {
        Library {
            tracks: self.list.tracks().to_vec(),
            volume: self.volume,
            muted: self.muted,
            repeat: self.repeat,
            shuffle: self.list.shuffle(),
        }
        .save();
    }
    pub(crate) fn title(&self) -> String {
        self.list
            .current_track()
            .map_or_else(String::new, |t| t.title.clone())
    }
    /// Gợi ý cho trang Nhạc về trình phát đang dùng.
    pub(crate) fn player_hint(&self) -> &'static str {
        match self.backend.as_ref().map(|b| b.0) {
            None => player::no_player(),
            Some(Backend::Ffplay) => tr!("Using ffplay: volume applies from the next track. Install mpv (sudo apt install mpv) for instant changes."),
            Some(Backend::Mpv) => "",
        }
    }
    pub(crate) fn active(&self) -> bool {
        self.state != PlayState::Stopped
    }
    /// Dừng hẳn (thoát QKit hoặc bấm Dừng): thả tiến trình phát.
    pub(crate) fn halt(&mut self) {
        self.generation += 1;
        self.player = None;
        self.state = PlayState::Stopped;
        if let Some(s) = self.poll.take() {
            s.remove();
        }
    }
}

/// Báo mọi nơi đang hiển thị trạng thái nhạc (icon, MPRIS) rồi lưu.
fn changed(ui: &Shared) {
    let mut u = ui.borrow_mut();
    u.sync_hub();
    super::mpris::sync(&mut u.music);
}

fn fail(ui: &Shared, msg: &str) {
    {
        let mut u = ui.borrow_mut();
        u.music.halt();
        u.music.message = msg.to_string();
    }
    changed(ui);
}

fn ensure_poll(ui: &Shared) {
    if ui.borrow().music.poll.is_some() {
        return;
    }
    let weak = Rc::downgrade(ui);
    let id = glib::timeout_add_seconds_local(1, move || {
        let Some(ui) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        poll(&ui)
    });
    ui.borrow_mut().music.poll = Some(id);
}

fn poll(ui: &Shared) -> glib::ControlFlow {
    let exit = {
        let mut u = ui.borrow_mut();
        match u.music.player.as_mut() {
            None => {
                u.music.poll = None;
                return glib::ControlFlow::Break;
            }
            Some(p) => p.try_exit(),
        }
    };
    let Some((status, played)) = exit else {
        return glib::ControlFlow::Continue;
    };
    {
        let mut u = ui.borrow_mut();
        u.music.player = None;
        u.music.poll = None;
    }
    if status.success() && played >= Duration::from_secs(2) {
        advance(ui, true);
    } else {
        fail(ui, &tr!("Cannot play this track (player exited: {}). Check the network/yt-dlp.", status));
    }
    glib::ControlFlow::Break
}

/// Qua bài kế. `auto`: bài vừa hết (dừng ở cuối nếu Lặp = Tắt).
fn advance(ui: &Shared, auto: bool) {
    let next = {
        let mut u = ui.borrow_mut();
        let repeat = u.music.repeat;
        u.music.list.next(repeat, auto)
    };
    match next {
        Some(i) => start(ui, i),
        None => {
            ui.borrow_mut().music.halt();
            changed(ui);
        }
    }
}

/// Bắt đầu phát bài `index` (đã nằm trong danh sách).
pub(crate) fn start(ui: &Shared, index: usize) {
    let (track, backend, volume, muted, generation) = {
        let mut u = ui.borrow_mut();
        let m = &mut u.music;
        let Some(track) = m.list.tracks().get(index).cloned() else {
            return;
        };
        m.list.set_current(index);
        m.player = None;
        m.generation += 1;
        (track, m.backend.clone(), m.volume, m.muted, m.generation)
    };
    let Some((backend, program)) = backend else {
        return fail(ui, player::no_player());
    };
    let ytdlp = if youtube::is_youtube(&track.url) {
        match youtube::require_ytdlp(youtube::find_ytdlp()) {
            Ok(p) => Some(p),
            Err(e) => return fail(ui, &e),
        }
    } else {
        None
    };
    let ipc = std::env::var_os("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join(format!("qkit-mpv-{}.sock", std::process::id())));
    {
        let mut u = ui.borrow_mut();
        u.music.state = PlayState::Playing;
        u.music.message.clear();
    }
    let launch = {
        let weak = Rc::downgrade(ui);
        move |url: String, ytdlp_for_mpv: Option<PathBuf>| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.borrow().music.generation != generation {
                return;
            }
            match Player::spawn(&program, backend, &url, volume, muted, ytdlp_for_mpv.as_deref(), ipc) {
                Ok(p) => {
                    ui.borrow_mut().music.player = Some(p);
                    ensure_poll(&ui);
                    changed(&ui);
                }
                Err(e) => fail(&ui, &e),
            }
        }
    };
    match (backend, ytdlp) {
        // mpv tự gọi yt-dlp; chỉ trỏ tới bản QKit quản lý khi PATH không có.
        (Backend::Mpv, y) => {
            let managed = y.filter(|p| youtube::find_in_path("yt-dlp").as_deref() != Some(p));
            launch(track.url, managed);
        }
        (Backend::Ffplay, Some(y)) => {
            ui.borrow_mut().music.busy = true;
            let url = track.url.clone();
            let weak = Rc::downgrade(ui);
            glib::spawn_future_local(async move {
                let r = gio::spawn_blocking(move || youtube::resolve(&y, &url).map(|r| r.0))
                    .await
                    .unwrap_or_else(|_| Err(tr!("resolve interrupted").into()));
                let Some(ui) = weak.upgrade() else { return };
                ui.borrow_mut().music.busy = false;
                match r {
                    Ok(direct) => launch(direct, None),
                    Err(e) => {
                        if ui.borrow().music.generation == generation {
                            fail(&ui, &e);
                        }
                    }
                }
            });
        }
        (Backend::Ffplay, None) => launch(track.url, None),
    }
    changed(ui);
}

/// Phát/tạm dừng/tiếp tục.
pub(crate) fn toggle(ui: &Shared) {
    let state = ui.borrow().music.state;
    match state {
        PlayState::Playing | PlayState::Paused => {
            let on = state == PlayState::Playing;
            {
                let mut u = ui.borrow_mut();
                if let Some(p) = u.music.player.as_mut() {
                    p.pause(on);
                }
                u.music.state = if on { PlayState::Paused } else { PlayState::Playing };
            }
            changed(ui);
        }
        PlayState::Stopped => {
            let target = {
                let mut u = ui.borrow_mut();
                let m = &mut u.music;
                if m.list.is_empty() {
                    m.message = tr!("The list is empty: paste a YouTube link and click Add.").into();
                    None
                } else {
                    Some(m.list.current().unwrap_or(0))
                }
            };
            match target {
                Some(i) => start(ui, i),
                None => changed(ui),
            }
        }
    }
}

pub(crate) fn next(ui: &Shared) {
    advance(ui, false);
}
pub(crate) fn prev(ui: &Shared) {
    let i = ui.borrow_mut().music.list.prev();
    if let Some(i) = i {
        start(ui, i);
    }
}
pub(crate) fn stop(ui: &Shared) {
    ui.borrow_mut().music.halt();
    changed(ui);
}

/// Áp âm lượng/tắt tiếng lên bài đang phát. mpv đổi tức thì qua IPC; ffplay không đổi được khi đang
/// phát nên âm lượng áp dụng từ bài kế, còn đổi tắt tiếng thì phát lại bài hiện tại.
fn apply_volume(ui: &Shared, mute_changed: bool) {
    let live = {
        let u = ui.borrow();
        u.music
            .player
            .as_ref()
            .map(|p| matches!(p.set_volume(u.music.volume, u.music.muted), Ok(true)))
    };
    if live == Some(false) && mute_changed && ui.borrow().music.state == PlayState::Playing {
        let cur = ui.borrow().music.list.current();
        if let Some(i) = cur {
            start(ui, i);
        }
    }
}
pub(crate) fn set_volume(ui: &Shared, volume: u32) {
    {
        let mut u = ui.borrow_mut();
        u.music.volume = volume.min(100);
        u.music.save();
    }
    apply_volume(ui, false);
}
pub(crate) fn toggle_mute(ui: &Shared) {
    {
        let mut u = ui.borrow_mut();
        u.music.muted = !u.music.muted;
        u.music.save();
    }
    apply_volume(ui, true);
    changed(ui);
}
pub(crate) fn cycle_repeat(ui: &Shared) {
    let mut u = ui.borrow_mut();
    u.music.repeat = u.music.repeat.cycle();
    u.music.save();
}
pub(crate) fn toggle_shuffle(ui: &Shared) {
    let mut u = ui.borrow_mut();
    let on = !u.music.list.shuffle();
    u.music.list.set_shuffle(on);
    u.music.save();
}
pub(crate) fn remove(ui: &Shared, i: usize) {
    let was_current = {
        let mut u = ui.borrow_mut();
        let was = u.music.list.remove(i);
        u.music.save();
        was
    };
    if was_current {
        stop(ui);
    }
}
pub(crate) fn move_track(ui: &Shared, i: usize, up: bool) {
    let mut u = ui.borrow_mut();
    u.music.list.move_track(i, up);
    u.music.save();
}

fn default_title(url: &str) -> String {
    let t = url.trim().trim_end_matches('/');
    t.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(t).to_string()
}

/// Thêm link: video -> một bài; playlist YouTube -> mở rộng thành nhiều bài (cần yt-dlp).
pub(crate) fn add_link(ui: &Shared, url: &str) {
    let url = url.trim().to_string();
    if url.is_empty() {
        return;
    }
    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with('/')) {
        ui.borrow_mut().music.message = tr!("The link must start with https:// (or be a file path).").into();
        return;
    }
    if ui.borrow().music.list.tracks().iter().any(|t| t.url == url) {
        ui.borrow_mut().music.message = tr!("This link is already in the list.").into();
        return;
    }
    let is_yt = youtube::is_youtube(&url);
    let ytdlp = youtube::find_ytdlp();
    if is_yt && ytdlp.is_none() {
        ui.borrow_mut().music.message = youtube::needs_ytdlp().into();
        return;
    }
    ui.borrow_mut().music.busy = is_yt;
    ui.borrow_mut().music.message = if is_yt { tr!("Fetching info…").into() } else { String::new() };
    let weak = Rc::downgrade(ui);
    glib::spawn_future_local(async move {
        let u2 = url.clone();
        let result = gio::spawn_blocking(move || -> Result<Vec<Track>, String> {
            match (&ytdlp, is_yt) {
                (Some(y), true) if youtube::is_playlist(&u2) => Ok(youtube::list_playlist(y, &u2)?
                    .into_iter()
                    .map(|(title, url)| Track { title, url })
                    .collect()),
                (Some(y), true) => Ok(vec![Track {
                    title: youtube::fetch_title(y, &u2).unwrap_or_else(|| default_title(&u2)),
                    url: u2,
                }]),
                _ => Ok(vec![Track {
                    title: default_title(&u2),
                    url: u2,
                }]),
            }
        })
        .await
        .unwrap_or_else(|_| Err(tr!("interrupted").into()));
        let Some(ui) = weak.upgrade() else { return };
        {
            let mut u = ui.borrow_mut();
            u.music.busy = false;
            match result {
                Ok(tracks) => {
                    let n = tracks.len();
                    let known: Vec<String> = u.music.list.tracks().iter().map(|t| t.url.clone()).collect();
                    u.music.list.add_many(tracks.into_iter().filter(|t| !known.contains(&t.url)));
                    u.music.save();
                    u.music.message = tr!("Added {} track(s).", n);
                }
                Err(e) => u.music.message = e,
            }
        }
        changed(&ui);
    });
}

/// Lệnh từ icon/phím tắt/MPRIS.
pub(crate) fn command(ui: &Shared, c: Command) {
    match c {
        Command::MusicToggle => toggle(ui),
        Command::MusicNext => next(ui),
        Command::MusicPrev => prev(ui),
        Command::MusicMute => toggle_mute(ui),
        Command::MusicStop => stop(ui),
        _ => {}
    }
}
