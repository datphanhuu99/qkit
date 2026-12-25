//! Danh sách bài + con trỏ phát (tuần tự/trộn, lặp). Thuần dữ liệu, có test.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Track {
    pub title: String,
    /// Link YouTube/HTTP hoặc đường dẫn file.
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    /// Hết danh sách thì dừng.
    #[default]
    Off,
    /// Hết danh sách thì quay lại đầu.
    All,
    /// Lặp một bài.
    One,
}
impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Playlist {
    tracks: Vec<Track>,
    /// Thứ tự phát (hoán vị chỉ số bài); trộn thì xáo, không thì 0..n.
    order: Vec<usize>,
    pos: Option<usize>,
    shuffle: bool,
    seed: u64,
}

fn xorshift(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

impl Playlist {
    pub fn new(tracks: Vec<Track>, shuffle: bool, seed: u64) -> Self {
        let mut p = Self {
            order: (0..tracks.len()).collect(),
            tracks,
            pos: None,
            shuffle,
            seed: seed.max(1),
        };
        p.reorder();
        p
    }
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }
    pub fn len(&self) -> usize {
        self.tracks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
    pub fn shuffle(&self) -> bool {
        self.shuffle
    }
    /// Chỉ số bài đang phát.
    pub fn current(&self) -> Option<usize> {
        self.order.get(self.pos?).copied()
    }
    pub fn current_track(&self) -> Option<&Track> {
        self.tracks.get(self.current()?)
    }
    /// Dựng lại `order`, giữ bài hiện tại ở đầu khi trộn.
    fn reorder(&mut self) {
        let cur = self.current();
        let n = self.tracks.len();
        if self.shuffle {
            let first = cur.unwrap_or(usize::MAX);
            let mut rest: Vec<usize> = (0..n).filter(|i| *i != first).collect();
            for i in (1..rest.len()).rev() {
                let j = (xorshift(&mut self.seed) % (i as u64 + 1)) as usize;
                rest.swap(i, j);
            }
            self.order = cur.into_iter().chain(rest).collect();
            self.pos = cur.map(|_| 0);
        } else {
            self.order = (0..n).collect();
            self.pos = cur;
        }
    }
    pub fn set_shuffle(&mut self, on: bool) {
        self.shuffle = on;
        self.reorder();
    }
    pub fn set_current(&mut self, track: usize) {
        if track >= self.tracks.len() {
            return;
        }
        if self.shuffle {
            // Đưa bài được chọn lên đầu thứ tự trộn.
            let at = self.order.iter().position(|i| *i == track).unwrap_or(0);
            self.order.swap(0, at);
            self.pos = Some(0);
        } else {
            self.pos = Some(track);
        }
    }
    pub fn add(&mut self, t: Track) {
        let cur = self.current();
        self.tracks.push(t);
        self.pos = None;
        self.restore(cur);
    }
    pub fn add_many(&mut self, ts: impl IntoIterator<Item = Track>) {
        let cur = self.current();
        self.tracks.extend(ts);
        self.pos = None;
        self.restore(cur);
    }
    fn restore(&mut self, cur: Option<usize>) {
        self.order = (0..self.tracks.len()).collect();
        self.pos = cur;
        self.reorder();
    }
    /// Xoá bài `i`; trả về true nếu đó là bài đang phát.
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.tracks.len() {
            return false;
        }
        let cur = self.current();
        self.tracks.remove(i);
        let was_current = cur == Some(i);
        let cur = match cur {
            Some(c) if c == i => None,
            Some(c) if c > i => Some(c - 1),
            other => other,
        };
        self.restore(cur);
        was_current
    }
    /// Đổi chỗ bài `i` với bài kế (lên: `up`). Trả về vị trí mới nếu có đổi.
    pub fn move_track(&mut self, i: usize, up: bool) -> Option<usize> {
        let j = if up { i.checked_sub(1)? } else { i + 1 };
        if i >= self.tracks.len() || j >= self.tracks.len() {
            return None;
        }
        let cur = self.current();
        self.tracks.swap(i, j);
        let cur = cur.map(|c| if c == i { j } else if c == j { i } else { c });
        self.restore(cur);
        Some(j)
    }
    /// Bài kế. `auto`: do bài vừa hết (tôn trọng Lặp một bài / dừng ở cuối); bấm Next tay thì luôn qua bài/quay vòng.
    pub fn next(&mut self, repeat: Repeat, auto: bool) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let Some(pos) = self.pos else {
            self.pos = Some(0);
            return self.current();
        };
        if auto && repeat == Repeat::One {
            return self.current();
        }
        let last = pos + 1 >= self.order.len();
        if last && auto && repeat == Repeat::Off {
            return None;
        }
        self.pos = Some(if last { 0 } else { pos + 1 });
        self.current()
    }
    pub fn prev(&mut self) -> Option<usize> {
        if self.order.is_empty() {
            return None;
        }
        let n = self.order.len();
        self.pos = Some(self.pos.map_or(n - 1, |p| (p + n - 1) % n));
        self.current()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(n: &str) -> Track {
        Track {
            title: n.into(),
            url: n.into(),
        }
    }
    fn list(n: &[&str], shuffle: bool) -> Playlist {
        Playlist::new(n.iter().map(|s| t(s)).collect(), shuffle, 7)
    }
    fn title(p: &Playlist) -> String {
        p.current_track().unwrap().title.clone()
    }

    #[test]
    fn sequential_next_prev_wrap() {
        let mut p = list(&["a", "b", "c"], false);
        p.next(Repeat::Off, false);
        assert_eq!(title(&p), "a");
        assert_eq!(p.prev(), Some(2));
        let seq: Vec<_> = (0..4).map(|_| { p.next(Repeat::Off, false); title(&p) }).collect();
        assert_eq!(seq, ["a", "b", "c", "a"]);
    }
    #[test]
    fn auto_advance_respects_repeat() {
        let mut p = list(&["a", "b"], false);
        p.set_current(1);
        assert_eq!(p.next(Repeat::Off, true), None, "hết danh sách thì dừng");
        assert_eq!(p.next(Repeat::All, true), Some(0));
        assert_eq!(p.next(Repeat::One, true), Some(0), "lặp một bài");
        assert_eq!(p.next(Repeat::One, false), Some(1), "Next tay vẫn qua bài");
    }
    #[test]
    fn shuffle_keeps_current_and_visits_all() {
        let mut p = list(&["a", "b", "c", "d", "e"], false);
        p.set_current(1);
        p.set_shuffle(true);
        assert_eq!(title(&p), "b");
        let mut seen = vec![title(&p)];
        for _ in 0..4 {
            p.next(Repeat::All, true);
            seen.push(title(&p));
        }
        let playing = title(&p);
        seen.sort();
        assert_eq!(seen, ["a", "b", "c", "d", "e"]);
        p.set_shuffle(false);
        assert_eq!(title(&p), playing, "tắt trộn không đổi bài đang phát");
        p.next(Repeat::All, true);
        let order = ["a", "b", "c", "d", "e"];
        let i = order.iter().position(|x| *x == playing).unwrap();
        assert_eq!(title(&p), order[(i + 1) % 5]);
    }
    #[test]
    fn add_remove_move_keep_playing_track() {
        let mut p = list(&["a", "b", "c"], false);
        p.set_current(1);
        p.add(t("d"));
        assert_eq!(title(&p), "b");
        assert_eq!(p.move_track(1, true), Some(0));
        assert_eq!(title(&p), "b", "bài đang phát đi theo khi đổi chỗ");
        assert_eq!(p.current(), Some(0));
        assert_eq!(p.move_track(0, true), None);
        assert!(!p.remove(2));
        assert_eq!(title(&p), "b");
        assert!(p.remove(0), "xoá đúng bài đang phát");
        assert_eq!(p.current(), None);
        assert_eq!(p.len(), 2);
    }
    #[test]
    fn empty_is_safe() {
        let mut p = Playlist::default();
        assert!(p.next(Repeat::All, true).is_none() && p.prev().is_none() && p.current().is_none());
        assert!(!p.remove(3) && p.move_track(0, false).is_none());
        assert_eq!(Repeat::Off.cycle().cycle().cycle(), Repeat::Off);
    }
}
