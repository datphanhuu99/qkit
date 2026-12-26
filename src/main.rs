mod app;
mod pomodoro;
mod screenshot;
mod settings;
mod tray;

use gtk::{gio, glib, prelude::*};

/// GDK khởi tạo EGL/Mesa (LLVM, driver GPU) ngay khi mở màn hình: ~75 MB RSS dù chỉ chạy ở thanh
/// trên. QKit chỉ vẽ cairo, nên tắt đường GL (idle ~114 MB -> ~40 MB). Người dùng đặt biến nào thì giữ nguyên.
fn lighten_graphics() {
    for (key, value) in [
        ("GSK_RENDERER", "cairo"),
        ("__EGL_VENDOR_LIBRARY_FILENAMES", "/dev/null"),
        ("LIBGL_DRIVERS_PATH", "/dev/null"),
        ("LIBGL_DEBUG", "quiet"),
    ] {
        if std::env::var_os(key).is_none() {
            // SAFETY: gọi đầu main, trước khi có luồng nào khác.
            unsafe { std::env::set_var(key, value) };
        }
    }
}

fn main() -> glib::ExitCode {
    lighten_graphics();
    qkit::i18n::set_lang(settings::load_language());
    let app = gtk::Application::builder()
        .application_id(settings::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.add_main_option(
        "background",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start in the system tray",
        None,
    );
    app.add_main_option(
        "screenshot",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Capture and annotate a screenshot",
        None,
    );
    app.add_main_option(
        "action",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::String,
        "Run an action in the running QKit (open, power-cycle, music-toggle, hotspot-toggle)",
        Some("NAME"),
    );
    app.connect_startup(app::build);
    app.connect_command_line(|app, command| {
        let action = command
            .options_dict()
            .lookup_value("action", Some(glib::VariantTy::STRING))
            .and_then(|v| v.str().map(str::to_string));
        if let Some(name) = action {
            app.activate_action(&format!("act-{name}"), None);
        } else if command.options_dict().contains("screenshot") {
            app.activate_action("screenshot", None);
        } else if !command.options_dict().contains("background") {
            app.activate();
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}
