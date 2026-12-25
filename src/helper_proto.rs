//! Giao thức qkit <-> qkit-helper: mỗi dòng là một JSON, tối đa `MAX_LINE` byte.
//! Helper chỉ nhận các lệnh trong `Request` (whitelist); không có lệnh shell tuỳ ý.
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

pub const SOCKET: &str = "/run/qkit/helper.sock";
pub const CONFIG: &str = "/etc/qkit/helper.conf";
pub const MAX_LINE: u64 = 4096;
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
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EcCommand {
    CoolerBoost(bool),
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(tag = "cmd", content = "arg", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Version,
    PowerMode(PowerMode),
    Gpu(GpuMode),
    Hotspot(bool),
    Ec(EcCommand),
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "status", content = "msg", rename_all = "snake_case")]
pub enum Response {
    Ok(String),
    Error(String),
}

/// Gửi một lệnh tới helper (dùng ở phía qkit). Timeout ngắn để không treo giao diện.
pub fn call(path: &Path, request: &Request) -> Result<Response, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| e.to_string())?;
    let timeout = Some(Duration::from_millis(500));
    stream
        .set_read_timeout(timeout)
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(timeout)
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

/// Phiên bản helper nếu đã cài và chạy.
pub fn helper_version() -> Option<String> {
    match call(Path::new(SOCKET), &Request::Version) {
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
    }
}
