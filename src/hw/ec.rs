//! Embedded Controller của MSI GF63 Thin qua `/sys/kernel/debug/ec/ec0/io` (module `ec_sys write_support=1`).
//! Offset theo `MSI-Dragon-Center-for-Linux/PROJECT_NOTES.md`. CHỈ ghi đúng các offset dưới đây:
//! 0x98 (cờ Cooler Boost), 0xf4 (mode), 114..=120 (đường cong CPU), 138..=144 (GPU), 0xef (ngưỡng sạc).
use crate::helper_proto::EcStatus;
use std::{
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

pub const EC_FILE: &str = "/sys/kernel/debug/ec/ec0/io";
pub const COOLER_FLAG: u64 = 0x98;
pub const MODE: u64 = 0xf4;
pub const CPU_CURVE: u64 = 114;
pub const GPU_CURVE: u64 = 138;
pub const CPU_TEMP: u64 = 0x68;
pub const GPU_TEMP: u64 = 0x80;
pub const CPU_RPM: u64 = 0xcc;
pub const GPU_RPM: u64 = 0xca;
pub const BATTERY: u64 = 0xef;

pub const AUTO: u8 = 12;
pub const BASIC: u8 = 76;
pub const COOLER: u8 = 128;
pub const ADVANCED: u8 = 140;
pub const MODES: [u8; 4] = [AUTO, BASIC, COOLER, ADVANCED];
pub const AUTO_CURVE: [u8; 15] = [AUTO, 50, 60, 70, 80, 90, 95, 100, 50, 60, 70, 80, 90, 95, 100];
pub const BASIC_CURVE: [u8; 15] = [BASIC, 0, 20, 40, 45, 50, 60, 70, 0, 20, 40, 45, 50, 60, 70];
pub const BATTERY_MIN: u8 = 50;
pub const BATTERY_MAX: u8 = 100;

/// Nhiệt độ ứng với 7 điểm đường cong (nhãn của Dragon Center: <40, 40, 50, 60, 70, 80, 90 °C).
pub const CURVE_TEMPS: [u8; 7] = [40, 40, 50, 60, 70, 80, 90];

/// Đường cong nguy hiểm: quạt không được thấp khi nóng. 7 điểm tăng dần theo nhiệt độ; điểm
/// cuối (90°C) >= 60%, điểm 6 (80°C) >= 40%, và không giảm dần.
pub const SAFE_LAST: u8 = 60;
pub const SAFE_SIXTH: u8 = 40;

/// Kiểm một đường cong 7 điểm có an toàn không.
pub fn curve_safe(points: &[u8]) -> Result<(), String> {
    if points.len() != 7 {
        return Err("the curve must have 7 points".into());
    }
    if points.windows(2).any(|w| w[1] < w[0]) {
        return Err("the curve must rise with temperature".into());
    }
    if points[6] < SAFE_LAST || points[5] < SAFE_SIXTH {
        return Err(format!(
            "fan too low at high temperature (last point needs >= {SAFE_LAST}%, point 6 >= {SAFE_SIXTH}%)"
        ));
    }
    Ok(())
}

/// Kiểm 15 giá trị [mode, 7 CPU, 7 GPU]: mode hợp lệ, mỗi điểm 0..=100, và an toàn khi Advanced.
pub fn validate(values: &[u8]) -> Result<(), String> {
    if values.len() != 15 {
        return Err("exactly 15 values are required".into());
    }
    if !MODES.contains(&values[0]) {
        return Err(format!("invalid fan mode: {}", values[0]));
    }
    if let Some(v) = values[1..].iter().find(|v| **v > 100) {
        return Err(format!("fan speed must be 0..100%, got {v}"));
    }
    if values[0] == ADVANCED {
        curve_safe(&values[1..8]).map_err(|e| format!("CPU: {e}"))?;
        curve_safe(&values[8..15]).map_err(|e| format!("GPU: {e}"))?;
    }
    Ok(())
}

/// Giá trị điểm `idx` sau khi kéo tới `v`: làm tròn bội 5, trong 0..=100, không vượt hai điểm
/// kề (đường cong luôn tăng dần) và không thấp hơn mức an toàn ở nhiệt cao.
pub fn clamp_point(curve: &[u8; 7], idx: usize, v: i32) -> u8 {
    let mut lo = if idx > 0 { i32::from(curve[idx - 1]) } else { 0 };
    let hi = if idx < 6 { i32::from(curve[idx + 1]) } else { 100 };
    lo = lo.max(match idx {
        6 => i32::from(SAFE_LAST),
        5 => i32::from(SAFE_SIXTH),
        _ => 0,
    });
    let v = ((v + 2).div_euclid(5) * 5).clamp(lo, hi.max(lo));
    v as u8
}

pub fn rpm(raw: u16) -> u32 {
    if raw == 0 { 0 } else { 478_000 / u32::from(raw) }
}

pub struct Ec<'a> {
    path: &'a Path,
}
fn io(e: std::io::Error) -> String {
    format!("EC: {e}")
}
impl<'a> Ec<'a> {
    pub fn new(path: &'a Path) -> Self {
        Self { path }
    }
    pub fn available(&self) -> bool {
        self.path.is_file()
    }
    fn read_at(&self, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        let mut f = OpenOptions::new().read(true).open(self.path).map_err(io)?;
        f.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut buf = vec![0; len];
        f.read_exact(&mut buf).map_err(io)?;
        Ok(buf)
    }
    fn write_at(&self, offset: u64, data: &[u8]) -> Result<(), String> {
        let mut f = OpenOptions::new().write(true).open(self.path).map_err(io)?;
        f.seek(SeekFrom::Start(offset)).map_err(io)?;
        f.write_all(data).map_err(io)
    }
    pub fn read(&self) -> Result<EcStatus, String> {
        let b = |o| self.read_at(o, 1).map(|v| v[0]);
        let w = |o| {
            self.read_at(o, 2)
                .map(|v| u16::from_be_bytes([v[0], v[1]]))
        };
        let cooler = b(COOLER_FLAG)? == COOLER;
        let raw_battery = b(BATTERY)?;
        Ok(EcStatus {
            mode: if cooler { COOLER } else { b(MODE)? },
            cooler,
            cpu_curve: self.read_at(CPU_CURVE, 7)?,
            gpu_curve: self.read_at(GPU_CURVE, 7)?,
            cpu_temp: b(CPU_TEMP)?,
            gpu_temp: b(GPU_TEMP)?,
            cpu_rpm: rpm(w(CPU_RPM)?),
            gpu_rpm: rpm(w(GPU_RPM)?),
            battery: if raw_battery >= 128 {
                raw_battery - 128
            } else {
                raw_battery
            },
        })
    }
    /// Ghi mode + đường cong (đã `validate`). Cooler Boost = cờ 0x98, các đường cong giữ nguyên.
    pub fn write_curve(&self, v: &[u8]) -> Result<(), String> {
        validate(v)?;
        let cooler = v[0] == COOLER;
        self.write_at(COOLER_FLAG, &[if cooler { COOLER } else { 0 }])?;
        self.write_at(MODE, &[if cooler { 0 } else { v[0] }])?;
        self.write_at(CPU_CURVE, &v[1..8])?;
        self.write_at(GPU_CURVE, &v[8..15])
    }
    /// Chỉ đổi cờ Cooler Boost.
    pub fn cooler_boost(&self, on: bool) -> Result<(), String> {
        self.write_at(COOLER_FLAG, &[if on { COOLER } else { 0 }])
    }
    pub fn set_battery(&self, percent: u8) -> Result<(), String> {
        if !(BATTERY_MIN..=BATTERY_MAX).contains(&percent) {
            return Err(format!(
                "charge limit must be {BATTERY_MIN}..{BATTERY_MAX}%, got {percent}"
            ));
        }
        self.write_at(BATTERY, &[percent + 128])?;
        if self.read()?.battery != percent {
            return Err("charge limit written but read-back does not match".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake() -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("io");
        let mut ec = vec![0u8; 256];
        ec[MODE as usize] = ADVANCED;
        ec[CPU_TEMP as usize] = 61;
        ec[GPU_TEMP as usize] = 48;
        ec[CPU_RPM as usize..CPU_RPM as usize + 2].copy_from_slice(&200u16.to_be_bytes());
        ec[GPU_RPM as usize..GPU_RPM as usize + 2].copy_from_slice(&0u16.to_be_bytes());
        ec[BATTERY as usize] = 128 + 90;
        ec[114..121].copy_from_slice(&[45, 60, 70, 80, 90, 95, 100]);
        ec[138..145].copy_from_slice(&[50, 75, 80, 85, 90, 95, 100]);
        std::fs::write(&p, ec).unwrap();
        (d, p)
    }

    #[test]
    fn reads_known_offsets() {
        let (_d, p) = fake();
        let s = Ec::new(&p).read().unwrap();
        assert_eq!((s.mode, s.cpu_temp, s.gpu_temp), (ADVANCED, 61, 48));
        assert_eq!(s.cpu_rpm, 2390);
        assert_eq!(s.gpu_rpm, 0);
        assert_eq!(s.battery, 90);
        assert_eq!(s.cpu_curve, vec![45, 60, 70, 80, 90, 95, 100]);
    }
    #[test]
    fn writes_only_known_offsets() {
        let (_d, p) = fake();
        let before = std::fs::read(&p).unwrap();
        let mut v = vec![ADVANCED];
        v.extend([10, 25, 40, 50, 65, 80, 95]);
        v.extend([10, 25, 40, 50, 65, 80, 95]);
        Ec::new(&p).write_curve(&v).unwrap();
        Ec::new(&p).set_battery(80).unwrap();
        let after = std::fs::read(&p).unwrap();
        let allowed = |i: usize| {
            [COOLER_FLAG as usize, MODE as usize, BATTERY as usize].contains(&i)
                || (114..121).contains(&i)
                || (138..145).contains(&i)
        };
        for (i, (a, b)) in before.iter().zip(&after).enumerate() {
            assert!(a == b || allowed(i), "write outside allowed offsets: {i:#x}");
        }
        assert_eq!(after[BATTERY as usize], 208);
        assert_eq!(&after[114..121], &v[1..8]);
    }
    #[test]
    fn cooler_boost_keeps_curve() {
        let (_d, p) = fake();
        let ec = Ec::new(&p);
        ec.cooler_boost(true).unwrap();
        let s = ec.read().unwrap();
        assert!(s.cooler && s.mode == COOLER);
        assert_eq!(s.cpu_curve, vec![45, 60, 70, 80, 90, 95, 100]);
        ec.cooler_boost(false).unwrap();
        assert_eq!(ec.read().unwrap().mode, ADVANCED);
    }
    #[test]
    fn clamp_point_keeps_curve_safe_and_monotonic() {
        let c = [10, 25, 40, 50, 65, 80, 95];
        assert_eq!(clamp_point(&c, 3, 43), 45);
        assert_eq!(clamp_point(&c, 3, 90), 65, "không vượt điểm kế");
        assert_eq!(clamp_point(&c, 3, 0), 40, "không dưới điểm trước");
        assert_eq!(clamp_point(&c, 6, 0), 80, "điểm cuối >= điểm trước");
        let low = [0, 0, 0, 0, 0, 0, 0];
        assert_eq!(clamp_point(&low, 6, 10), 60);
        assert_eq!(clamp_point(&low, 5, 10), 40, "đường cong gốc không an toàn: nâng lên mức an toàn");
        assert!(curve_safe(&[0, 0, 0, 0, 0, 40, 60]).is_ok());
    }
    #[test]
    fn rejects_unsafe_and_out_of_range() {
        let mut v = vec![ADVANCED];
        v.extend([0, 0, 0, 0, 0, 0, 0]);
        v.extend([10, 25, 40, 50, 65, 80, 95]);
        assert!(validate(&v).unwrap_err().contains("CPU"));
        let mut v = AUTO_CURVE.to_vec();
        v[3] = 101;
        assert!(validate(&v).is_err());
        let mut v = AUTO_CURVE.to_vec();
        v[0] = 99;
        assert!(validate(&v).is_err());
        assert!(validate(&AUTO_CURVE).is_ok() && validate(&BASIC_CURVE).is_ok());
        assert!(validate(&[1, 2, 3]).is_err());
        let (_d, p) = fake();
        assert!(Ec::new(&p).set_battery(49).is_err());
        assert!(Ec::new(&p).set_battery(101).is_err());
        // đường cong giảm dần bị chặn
        assert!(curve_safe(&[10, 30, 20, 40, 50, 60, 70]).is_err());
    }
}
