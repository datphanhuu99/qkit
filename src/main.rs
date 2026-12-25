mod app;
mod pomodoro;
mod screenshot;
mod settings;
mod tray;

use gtk::{gio, glib, prelude::*};

fn main() -> glib::ExitCode {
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
    app.connect_startup(app::build);
    app.connect_command_line(|app, command| {
        if command.options_dict().contains("screenshot") {
            app.activate_action("screenshot", None);
        } else if !command.options_dict().contains("background") {
            app.activate();
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}
