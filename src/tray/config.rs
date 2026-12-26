use serde::{Deserialize, Serialize};
use std::fs;

/// Chữ nhiệt độ hiện cạnh tên profile trên icon quạt.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThermalLabel {
    #[default]
    Both,
    Temp,
    Cpu,
    None,
}

/// Icon nào hiện trên thanh trên, chữ hiện gì, cảnh báo nhiệt. File `~/.config/qkit/tray.json`
/// (chỉnh trong trang Cài đặt, hoặc sửa tay).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Icons {
    pub thermal: bool,
    pub power: bool,
    pub fan: bool,
    pub hotspot: bool,
    pub music: bool,
    pub launcher: bool,
    pub thermal_label: ThermalLabel,
    pub alert: bool,
    pub alert_temp: u32,
    pub alert_boost: bool,
}
impl Default for Icons {
    fn default() -> Self {
        Self {
            thermal: true,
            power: true,
            fan: true,
            hotspot: true,
            music: true,
            launcher: true,
            thermal_label: ThermalLabel::Both,
            alert: true,
            alert_temp: 90,
            alert_boost: false,
        }
    }
}
impl Icons {
    fn path() -> Option<std::path::PathBuf> {
        dirs::config_dir().map(|d| d.join("qkit/tray.json"))
    }
    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => {
                let d = Self::default();
                d.save();
                d
            }
        }
    }
    pub fn save(&self) {
        if let (Some(path), Ok(json)) = (Self::path(), serde_json::to_vec_pretty(self)) {
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_default_to_visible() {
        let i: Icons = serde_json::from_str(r#"{"power":false}"#).unwrap();
        assert!(i.thermal && i.launcher && !i.power && i.alert_temp == 90);
    }
}
