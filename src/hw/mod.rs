//! Logic phần cứng chạy trong helper (root). Mọi thứ đi qua `Runner` để dry-run/test được.
pub mod ec;
pub mod runner;

use crate::helper_proto::{Request, Response, VERSION};
use std::path::PathBuf;

/// Cấu hình chạy của helper (đường dẫn đổi được để test không cần root).
#[derive(Clone)]
pub struct Ctx {
    pub dry_run: bool,
    pub ec_file: PathBuf,
}
impl Default for Ctx {
    fn default() -> Self {
        Self {
            dry_run: false,
            ec_file: ec::EC_FILE.into(),
        }
    }
}

fn json<T: serde::Serialize>(v: &T) -> Response {
    serde_json::to_string(v).map_or_else(|e| Response::Error(e.to_string()), Response::Ok)
}

/// Thực thi một lệnh whitelist. `user`: tên người gọi (cho gsettings của desktop).
pub fn execute(ctx: &Ctx, request: Request, _user: Option<&str>) -> Response {
    match request {
        Request::Ping => Response::Ok("pong".into()),
        Request::Version => Response::Ok(VERSION.into()),
        Request::Sensors => {
            let ec = ec::Ec::new(&ctx.ec_file);
            match ec.read() {
                Ok(s) => json(&s),
                Err(e) if !ec.available() => Response::Error(format!(
                    "EC không khả dụng ({e}); cần module ec_sys write_support=1"
                )),
                Err(e) => Response::Error(e),
            }
        }
        _ => Response::Error("chưa hỗ trợ".into()),
    }
}
