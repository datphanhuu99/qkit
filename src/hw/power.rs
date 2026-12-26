//! Chế độ hiệu năng + GPU, port từ `msi-power-mode` (giữ nguyên từng bước).
//! Thứ tự áp một mode: power-profiles-daemon -> Turbo -> trần CPU -> governor -> (gsettings ngủ, Bluetooth).
use super::{runner::Runner, state::State};
use crate::helper_proto::{GpuMode, PowerMode, PowerStatus};

pub struct Profile {
    pub power_profile: &'static str,
    pub turbo: bool,
    pub max_perf_pct: u32,
    pub governor: &'static str,
    /// (kiểu khi cắm điện, giây, kiểu khi dùng pin, giây)
    pub sleep: (&'static str, u32, &'static str, u32),
    /// "off" = tắt Bluetooth, "unchanged" = để nguyên.
    pub bluetooth: &'static str,
}

pub fn profile(mode: PowerMode) -> Profile {
    match mode {
        PowerMode::Eco => Profile {
            power_profile: "power-saver",
            turbo: false,
            max_perf_pct: 60,
            governor: "powersave",
            sleep: ("nothing", 0, "suspend", 600),
            bluetooth: "off",
        },
        PowerMode::Balanced => Profile {
            power_profile: "balanced",
            turbo: true,
            max_perf_pct: 85,
            governor: "powersave",
            sleep: ("nothing", 0, "suspend", 1200),
            bluetooth: "unchanged",
        },
        PowerMode::Performance => Profile {
            power_profile: "performance",
            turbo: true,
            max_perf_pct: 100,
            governor: "performance",
            sleep: ("nothing", 0, "suspend", 1200),
            bluetooth: "unchanged",
        },
    }
}

/// Mô tả ngắn cho giao diện, lấy thẳng từ bảng profile để không lệch.
pub fn describe(mode: PowerMode) -> String {
    let p = profile(mode);
    format!(
        "Turbo {} · CPU tối đa {}% · {}{} · ngủ sau {} phút khi dùng pin",
        if p.turbo { "bật" } else { "tắt" },
        p.max_perf_pct,
        p.governor,
        if p.bluetooth == "off" {
            " · tắt Bluetooth"
        } else {
            ""
        },
        p.sleep.3 / 60,
    )
}

pub fn gpu_arg(mode: GpuMode) -> &'static str {
    match mode {
        GpuMode::Intel => "intel",
        GpuMode::OnDemand => "on-demand",
        GpuMode::Nvidia => "nvidia",
    }
}
pub fn parse_gpu(text: &str) -> Option<GpuMode> {
    match text.trim() {
        "intel" => Some(GpuMode::Intel),
        "on-demand" => Some(GpuMode::OnDemand),
        "nvidia" => Some(GpuMode::Nvidia),
        _ => None,
    }
}

const INTEL: &str = "/sys/devices/system/cpu/intel_pstate";
const CPUFREQ: &str = "/sys/devices/system/cpu/cpufreq";
const SCHEMA: &str = "org.gnome.settings-daemon.plugins.power";
const SLEEP_KEYS: [&str; 4] = [
    "sleep-inactive-ac-type",
    "sleep-inactive-ac-timeout",
    "sleep-inactive-battery-type",
    "sleep-inactive-battery-timeout",
];

/// Thư mục con `policy*` của cpufreq (đã sắp xếp).
fn policies(r: &Runner) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(r.path(CPUFREQ))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| n.starts_with("policy"))
        .collect();
    v.sort();
    v
}

fn set_cpu(p: &Profile, r: &mut Runner) -> Result<(), String> {
    let no_turbo = format!("{INTEL}/no_turbo");
    let boost = format!("{CPUFREQ}/boost");
    if r.exists(&no_turbo) {
        r.write(&no_turbo, if p.turbo { "0" } else { "1" })?;
    } else if r.exists(&boost) {
        r.write(&boost, if p.turbo { "1" } else { "0" })?;
    } else {
        r.warn("kernel không có điều khiển Turbo/boost");
    }
    let max = format!("{INTEL}/max_perf_pct");
    if r.exists(&max) {
        r.write(&max, &p.max_perf_pct.to_string())?;
    } else {
        let mut changed = false;
        for pol in policies(r) {
            let hw = r.read(&format!("{CPUFREQ}/{pol}/cpuinfo_max_freq"));
            let target = format!("{CPUFREQ}/{pol}/scaling_max_freq");
            if let Some(Ok(hw)) = hw.map(|h| h.parse::<u64>())
                && r.exists(&target)
            {
                r.write(&target, &(hw * u64::from(p.max_perf_pct) / 100).to_string())?;
                changed = true;
            }
        }
        if !changed {
            r.warn("kernel không có trần hiệu năng CPU");
        }
    }
    let mut governed = false;
    for pol in policies(r) {
        let avail = r
            .read(&format!("{CPUFREQ}/{pol}/scaling_available_governors"))
            .unwrap_or_default();
        if avail.split_whitespace().any(|g| g == p.governor) {
            r.write(&format!("{CPUFREQ}/{pol}/scaling_governor"), p.governor)?;
            governed = true;
        }
    }
    if !governed {
        r.warn(format!("governor {} không có", p.governor));
    }
    Ok(())
}

/// gsettings của người dùng desktop (helper chạy root nên dùng runuser + bus của họ).
fn set_sleep(p: &Profile, user: Option<(&str, u32)>, r: &mut Runner) {
    let Some((name, uid)) = user else {
        r.warn("không biết người dùng desktop; bỏ qua chính sách ngủ");
        return;
    };
    if !r.which("gsettings") || !r.which("runuser") {
        r.warn("thiếu gsettings/runuser; bỏ qua chính sách ngủ");
        return;
    }
    let bus = format!("DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{uid}/bus");
    let (a, b, c, d) = p.sleep;
    let values = [format!("'{a}'"), b.to_string(), format!("'{c}'"), d.to_string()];
    for (key, value) in SLEEP_KEYS.iter().zip(values) {
        let args = [
            "runuser", "-u", name, "--", "env", &bus, "gsettings", "set", SCHEMA, key, &value,
        ];
        if let Err(e) = r.run(&args, true) {
            r.warn(format!("không đặt được {key}: {e}"));
        }
    }
}

/// Áp một mode. `system_only` (khôi phục sau boot/ngủ dậy): bỏ phần cần phiên desktop.
pub fn apply_mode(
    r: &mut Runner,
    state: &mut State,
    mode: PowerMode,
    user: Option<(&str, u32)>,
    system_only: bool,
) -> Result<(), String> {
    let p = profile(mode);
    if r.which("powerprofilesctl") {
        if let Err(e) = r.run(&["powerprofilesctl", "set", p.power_profile], false) {
            r.warn(e);
        }
    } else {
        r.warn("không có powerprofilesctl; chỉ dùng điều khiển CPU trực tiếp");
    }
    set_cpu(&p, r)?;
    if !system_only {
        set_sleep(&p, user, r);
        if p.bluetooth == "off" {
            if r.which("rfkill") {
                r.run(&["rfkill", "block", "bluetooth"], false)?;
            } else {
                r.warn("không có rfkill; không đổi Bluetooth");
            }
        }
        state.power_mode = Some(mode);
        if let Some((n, u)) = user {
            state.desktop_user = Some(n.into());
            state.desktop_uid = Some(u);
        }
    }
    Ok(())
}

/// Driver NVIDIA đã nạp (module `nvidia` trong /proc/modules).
pub fn nvidia_loaded(r: &Runner) -> bool {
    r.read("/proc/modules")
        .is_some_and(|m| m.lines().any(|l| l.starts_with("nvidia ")))
}

/// `nvidia-smi` trả lời được (driver chạy thật).
pub fn nvidia_smi_ok(r: &Runner) -> bool {
    r.which("nvidia-smi") && r.query(&["nvidia-smi", "-L"], "GPU 0").is_ok_and(|o| o.contains("GPU"))
}

/// Nạp driver NVIDIA không cần reboot, chờ /dev/nvidia0 + nvidia-smi (tối đa ~10s).
pub fn load_nvidia(r: &mut Runner) -> Result<(), String> {
    r.run(&["modprobe", "nvidia_drm"], true)?;
    // nvidia_uvm chỉ cần cho CUDA: lỗi thì chỉ cảnh báo.
    if let Err(e) = r.run(&["modprobe", "nvidia_uvm"], true) {
        r.warn(format!("nvidia_uvm: {e}"));
    }
    if r.dry_run {
        return Ok(());
    }
    for _ in 0..20 {
        if r.exists("/dev/nvidia0") && nvidia_smi_ok(r) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Err("đã nạp module nhưng NVIDIA chưa sẵn sàng sau 10 giây (xem dmesg)".into())
}

/// Chọn GPU qua `prime-select`; chọn NVIDIA/On-demand thì nạp driver ngay. Trả thông báo cho người dùng.
pub fn select_gpu(r: &mut Runner, state: &mut State, mode: GpuMode) -> Result<String, String> {
    if !r.which("prime-select") {
        return Err("thiếu prime-select (cài nvidia-prime)".into());
    }
    r.run_slow(
        &["prime-select", gpu_arg(mode)],
        true,
        std::time::Duration::from_secs(600),
    )?;
    state.gpu = Some(mode);
    if mode == GpuMode::Intel {
        return Ok("Đã chọn Intel. Khởi động lại để tắt hẳn NVIDIA.".into());
    }
    load_nvidia(r)?;
    if mode == GpuMode::Nvidia {
        if r.which("gpu-manager")
            && let Err(e) = r.run(&["gpu-manager"], false)
        {
            r.warn(format!("gpu-manager: {e}"));
        }
        Ok("Đã bật driver NVIDIA. Đăng xuất rồi đăng nhập lại để màn hình chạy NVIDIA.".into())
    } else {
        Ok("Đã bật driver NVIDIA, dùng ngay với prime-run (không cần khởi động lại).".into())
    }
}

pub fn status(r: &Runner, state: &State) -> PowerStatus {
    let active = if r.which("prime-select") {
        r.query(&["prime-select", "query"], "intel")
            .ok()
            .and_then(|o| parse_gpu(&o))
    } else {
        None
    };
    PowerStatus {
        mode: state.power_mode,
        gpu: state.gpu,
        gpu_active: active,
        nvidia_driver: Some(nvidia_loaded(r)),
        nvidia_smi: Some(nvidia_smi_ok(r)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fake_tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let mk = |p: &str, v: &str| {
            let f = d.path().join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, v).unwrap();
        };
        mk("sys/devices/system/cpu/intel_pstate/no_turbo", "0\n");
        mk("sys/devices/system/cpu/intel_pstate/max_perf_pct", "100\n");
        for n in 0..2 {
            let base = format!("sys/devices/system/cpu/cpufreq/policy{n}");
            mk(&format!("{base}/scaling_governor"), "powersave\n");
            mk(
                &format!("{base}/scaling_available_governors"),
                "performance powersave\n",
            );
        }
        d
    }

    #[test]
    fn eco_dry_run_lists_exact_steps() {
        let d = fake_tree();
        let mut r = Runner::with_root(true, d.path());
        let mut st = State::default();
        apply_mode(&mut r, &mut st, PowerMode::Eco, Some(("u", 1000)), false).unwrap();
        let log = r.log.join("\n");
        assert!(log.contains("write 1 /sys/devices/system/cpu/intel_pstate/no_turbo"), "{log}");
        assert!(log.contains("write 60 /sys/devices/system/cpu/intel_pstate/max_perf_pct"));
        assert!(log.contains("write powersave /sys/devices/system/cpu/cpufreq/policy1/scaling_governor"));
        assert_eq!(st.power_mode, Some(PowerMode::Eco));
        assert_eq!(st.desktop_user.as_deref(), Some("u"));
        if r.which("gsettings") && r.which("runuser") {
            assert!(log.contains("sleep-inactive-battery-timeout 600"), "{log}");
        }
    }
    #[test]
    fn performance_turns_turbo_on_and_system_only_skips_desktop() {
        let d = fake_tree();
        let mut r = Runner::with_root(true, d.path());
        let mut st = State::default();
        apply_mode(&mut r, &mut st, PowerMode::Performance, None, true).unwrap();
        let log = r.log.join("\n");
        assert!(log.contains("write 0 /sys/devices/system/cpu/intel_pstate/no_turbo"));
        assert!(log.contains("write performance"));
        assert!(!log.contains("gsettings") && !log.contains("rfkill"));
        assert_eq!(st.power_mode, None, "system_only không đổi mode đã lưu");
    }
    #[test]
    fn falls_back_to_scaling_max_freq_without_intel_pstate() {
        let d = tempfile::tempdir().unwrap();
        let pol = d.path().join("sys/devices/system/cpu/cpufreq/policy0");
        fs::create_dir_all(&pol).unwrap();
        fs::write(pol.join("cpuinfo_max_freq"), "4000000\n").unwrap();
        fs::write(pol.join("scaling_max_freq"), "1\n").unwrap();
        let mut r = Runner::with_root(true, d.path());
        let mut st = State::default();
        apply_mode(&mut r, &mut st, PowerMode::Balanced, None, true).unwrap();
        assert!(r.log.join("\n").contains("write 3400000 "));
        assert!(r.warnings.iter().any(|w| w.contains("Turbo")));
    }
    #[test]
    fn describe_comes_from_table() {
        assert!(describe(PowerMode::Eco).contains("tắt Bluetooth"));
        assert!(describe(PowerMode::Performance).contains("Turbo bật"));
        assert_eq!(parse_gpu("on-demand\n"), Some(GpuMode::OnDemand));
    }
    #[test]
    fn gpu_select_records_state() {
        let mut r = Runner::new(true);
        let mut st = State::default();
        if r.which("prime-select") {
            select_gpu(&mut r, &mut st, GpuMode::Nvidia).unwrap();
            assert!(r.log[0].contains("prime-select nvidia"));
            assert!(r.log.iter().any(|l| l == "modprobe nvidia_drm"));
            assert_eq!(st.gpu, Some(GpuMode::Nvidia));
        } else {
            assert!(select_gpu(&mut r, &mut st, GpuMode::Nvidia).is_err());
        }
    }
}
