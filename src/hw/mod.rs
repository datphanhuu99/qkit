//! Logic phần cứng chạy trong helper (root). Mọi thứ đi qua `Runner` để dry-run/test được.
pub mod ec;
pub mod power;
pub mod runner;
pub mod state;

use crate::helper_proto::{EcCommand, Request, Response, VERSION};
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
}
impl Default for Ctx {
    fn default() -> Self {
        Self {
            dry_run: false,
            ec_file: ec::EC_FILE.into(),
            state_dir: "/var/lib/qkit".into(),
            root: "/".into(),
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
        msg.push_str("\nLưu ý: ");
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
        Request::Sensors => {
            let ec = ec::Ec::new(&ctx.ec_file);
            match ec.read() {
                Ok(s) => json(&s),
                Err(e) if !ec.available() => fail(format!(
                    "EC không khả dụng ({e}); cần module ec_sys write_support=1"
                )),
                Err(e) => fail(e),
            }
        }
        Request::PowerStatus => json(&power::status(&ctx.runner(), &ctx.state())),
        Request::PowerMode(mode) => {
            let (mut r, mut st) = (ctx.runner(), ctx.state());
            match power::apply_mode(&mut r, &mut st, mode, user, false).and_then(|()| ctx.save(&st))
            {
                Ok(()) => done(&r, &format!("Đã chuyển chế độ {mode:?}")),
                Err(e) => fail(e),
            }
        }
        Request::Gpu(mode) => {
            let (mut r, mut st) = (ctx.runner(), ctx.state());
            match power::select_gpu(&mut r, &mut st, mode).and_then(|()| ctx.save(&st)) {
                Ok(()) => done(&r, "Đã chọn GPU. Đăng xuất hoặc khởi động lại để có hiệu lực."),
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
        _ => fail("chưa hỗ trợ".into()),
    }
}

fn ec_command(ctx: &Ctx, st: &mut State, cmd: &EcCommand) -> Result<String, String> {
    let ec = ec::Ec::new(&ctx.ec_file);
    // Kiểm hợp lệ luôn chạy, kể cả khi chỉ dry-run.
    match cmd {
        EcCommand::Curve(v) => ec::validate(v)?,
        EcCommand::Battery(p) if !(ec::BATTERY_MIN..=ec::BATTERY_MAX).contains(p) => {
            return Err(format!(
                "ngưỡng sạc phải {}..{}%",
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
            Ok("Đã áp dụng đường cong quạt".into())
        }
        EcCommand::CoolerBoost(on) => {
            ec.cooler_boost(*on)?;
            st.cooler = *on;
            Ok(format!("Cooler Boost {}", if *on { "bật" } else { "tắt" }))
        }
        EcCommand::Battery(p) => {
            ec.set_battery(*p)?;
            st.battery = Some(*p);
            Ok(format!("Ngưỡng sạc {p}%"))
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
    if ctx.ec_live() {
        let ec = ec::Ec::new(&ctx.ec_file);
        if let Some(v) = &st.fan
            && let Err(e) = ec.write_curve(v)
        {
            notes.push(format!("quạt: {e}"));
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
