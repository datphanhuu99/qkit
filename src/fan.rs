//! Profile quạt của người dùng (`~/.config/qkit/fan_profiles.json`) + nhập từ Dragon Center.
use crate::tr;
use crate::hw::ec::{self, ADVANCED, AUTO_CURVE, BASIC_CURVE, COOLER};
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Profile {
    pub name: String,
    /// [mode, 7 điểm CPU, 7 điểm GPU]; mode 12 Auto, 76 Basic, 128 Cooler Boost, 140 Advanced.
    pub ec_values: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Store {
    pub profiles: Vec<Profile>,
    pub active: Option<String>,
}

pub const DRAGON_PROFILES: &str = "projects/tools/linux/MSI-Dragon-Center-for-Linux/profiles.json";

pub fn mode_name(mode: u8) -> &'static str {
    match mode {
        ec::AUTO => tr!("Auto"),
        ec::BASIC => tr!("Basic"),
        COOLER => "Cooler Boost",
        _ => tr!("Custom"),
    }
}

fn builtin() -> Vec<Profile> {
    let p = |n: &str, v: &[u8]| Profile {
        name: n.into(),
        ec_values: v.to_vec(),
    };
    vec![
        p("Auto", &AUTO_CURVE),
        p("Basic", &BASIC_CURVE),
        p("Silent", &[ADVANCED, 0, 15, 25, 35, 45, 60, 75, 0, 15, 25, 35, 45, 60, 75]),
        p("Balanced", &[ADVANCED, 10, 25, 40, 50, 65, 80, 95, 10, 25, 40, 50, 65, 80, 95]),
        p("Performance", &[ADVANCED, 30, 45, 60, 75, 85, 95, 100, 30, 45, 60, 75, 85, 95, 100]),
        p("Quick Boost", &[ADVANCED, 60, 70, 80, 90, 95, 100, 100, 60, 70, 80, 90, 95, 100, 100]),
        p("Cooler Booster", &[COOLER, 50, 60, 70, 80, 90, 95, 100, 50, 60, 70, 80, 90, 95, 100]),
    ]
}

/// Giá trị gốc của profile dựng sẵn cùng tên (cho "khôi phục mặc định"), nếu có.
pub fn factory(name: &str) -> Option<Vec<u8>> {
    builtin()
        .into_iter()
        .find(|p| p.name == name)
        .map(|p| p.ec_values)
}

impl Store {
    pub fn path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("qkit/fan_profiles.json"))
    }
    /// Đọc file; chưa có thì tạo từ profile dựng sẵn + nhập profile Dragon Center cũ (nếu còn).
    pub fn load() -> Self {
        if let Some(path) = Self::path()
            && let Ok(bytes) = fs::read(&path)
            && let Ok(s) = serde_json::from_slice::<Store>(&bytes)
            && !s.profiles.is_empty()
        {
            return s;
        }
        let mut s = Store {
            profiles: builtin(),
            active: None,
        };
        if let Some(home) = dirs::home_dir() {
            let _ = s.import_dragon(&home.join(DRAGON_PROFILES));
        }
        s.save();
        s
    }
    pub fn save(&self) {
        if let (Some(path), Ok(json)) = (Self::path(), serde_json::to_vec_pretty(self)) {
            if let Some(dir) = path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(path, json);
        }
    }
    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }
    pub fn names(&self) -> Vec<&str> {
        self.profiles.iter().map(|p| p.name.as_str()).collect()
    }
    fn check_name(&self, name: &str, except: Option<&str>) -> Result<String, String> {
        let n = name.trim();
        if n.is_empty() || n.chars().count() > 24 {
            return Err(tr!("profile name must be 1..24 characters").into());
        }
        if self.profiles.iter().any(|p| p.name == n && Some(n) != except) {
            return Err(tr!("a profile named \"{}\" already exists", n));
        }
        Ok(n.to_string())
    }
    pub fn unique_name(&self, base: &str) -> String {
        if self.check_name(base, None).is_ok() {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| self.check_name(n, None).is_ok())
            .unwrap_or_else(|| base.to_string())
    }
    pub fn add(&mut self, name: &str, values: Vec<u8>) -> Result<String, String> {
        ec::validate(&values)?;
        let name = self.check_name(name, None)?;
        self.profiles.push(Profile {
            name: name.clone(),
            ec_values: values,
        });
        Ok(name)
    }
    pub fn duplicate(&mut self, name: &str) -> Result<String, String> {
        let values = self.get(name).ok_or(tr!("no such profile"))?.ec_values.clone();
        let copy = self.unique_name(&tr!("{} (copy)", name));
        self.add(&copy, values)
    }
    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = self.check_name(new, Some(old))?;
        let p = self
            .profiles
            .iter_mut()
            .find(|p| p.name == old)
            .ok_or(tr!("no such profile"))?;
        p.name = new.clone();
        if self.active.as_deref() == Some(old) {
            self.active = Some(new);
        }
        Ok(())
    }
    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        if self.profiles.len() <= 1 {
            return Err(tr!("at least one profile must remain").into());
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p.name != name);
        if self.profiles.len() == before {
            return Err(tr!("no such profile").into());
        }
        if self.active.as_deref() == Some(name) {
            self.active = None;
        }
        Ok(())
    }
    pub fn update(&mut self, name: &str, values: Vec<u8>) -> Result<(), String> {
        ec::validate(&values)?;
        self.profiles
            .iter_mut()
            .find(|p| p.name == name)
            .ok_or(tr!("no such profile"))?
            .ec_values = values;
        Ok(())
    }
    /// Nhập `profiles.json` của Dragon Center: ghi đè profile cùng tên; profile không an toàn bị bỏ qua.
    /// Trả về (số đã nhập, danh sách bị bỏ qua kèm lý do).
    pub fn import_dragon(&mut self, path: &Path) -> (usize, Vec<String>) {
        let Ok(text) = fs::read_to_string(path) else {
            return (0, vec![]);
        };
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
        else {
            return (0, vec![tr!("file is not a JSON object").into()]);
        };
        let (mut n, mut skipped) = (0, vec![]);
        for (name, v) in map {
            let values = v
                .get("ec_values")
                .or(Some(&v))
                .and_then(|a| a.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_u64()).map(|x| x.min(255) as u8).collect::<Vec<_>>());
            let Some(values) = values else {
                skipped.push(tr!("{}: invalid format", name));
                continue;
            };
            match ec::validate(&values) {
                Ok(()) => {
                    match self.profiles.iter_mut().find(|p| p.name == name) {
                        Some(p) => p.ec_values = values,
                        None => self.profiles.push(Profile {
                            name,
                            ec_values: values,
                        }),
                    }
                    n += 1;
                }
                Err(e) => skipped.push(format!("{name}: {e}")),
            }
        }
        (n, skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store {
            profiles: builtin(),
            active: Some("Silent".into()),
        }
    }

    #[test]
    fn builtin_profiles_are_all_valid() {
        for p in builtin() {
            ec::validate(&p.ec_values).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        }
    }
    #[test]
    fn create_duplicate_rename_delete() {
        let mut s = store();
        assert!(s.add("Silent", vec![0; 15]).is_err(), "trùng tên");
        let copy = s.duplicate("Silent").unwrap();
        assert_eq!(copy, "Silent (copy)");
        assert_eq!(s.duplicate("Silent").unwrap(), "Silent (copy) 2");
        s.rename("Silent", "Êm").unwrap();
        assert_eq!(s.active.as_deref(), Some("Êm"));
        assert!(s.rename("Êm", "Balanced").is_err());
        s.delete("Êm").unwrap();
        assert_eq!(s.active, None);
        assert!(s.delete("không có").is_err());
        let mut one = Store {
            profiles: builtin()[..1].to_vec(),
            active: None,
        };
        assert!(one.delete("Auto").is_err(), "giữ ít nhất một");
    }
    #[test]
    fn rejects_unsafe_curve_on_add_and_update() {
        let mut s = store();
        let mut bad = vec![ADVANCED];
        bad.extend([0; 14]);
        assert!(s.add("Nguy hiểm", bad.clone()).is_err());
        assert!(s.update("Silent", bad).is_err());
    }
    #[test]
    fn imports_dragon_profiles_and_skips_unsafe() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("profiles.json");
        fs::write(
            &f,
            r#"{"Balanced":{"ec_values":[140,25,40,60,70,80,90,95,10,25,40,50,65,80,95],"mode":"Advanced"},
                "Mới":{"ec_values":[140,30,30,40,45,50,60,75,0,15,25,35,45,60,75]},
                "Xấu":{"ec_values":[140,0,0,0,0,0,0,0,0,0,0,0,0,0,0]},
                "Hỏng":{"ec_values":[1,2]}}"#,
        )
        .unwrap();
        let mut s = store();
        let (n, skipped) = s.import_dragon(&f);
        assert_eq!(n, 2);
        assert_eq!(skipped.len(), 2);
        assert_eq!(s.get("Balanced").unwrap().ec_values[1], 25, "ghi đè cùng tên");
        assert!(s.get("Mới").is_some() && s.get("Xấu").is_none());
    }
    #[test]
    fn imports_real_dragon_file_when_present() {
        let Some(home) = dirs::home_dir() else { return };
        let f = home.join(DRAGON_PROFILES);
        if !f.exists() {
            return;
        }
        let mut s = store();
        let (n, skipped) = s.import_dragon(&f);
        assert!(n >= 4 && skipped.is_empty(), "{skipped:?}");
    }
    #[test]
    fn factory_returns_builtin_values() {
        assert_eq!(factory("Auto").unwrap(), AUTO_CURVE.to_vec());
        assert!(factory("không có").is_none());
        assert_eq!(mode_name(COOLER), "Cooler Boost");
    }
}
