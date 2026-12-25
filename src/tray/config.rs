use serde::{Deserialize, Serialize};
use std::fs;

/// Icon nào hiện trên thanh trên. Sửa tay `~/.config/qkit/tray.json`, khởi động lại QKit.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Icons {
    pub thermal: bool,
    pub power: bool,
    pub launcher: bool,
}
impl Default for Icons {
    fn default() -> Self {
        Self {
            thermal: true,
            power: true,
            launcher: true,
        }
    }
}
impl Icons {
    pub fn load() -> Self {
        let Some(path) = dirs::config_dir().map(|d| d.join("qkit/tray.json")) else {
            return Self::default();
        };
        match fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_default(),
            Err(_) => {
                // Ghi file mẫu để người dùng biết chỗ sửa.
                if let (Some(dir), Ok(json)) =
                    (path.parent(), serde_json::to_vec_pretty(&Self::default()))
                {
                    let _ = fs::create_dir_all(dir).and_then(|()| fs::write(&path, json));
                }
                Self::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_default_to_visible() {
        let i: Icons = serde_json::from_str(r#"{"power":false}"#).unwrap();
        assert!(i.thermal && i.launcher && !i.power);
    }
}
