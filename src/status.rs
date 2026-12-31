//! Xuất trạng thái nhiệt độ/quạt ra `status.json` (user thường đọc được, không cần root).
use crate::helper_proto::{EcStatus, PowerMode};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Status {
    pub v: u32,
    pub ts: u64,
    pub cpu_temp: Option<u32>,
    pub gpu_temp: Option<u32>,
    pub cpu_rpm: Option<u32>,
    pub gpu_rpm: Option<u32>,
    pub power_mode: Option<PowerMode>,
    pub battery: Option<u32>,
    pub cooler: Option<bool>,
}

impl Status {
    pub fn new(ts: u64, ec: Option<&EcStatus>, power: Option<PowerMode>, battery: Option<u32>) -> Self {
        Self {
            v: 1,
            ts,
            cpu_temp: ec.map(|e| e.cpu_temp.into()),
            gpu_temp: ec.map(|e| e.gpu_temp.into()),
            cpu_rpm: ec.map(|e| e.cpu_rpm),
            gpu_rpm: ec.map(|e| e.gpu_rpm),
            power_mode: power,
            battery: battery.or(ec.map(|e| e.battery.into())),
            cooler: ec.map(|e| e.cooler),
        }
    }
}

/// `$XDG_RUNTIME_DIR/qkit/status.json`, nếu thiếu thì `/run/user/<uid>/qkit/status.json`.
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        // SAFETY: getuid luôn thành công.
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })));
    base.join("qkit").join("status.json")
}

/// Ghi tạm rồi rename (atomic), quyền 0644.
pub fn write(path: &Path, st: &Status) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(st).map_err(std::io::Error::other)?)?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_missing_is_null() {
        let j = serde_json::to_value(Status::new(5, None, None, None)).unwrap();
        assert_eq!(j["v"], 1);
        assert_eq!(j["ts"], 5);
        for k in ["cpu_temp", "gpu_temp", "cpu_rpm", "gpu_rpm", "power_mode", "battery", "cooler"] {
            assert!(j[k].is_null(), "{k}");
        }
    }

    #[test]
    fn write_atomic_and_readable() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("qkit/status.json");
        let st = Status { v: 1, ts: 9, cpu_temp: Some(55), power_mode: Some(PowerMode::Eco), ..Default::default() };
        write(&p, &st).unwrap();
        write(&p, &st).unwrap();
        let j: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(j["cpu_temp"], 55);
        assert_eq!(j["power_mode"], "eco");
        assert!(j["gpu_rpm"].is_null());
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o644);
        assert!(!p.with_extension("json.tmp").exists());
    }
}
