//! Logic phần cứng chạy trong helper (root). Mọi thứ đi qua `Runner` để dry-run/test được.
pub mod ec;
pub mod hotspot;
pub mod power;
pub mod runner;
pub mod state;

use crate::helper_proto::{EcCommand, HotspotCmd, Request, Response, VERSION};
use runner::Runner;
use state::State;
use std::{path::PathBuf, sync::Mutex};

/// Cấu hình chạy của helper (đường dẫn đổi được để test không cần root).
#[derive(Clone)]
pub struct Ctx {
    pub dry_run: bool,
    pub ec_file: PathBuf,
    pub state_dir: PathBuf,
    /// Gốc của /sys (cây giả khi thử).
    pub root: PathBuf,
    /// Thư mục chạy tạm (state hotspot, cấu hình hostapd có mật khẩu).
    pub run_dir: PathBuf,
}
impl Default for Ctx {
    fn default() -> Self {
        Self {
            dry_run: false,
            ec_file: ec::EC_FILE.into(),
            state_dir: "/var/lib/qkit".into(),
            root: "/".into(),
            run_dir: "/run/qkit".into(),
        }
    }
}
impl Ctx {
    fn runner(&self) -> Runner {
        Runner::with_root(self.dry_run, &self.root)
    }
    fn state(&self) -> State {
        let mut s = State::load(&self.state_dir);
        if s == State::default() {
            s.import_legacy(std::path::Path::new(state::LEGACY_POWER));
        }
        s
    }
    /// EC ghi thật khi không dry-run, hoặc khi dry-run nhưng trỏ vào file EC giả (thử giao diện).
    /// Chỉ ghi EC thật trên laptop MSI (offset của MSI; máy khác ghi sai có thể hỏng EC).
    fn ec_allowed(&self) -> bool {
        self.ec_file != std::path::Path::new(ec::EC_FILE)
            || crate::sys::Hardware::detect_in(&self.root).msi
    }
    fn ec_live(&self) -> bool {
        !self.dry_run || self.ec_file != std::path::Path::new(ec::EC_FILE)
    }
    /// Dry-run không ghi state thật.
    fn save(&self, s: &State) -> Result<(), String> {
        if self.dry_run {
            Ok(())
        } else {
            s.save(&self.state_dir)
        }
    }
}

/// Một lệnh phần cứng tại một thời điểm (các luồng kết nối không giẫm lên nhau).
static HARDWARE: Mutex<()> = Mutex::new(());

fn json<T: serde::Serialize>(v: &T) -> Response {
    serde_json::to_string(v).map_or_else(|e| Response::Error(e.to_string()), Response::Ok)
}
fn done(r: &Runner, what: &str) -> Response {
    let mut msg = what.to_string();
    if r.dry_run {
        msg.push_str("\n(dry-run)\n");
        msg.push_str(&r.log.join("\n"));
    }
    if !r.warnings.is_empty() {
        msg.push_str("\nNote: ");
        msg.push_str(&r.warnings.join("; "));
    }
    Response::Ok(msg)
}
fn fail(e: String) -> Response {
    Response::Error(e)
}

/// Thực thi một lệnh whitelist. `user`: (tên, uid) người gọi, cho gsettings của desktop.
pub fn execute(ctx: &Ctx, request: Request, user: Option<(&str, u32)>) -> Response {
    let _guard = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    match request {
        Request::Ping => Response::Ok("pong".into()),
        Request::Version => Response::Ok(VERSION.into()),
        Request::Sensors | Request::Ec(_) if !ctx.ec_allowed() => {
            fail("Not supported on this device (MSI laptop EC required)".into())
        }
        Request::Sensors => {
            let ec = ec::Ec::new(&ctx.ec_file);
            match ec.read() {
                Ok(s) => json(&s),
                Err(e) if !ec.available() => fail(format!(
                    "EC unavailable ({e}); the ec_sys module with write_support=1 is required"
                )),
                Err(e) => fail(e),
            }
        }
        Request::PowerStatus => json(&power::status(&ctx.runner(), &ctx.state())),
        Request::PowerMode(mode) => {
            let (mut r, mut st) = (ctx.runner(), ctx.state());
            match power::apply_mode(&mut r, &mut st, mode, user, false).and_then(|()| ctx.save(&st))
            {
                Ok(()) => done(&r, &format!("Switched to mode {mode:?}")),
                Err(e) => fail(e),
            }
        }
        Request::Gpu(mode) => {
            let (mut r, mut st) = (ctx.runner(), ctx.state());
            match power::select_gpu(&mut r, &mut st, mode).and_then(|m| ctx.save(&st).map(|()| m)) {
                Ok(msg) => done(&r, &msg),
                Err(e) => fail(e),
            }
        }
        Request::GpuLoad => {
            let mut r = ctx.runner();
            match power::load_nvidia(&mut r) {
                Ok(()) => done(&r, "NVIDIA driver loaded."),
                Err(e) => fail(e),
            }
        }
        Request::Ec(cmd) => {
            let mut st = ctx.state();
            match ec_command(ctx, &mut st, &cmd).and_then(|m| ctx.save(&st).map(|()| m)) {
                Ok(m) => Response::Ok(m),
                Err(e) => fail(e),
            }
        }
        Request::Hotspot(cmd) => {
            let mut r = ctx.runner();
            let dirs = hotspot::Dirs::new(&ctx.run_dir);
            match cmd {
                HotspotCmd::On { name, profile } => {
                    match hotspot::activate(&mut r, &dirs, &name, &profile) {
                        Ok(m) => done(&r, &m),
                        Err(e) => fail(e),
                    }
                }
                HotspotCmd::Off => {
                    let m = hotspot::deactivate(&mut r, &dirs);
                    done(&r, &m)
                }
                HotspotCmd::Status => json(&hotspot::status(&r, &dirs)),
            }
        }
    }
}

fn ec_command(ctx: &Ctx, st: &mut State, cmd: &EcCommand) -> Result<String, String> {
    let ec = ec::Ec::new(&ctx.ec_file);
    // Kiểm hợp lệ luôn chạy, kể cả khi chỉ dry-run.
    match cmd {
        EcCommand::Curve(v) => ec::validate(v)?,
        EcCommand::Battery(p) if !(ec::BATTERY_MIN..=ec::BATTERY_MAX).contains(p) => {
            return Err(format!(
                "charge limit must be {}..{}%",
                ec::BATTERY_MIN,
                ec::BATTERY_MAX
            ));
        }
        _ => {}
    }
    if !ctx.ec_live() {
        return Ok(format!("(dry-run) ec {cmd:?}"));
    }
    match cmd {
        EcCommand::Curve(v) => {
            ec.write_curve(v)?;
            st.fan = Some(v.clone());
            st.cooler = v[0] == ec::COOLER;
            Ok("Fan curve applied".into())
        }
        EcCommand::CoolerBoost(on) => {
            ec.cooler_boost(*on)?;
            st.cooler = *on;
            Ok(format!("Cooler Boost {}", if *on { "on" } else { "off" }))
        }
        EcCommand::Battery(p) => {
            ec.set_battery(*p)?;
            st.battery = Some(*p);
            Ok(format!("Charge limit {p}%"))
        }
    }
}

/// Khôi phục sau khởi động/ngủ dậy: mode cuối (phần hệ thống), quạt và ngưỡng sạc.
pub fn reapply(ctx: &Ctx) -> Vec<String> {
    let _guard = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = ctx.runner();
    let mut st = ctx.state();
    let mut notes = vec![];
    if let Some(mode) = st.power_mode
        && let Err(e) = power::apply_mode(&mut r, &mut st, mode, None, true)
    {
        notes.push(format!("power: {e}"));
    }
    notes.extend(r.warnings.iter().map(|w| format!("power: {w}")));
    notes.extend(r.log);
    if ctx.ec_live() && ctx.ec_allowed() {
        let ec = ec::Ec::new(&ctx.ec_file);
        if let Some(v) = &st.fan
            && let Err(e) = ec.write_curve(v)
        {
            notes.push(format!("fan: {e}"));
        }
        if st.cooler && let Err(e) = ec.cooler_boost(true) {
            notes.push(format!("cooler boost: {e}"));
        }
        if let Some(p) = st.battery
            && let Err(e) = ec.set_battery(p)
        {
            notes.push(format!("pin: {e}"));
        }
    }
    notes
}

/// Luồng nền của helper: tắt hotspot khi không có thiết bị quá thời hạn (mỗi 30s; rẻ vì chỉ đọc 1 file).
pub fn idle_watch(ctx: &Ctx) -> ! {
    let mut since = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        let _guard = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
        let mut r = ctx.runner();
        hotspot::idle_tick(&mut r, &hotspot::Dirs::new(&ctx.run_dir), &mut since);
    }
}

/// Tắt sạch hotspot còn sót (gọi từ ExecStopPost của systemd).
pub fn hotspot_cleanup(ctx: &Ctx) -> String {
    let _guard = HARDWARE.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = ctx.runner();
    hotspot::cleanup_all(&mut r, &hotspot::Dirs::new(&ctx.run_dir))
}
