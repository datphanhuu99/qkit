//! Thư viện nhạc của người dùng (`~/.config/qkit/music.json`).
use super::playlist::{Repeat, Track};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub volume: u32,
    pub muted: bool,
    pub repeat: Repeat,
    pub shuffle: bool,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            tracks: vec![],
            volume: 60,
            muted: false,
            repeat: Repeat::All,
            shuffle: false,
        }
    }
}
impl Library {
    fn path() -> Option<std::path::PathBuf> {
        dirs::config_dir().map(|d| d.join("qkit/music.json"))
    }
    pub fn load() -> Self {
        let Some(p) = Self::path() else {
            return Self::default();
        };
        let mut lib: Self = fs::read(p)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        lib.volume = lib.volume.min(100);
        lib
    }
    pub fn save(&self) {
        if let (Some(p), Ok(j)) = (Self::path(), serde_json::to_vec_pretty(self)) {
            if let Some(d) = p.parent() {
                let _ = fs::create_dir_all(d);
            }
            let _ = fs::write(p, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_file_fills_defaults() {
        let l: Library = serde_json::from_str(r#"{"volume":30,"repeat":"one"}"#).unwrap();
        assert_eq!((l.volume, l.repeat, l.muted), (30, Repeat::One, false));
        assert!(l.tracks.is_empty());
    }
}
