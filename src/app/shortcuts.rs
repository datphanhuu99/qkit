//! Phím tắt toàn cục qua GNOME custom keybindings (gsettings): mỗi phím chạy `qkit --action <tên>`.
//! QKit không giữ hook bàn phím nào; GNOME gọi lệnh khi bấm phím, tiến trình QKit đang chạy nhận action.
use qkit::tr;
use gtk::{gio, prelude::*};
use std::{collections::BTreeMap, fs, path::PathBuf};

const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const PATH_PREFIX: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/qkit-";
/// Schema chứa phím tắt hệ thống để dò trùng.
const SCHEMAS: [&str; 5] = [
    "org.gnome.desktop.wm.keybindings",
    "org.gnome.shell.keybindings",
    "org.gnome.mutter.keybindings",
    "org.gnome.mutter.wayland.keybindings",
    MEDIA_KEYS,
];

/// (tên action, nhãn, các phím gợi ý theo thứ tự ưu tiên).
pub(crate) const ACTIONS: [(&str, &str, &[&str]); 4] = [
    ("open", "Open QKit", &["<Super>q", "<Super><Alt>q"]),
    ("power-cycle", "Switch performance mode", &["<Super><Alt>p", "<Super><Shift>p"]),
    ("music-toggle", "Play / pause music", &["<Super><Alt>space", "<Super><Alt>m"]),
    ("hotspot-toggle", "Toggle hotspot", &["<Super><Alt>h", "<Super><Shift>h"]),
];

pub(crate) fn label_of(action: &str) -> &'static str {
    ACTIONS.iter().find(|a| a.0 == action).map_or("", |a| tr!(a.1))
}

#[derive(Default, Clone, PartialEq, Debug)]
pub(crate) struct Shortcuts {
    /// action -> phím (chuỗi gtk, rỗng = chưa gán).
    pub map: BTreeMap<String, String>,
    pub initialized: bool,
}

impl Shortcuts {
    fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("qkit/shortcuts.json"))
    }
    pub(crate) fn load() -> Self {
        let parsed: Option<BTreeMap<String, String>> = Self::path()
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok());
        Self {
            initialized: parsed.is_some(),
            map: parsed.unwrap_or_default(),
        }
    }
    pub(crate) fn save(&self) {
        if let (Some(p), Ok(j)) = (Self::path(), serde_json::to_vec_pretty(&self.map)) {
            if let Some(d) = p.parent() {
                let _ = fs::create_dir_all(d);
            }
            let _ = fs::write(p, j);
        }
    }
    pub(crate) fn binding(&self, action: &str) -> &str {
        self.map.get(action).map_or("", String::as_str)
    }
}

/// Chuẩn hoá phím để so sánh ("<Super>Q" == "<super>q").
fn normalize(accel: &str) -> Option<(gtk::gdk::Key, gtk::gdk::ModifierType)> {
    gtk::accelerator_parse(accel)
}

/// Phím tắt người dùng đọc được ("Super+Q").
pub(crate) fn pretty(accel: &str) -> String {
    if accel.is_empty() {
        return tr!("not set").into();
    }
    normalize(accel).map_or_else(|| accel.to_string(), |(k, m)| {
        gtk::accelerator_get_label(k, m).to_string()
    })
}

/// Tên mô tả nơi đang dùng phím `wanted`, nếu trùng (bỏ qua các phím của chính QKit). Hàm thuần.
pub(crate) fn conflict_in(existing: &[(String, Vec<String>)], wanted: &str) -> Option<String> {
    let want = normalize(wanted)?;
    existing
        .iter()
        .find(|(_, accels)| accels.iter().any(|a| normalize(a) == Some(want)))
        .map(|(name, _)| name.clone())
}

fn schema_exists(id: &str) -> bool {
    gio::SettingsSchemaSource::default().is_some_and(|s| s.lookup(id, true).is_some())
}

/// Mọi phím đang dùng trong GNOME (không tính phím QKit).
fn system_bindings() -> Vec<(String, Vec<String>)> {
    let mut out = vec![];
    for id in SCHEMAS {
        let Some(src) = gio::SettingsSchemaSource::default() else {
            continue;
        };
        let Some(schema) = src.lookup(id, true) else {
            continue;
        };
        let settings = gio::Settings::new(id);
        for key in schema.list_keys() {
            let accels: Vec<String> = settings.value(&key).get::<Vec<String>>().unwrap_or_else(|| {
                settings.value(&key).get::<String>().into_iter().collect()
            });
            if accels.iter().any(|a| a.contains('<')) {
                out.push((format!("{id} {key}"), accels));
            }
        }
    }
    for path in custom_paths().iter().filter(|p| !p.starts_with(PATH_PREFIX)) {
        let s = gio::Settings::with_path(CUSTOM_SCHEMA, path);
        out.push((tr!("custom shortcut \"{}\"", s.string("name")), vec![s.string("binding").to_string()]));
    }
    out
}

fn custom_paths() -> Vec<String> {
    if !schema_exists(MEDIA_KEYS) {
        return vec![];
    }
    gio::Settings::new(MEDIA_KEYS)
        .strv("custom-keybindings")
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Tìm xem `wanted` đã được dùng chưa (trừ `own_action` của QKit): trả về mô tả nơi trùng.
pub(crate) fn conflict(wanted: &str, own: &Shortcuts, own_action: &str) -> Option<String> {
    let mut all = system_bindings();
    all.extend(
        own.map
            .iter()
            .filter(|(a, b)| a.as_str() != own_action && !b.is_empty())
            .map(|(a, b)| (format!("QKit: {}", label_of(a)), vec![b.clone()])),
    );
    conflict_in(&all, wanted)
}

/// Lệnh GNOME sẽ chạy khi bấm phím.
pub(crate) fn command_line(exe: &str, action: &str) -> String {
    format!("{} --action {action}", shell_quote(exe))
}
fn shell_quote(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn path_of(action: &str) -> String {
    format!("{PATH_PREFIX}{action}/")
}

/// Ghi các phím của QKit vào GNOME: bỏ mục cũ của QKit, thêm mục cho phím đã gán; mục của người khác giữ nguyên.
pub(crate) fn apply(s: &Shortcuts) -> Result<(), String> {
    if !schema_exists(MEDIA_KEYS) || !schema_exists(CUSTOM_SCHEMA) {
        return Err(tr!("GNOME shortcuts not found (GNOME Settings Daemon is required)").into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy();
    let media = gio::Settings::new(MEDIA_KEYS);
    let mut paths: Vec<String> = custom_paths()
        .into_iter()
        .filter(|p| !p.starts_with(PATH_PREFIX))
        .collect();
    for (action, label, _) in ACTIONS {
        let path = path_of(action);
        let slot = gio::Settings::with_path(CUSTOM_SCHEMA, &path);
        let binding = s.binding(action);
        if binding.is_empty() {
            slot.reset("name");
            slot.reset("command");
            slot.reset("binding");
        } else {
            slot.set_string("name", &format!("QKit: {label}")).map_err(|e| e.to_string())?;
            slot.set_string("command", &command_line(&exe, action)).map_err(|e| e.to_string())?;
            slot.set_string("binding", binding).map_err(|e| e.to_string())?;
            paths.push(path);
        }
    }
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    media.set_strv("custom-keybindings", refs).map_err(|e| e.to_string())?;
    gio::Settings::sync();
    Ok(())
}

/// Lần đầu: tự gán phím gợi ý không trùng với ai.
pub(crate) fn auto_assign(s: &mut Shortcuts) {
    for (action, _, candidates) in ACTIONS {
        if !s.binding(action).is_empty() {
            continue;
        }
        let pick = candidates.iter().find(|c| conflict(c, s, action).is_none());
        s.map.insert(action.to_string(), pick.map_or(String::new(), |c| (*c).to_string()));
    }
    s.initialized = true;
}

/// Đặt/xoá phím cho một action: kiểm trùng, lưu, ghi gsettings. `Err` mang câu báo cho người dùng.
pub(crate) fn assign(s: &mut Shortcuts, action: &str, binding: &str) -> Result<(), String> {
    if !binding.is_empty() {
        if normalize(binding).is_none() {
            return Err(tr!("Invalid key combination").into());
        }
        if let Some(who) = conflict(binding, s, action) {
            return Err(tr!("{} is already used by {}", pretty(binding), who));
        }
    }
    s.map.insert(action.to_string(), binding.to_string());
    s.initialized = true;
    s.save();
    apply(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_quotes_paths() {
        assert_eq!(command_line("/home/u/.local/bin/qkit", "open"), "/home/u/.local/bin/qkit --action open");
        assert_eq!(command_line("/my dir/qkit", "x"), "'/my dir/qkit' --action x");
        assert_eq!(command_line("/a'b/qkit", "x"), "'/a'\\''b/qkit' --action x");
    }
    #[test]
    fn action_paths_are_ours() {
        assert!(path_of("open").starts_with(PATH_PREFIX) && path_of("open").ends_with('/'));
        assert_eq!(label_of("hotspot-toggle"), tr!("Toggle hotspot"));
    }
    #[test]
    fn default_candidates_are_unique() {
        let mut all: Vec<&str> = ACTIONS.iter().flat_map(|a| a.2.iter().copied()).collect();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
    }
    #[test]
    fn detects_conflicts_ignoring_case_and_order() {
        if gtk::init().is_err() {
            return; // không có màn hình (CI): chỉ kiểm được phần chuỗi
        }
        let existing = vec![
            ("wm close".to_string(), vec!["<Alt>F4".to_string()]),
            ("shell".to_string(), vec!["<Super>q".to_string(), "<Primary><Alt>t".to_string()]),
        ];
        assert_eq!(conflict_in(&existing, "<super>Q").as_deref(), Some("shell"));
        assert_eq!(conflict_in(&existing, "<Alt><Primary>t").as_deref(), Some("shell"));
        assert_eq!(conflict_in(&existing, "<Alt>F4").as_deref(), Some("wm close"));
        assert_eq!(conflict_in(&existing, "<Super>h"), None);
    }
    #[test]
    fn json_roundtrip_of_bindings() {
        let mut m = BTreeMap::new();
        m.insert("open".to_string(), "<Super>q".to_string());
        let j = serde_json::to_string(&m).unwrap();
        let back: BTreeMap<String, String> = serde_json::from_str(&j).unwrap();
        assert_eq!(back, m);
    }
}
