//! Giao thức qkit <-> qkit-helper: mỗi dòng là một JSON, tối đa `MAX_LINE` byte.
//! Helper chỉ nhận các lệnh trong `Request` (whitelist); không có lệnh shell tuỳ ý.
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

pub const SOCKET: &str = "/run/qkit/helper.sock";
pub const CONFIG: &str = "/etc/qkit/helper.conf";
pub const MAX_LINE: u64 = 32768;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PowerMode {
    Eco,
    Balanced,
    Performance,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GpuMode {
    Intel,
    OnDemand,
    Nvidia,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EcCommand {
    /// Bật/tắt Cooler Boost (cờ 0x98), giữ nguyên đường cong.
    CoolerBoost(bool),
    /// 15 số: [mode, 7 điểm CPU, 7 điểm GPU]; helper kiểm khoảng giá trị và độ an toàn.
    Curve(Vec<u8>),
    /// Ngưỡng sạc 50..=100 (ghi 0xef).
    Battery(u8),
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct HotspotProfile {
    pub ssid: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_upstream")]
    pub upstream_interface: String,
    #[serde(default = "default_ap")]
    pub ap_interface: String,
    #[serde(default = "default_band")]
    pub band: String,
    #[serde(default = "default_channel")]
    pub channel: u32,
    #[serde(default = "default_subnet")]
    pub subnet: String,
    #[serde(default = "yes")]
    pub allow_sunshine: bool,
    #[serde(default = "yes")]
    pub allow_tailscale: bool,
    #[serde(default)]
    pub static_leases: std::collections::BTreeMap<String, String>,
    /// Tự tắt sau N phút không có thiết bị (0 = không tự tắt).
    #[serde(default = "default_idle")]
    pub idle_minutes: u32,
}
fn default_upstream() -> String {
    "wlo1".into()
}
fn default_ap() -> String {
    "ap0".into()
}
fn default_band() -> String {
    "5".into()
}
fn default_channel() -> u32 {
    149
}
fn default_subnet() -> String {
    "10.42.0.0/24".into()
}
fn yes() -> bool {
    true
}
fn default_idle() -> u32 {
    10
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HotspotCmd {
    On {
        name: String,
        profile: Box<HotspotProfile>,
    },
    Off,
    Status,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "cmd", content = "arg", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Version,
    PowerMode(PowerMode),
    Gpu(GpuMode),
    /// Nạp driver NVIDIA ngay (modprobe), không đổi prime-select.
    GpuLoad,
    PowerStatus,
    /// Đọc EC: nhiệt, RPM, mode, đường cong, ngưỡng pin.
    Sensors,
    Ec(EcCommand),
    Hotspot(HotspotCmd),
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "status", content = "msg", rename_all = "snake_case")]
pub enum Response {
    Ok(String),
    Error(String),
}

/// Trả lời của `Request::Sensors` (JSON trong `Response::Ok`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct EcStatus {
    /// 12 Auto, 76 Basic, 128 Cooler Boost, 140 Advanced.
    pub mode: u8,
    pub cooler: bool,
    pub cpu_curve: Vec<u8>,
    pub gpu_curve: Vec<u8>,
    pub cpu_temp: u8,
    pub gpu_temp: u8,
    pub cpu_rpm: u32,
    pub gpu_rpm: u32,
    pub battery: u8,
}
/// Trả lời của `Request::PowerStatus`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct PowerStatus {
    pub mode: Option<PowerMode>,
    /// Lựa chọn PRIME đã lưu (cần đăng xuất mới có hiệu lực).
    pub gpu: Option<GpuMode>,
    /// Lựa chọn PRIME đang chạy thật.
    pub gpu_active: Option<GpuMode>,
    /// Module nvidia đã nạp (None: helper cũ không báo).
    #[serde(default)]
    pub nvidia_driver: Option<bool>,
    /// nvidia-smi chạy được.
    #[serde(default)]
    pub nvidia_smi: Option<bool>,
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct Client {
    pub mac: String,
    pub ip: String,
    pub host: String,
    pub signal: String,
    pub time: String,
}
/// Trả lời của `Request::Hotspot(Status)`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct HotspotStatus {
    pub active: bool,
    pub profile: String,
    pub ssid: String,
    pub address: String,
    pub clients: Vec<Client>,
}

/// Socket mặc định; `QKIT_HELPER_SOCKET` để thử với helper chạy tạm.
pub fn socket_path() -> PathBuf {
    std::env::var_os("QKIT_HELPER_SOCKET").map_or_else(|| PathBuf::from(SOCKET), PathBuf::from)
}

/// Gửi một lệnh tới helper. Timeout ngắn cho lệnh đọc; lệnh phần cứng dùng `call_timeout`.
pub fn call(path: &Path, request: &Request) -> Result<Response, String> {
    call_timeout(path, request, Duration::from_millis(1500))
}

pub fn call_timeout(path: &Path, request: &Request, wait: Duration) -> Result<Response, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(wait))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    let mut line = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    line.push(b'\n');
    stream.write_all(&line).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(stream.take(MAX_LINE))
        .read_line(&mut reply)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&reply).map_err(|e| e.to_string())
}

/// Gọi helper và gỡ JSON: lỗi giao tiếp hoặc `Error` đều thành `Err` (chữ dễ hiểu).
pub fn query<T: for<'a> Deserialize<'a>>(request: &Request, wait: Duration) -> Result<T, String> {
    match call_timeout(&socket_path(), request, wait) {
        Ok(Response::Ok(json)) => serde_json::from_str(&json).map_err(|e| e.to_string()),
        Ok(Response::Error(e)) => Err(e),
        Err(_) => Err(NOT_INSTALLED.into()),
    }
}
/// Gọi lệnh không trả dữ liệu; `Ok` là câu thông báo của helper.
pub fn command(request: &Request, wait: Duration) -> Result<String, String> {
    match call_timeout(&socket_path(), request, wait) {
        Ok(Response::Ok(m)) => Ok(m),
        Ok(Response::Error(e)) => Err(e),
        Err(_) => Err(NOT_INSTALLED.into()),
    }
}
pub const NOT_INSTALLED: &str = "Helper is not installed or not running (make install-helper)";

/// Phiên bản helper nếu đã cài và chạy.
pub fn helper_version() -> Option<String> {
    match call(&socket_path(), &Request::Version) {
        Ok(Response::Ok(v)) => Some(v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_parses_known_and_rejects_unknown() {
        let r: Request = serde_json::from_str(r#"{"cmd":"power_mode","arg":"eco"}"#).unwrap();
        assert_eq!(r, Request::PowerMode(PowerMode::Eco));
        assert_eq!(
            serde_json::from_str::<Request>(r#"{"cmd":"ping"}"#).unwrap(),
            Request::Ping
        );
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"exec","arg":"id"}"#).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"gpu","arg":"x"}"#).is_err());
        let r: Request = serde_json::from_str(r#"{"cmd":"ec","arg":{"battery":80}}"#).unwrap();
        assert_eq!(r, Request::Ec(EcCommand::Battery(80)));
    }
    #[test]
    fn hotspot_profile_defaults_fill_in() {
        let r: Request = serde_json::from_str(
            r#"{"cmd":"hotspot","arg":{"on":{"name":"a","profile":{"ssid":"S"}}}}"#,
        )
        .unwrap();
        let Request::Hotspot(HotspotCmd::On { profile, .. }) = r else {
            panic!("not hotspot on");
        };
        assert_eq!(profile.ap_interface, "ap0");
        assert_eq!(profile.channel, 149);
        assert_eq!(profile.idle_minutes, 10);
    }
}
