//! Profile hotspot của người dùng (`~/.config/qkit/hotspot.json`, quyền 0600 vì có mật khẩu)
//! + nhập từ `wifi-hotspot/profiles.json`.
use crate::tr;
use crate::{helper_proto::HotspotProfile, hw::hotspot::validate};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

pub const WIFI_HOTSPOT_PROFILES: &str = "projects/tools/linux/wifi-hotspot/profiles.json";

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Store {
    pub profiles: BTreeMap<String, HotspotProfile>,
    pub last: Option<String>,
}

pub fn default_profile(ssid: &str) -> HotspotProfile {
    serde_json::from_value(serde_json::json!({ "ssid": ssid })).expect("default is valid")
}

/// Chuỗi QR chuẩn để điện thoại tự nối Wi-Fi.
pub fn wifi_qr_text(p: &HotspotProfile) -> String {
    let esc = |s: &str| {
        s.chars()
            .flat_map(|c| {
                if r#"\;,:""#.contains(c) {
                    vec!['\\', c]
                } else {
                    vec![c]
                }
            })
            .collect::<String>()
    };
    if p.password.is_empty() {
        format!("WIFI:T:nopass;S:{};;", esc(&p.ssid))
    } else {
        format!("WIFI:T:WPA;S:{};P:{};;", esc(&p.ssid), esc(&p.password))
    }
}

impl Store {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("qkit/hotspot.json"))
    }
    /// Chưa có file thì nhập profile `wifi-hotspot` cũ (nếu còn).
    pub fn load() -> Self {
        if let Some(p) = Self::path()
            && let Ok(b) = fs::read(&p)
            && let Ok(s) = serde_json::from_slice::<Store>(&b)
        {
            return s;
        }
        let mut s = Store::default();
        if let Some(home) = dirs::home_dir() {
            let _ = s.import(&home.join(WIFI_HOTSPOT_PROFILES));
        }
        s.save();
        s
    }
    pub fn save(&self) {
        let (Some(path), Ok(json)) = (Self::path(), serde_json::to_string_pretty(self)) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(mut f) = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
        {
            let _ = f.write_all(json.as_bytes());
        }
    }
    pub fn names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }
    pub fn put(&mut self, name: &str, p: HotspotProfile) -> Result<(), String> {
        let ok = validate(name, &p)?;
        self.profiles.insert(name.to_string(), ok);
        Ok(())
    }
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        self.profiles
            .remove(name)
            .map(|_| ())
            .ok_or_else(|| tr!("no such profile").into())
    }
    /// Nhập file `profiles.json` của `wifi-hotspot`: trả về (số đã nhập, lý do các profile bị bỏ).
    pub fn import(&mut self, path: &Path) -> (usize, Vec<String>) {
        let Ok(text) = fs::read_to_string(path) else {
            return (0, vec![]);
        };
        let Ok(map) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&text) else {
            return (0, vec![tr!("file is not a JSON object").into()]);
        };
        let (mut n, mut skipped) = (0, vec![]);
        for (name, v) in map {
            match serde_json::from_value::<HotspotProfile>(v)
                .map_err(|e| e.to_string())
                .and_then(|p| self.put(&name, p))
            {
                Ok(()) => n += 1,
                Err(e) => skipped.push(format!("{name}: {e}")),
            }
        }
        (n, skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_text_escapes_and_open_network() {
        let mut p = default_profile("My;Net");
        p.password = "pa:ss,word".into();
        assert_eq!(wifi_qr_text(&p), r"WIFI:T:WPA;S:My\;Net;P:pa\:ss\,word;;");
        p.password.clear();
        assert_eq!(wifi_qr_text(&p), r"WIFI:T:nopass;S:My\;Net;;");
    }
    #[test]
    fn imports_original_format_and_reports_bad_ones() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("p.json");
        fs::write(
            &f,
            r#"{"home":{"allow_sunshine":true,"allow_tailscale":true,"ap_interface":"ap0","band":"2.4","channel":6,
                "password":"12345678","ssid":"Dat-Local","static_leases":{"ac:c1:ee:2f:4c:96":"10.42.0.200"},
                "subnet":"10.42.0.0/24","upstream_interface":"wlo1"},
               "bad":{"ssid":"","password":"x"}}"#,
        )
        .unwrap();
        let mut s = Store::default();
        let (n, skipped) = s.import(&f);
        assert_eq!(n, 1);
        assert_eq!(skipped.len(), 1);
        assert_eq!(s.profiles["home"].channel, 6);
        assert_eq!(s.profiles["home"].idle_minutes, 10);
    }
    #[test]
    fn put_validates_and_remove_works() {
        let mut s = Store::default();
        let mut p = default_profile("Net");
        p.password = "short".into();
        assert!(s.put("a", p).is_err());
        assert!(s.put("a", default_profile("Net")).is_ok());
        assert!(s.remove("a").is_ok() && s.remove("a").is_err());
    }
}
