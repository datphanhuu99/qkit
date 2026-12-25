//! Trạng thái helper lưu ở /var/lib/qkit/state.json để khôi phục sau khởi động/ngủ dậy.
use crate::helper_proto::{GpuMode, PowerMode};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const LEGACY_POWER: &str = "/var/lib/msi-power-mode/state.json";

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct State {
    pub power_mode: Option<PowerMode>,
    pub gpu: Option<GpuMode>,
    /// Người dùng desktop (cho gsettings khi helper chạy root).
    pub desktop_user: Option<String>,
    pub desktop_uid: Option<u32>,
    /// 15 giá trị EC [mode, 7 CPU, 7 GPU] lần cuối áp dụng.
    pub fan: Option<Vec<u8>>,
    pub battery: Option<u8>,
    /// Cooler Boost đang bật (khôi phục sau boot).
    pub cooler: bool,
}

impl State {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("state.json");
        match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }
    /// Lần đầu (chưa có state): nhập mode/GPU cuối của `msi-power-mode` cũ.
    pub fn import_legacy(&mut self, legacy: &Path) {
        let Ok(text) = fs::read_to_string(legacy) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        if self.power_mode.is_none() {
            self.power_mode = v
                .get("mode")
                .and_then(|m| serde_json::from_value(m.clone()).ok());
        }
        if self.gpu.is_none() {
            self.gpu = match v.get("nvidia_selection").and_then(|s| s.as_str()) {
                Some("intel") => Some(GpuMode::Intel),
                Some("on-demand") => Some(GpuMode::OnDemand),
                Some("nvidia") => Some(GpuMode::Nvidia),
                _ => None,
            };
        }
        if self.desktop_user.is_none() {
            self.desktop_user = v
                .get("desktop_user")
                .and_then(|u| u.as_str())
                .map(String::from);
        }
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("không tạo được {}: {e}", dir.display()))?;
        let tmp = dir.join(".state.json.tmp");
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&tmp, json)
            .and_then(|()| fs::rename(&tmp, dir.join("state.json")))
            .map_err(|e| format!("không lưu được state: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_legacy_import() {
        let d = tempfile::tempdir().unwrap();
        let legacy = d.path().join("old.json");
        fs::write(
            &legacy,
            r#"{"mode":"performance","nvidia_selection":"on-demand","desktop_user":"datphan"}"#,
        )
        .unwrap();
        let mut s = State::load(d.path());
        assert_eq!(s, State::default());
        s.import_legacy(&legacy);
        assert_eq!(s.power_mode, Some(PowerMode::Performance));
        assert_eq!(s.gpu, Some(GpuMode::OnDemand));
        s.battery = Some(80);
        s.save(d.path()).unwrap();
        assert_eq!(State::load(d.path()), s);
    }
}
