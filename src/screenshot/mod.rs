use qkit::tr;
mod editor;
mod shortcut;

pub(crate) use shortcut::open as open_shortcut;

use gtk::{gdk_pixbuf::Pixbuf, gio, glib, prelude::*};
use std::{collections::HashMap, time::Duration};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

pub(crate) fn start(app: gtk::Application, on_captured: impl FnOnce() + 'static) {
    glib::spawn_future_local(async move {
        // Give the tray menu and fallback window time to disappear.
        glib::timeout_future(Duration::from_millis(250)).await;
        let result = capture().await;
        on_captured();
        match result {
            Ok(Some(image)) => editor::open(&app, image),
            Ok(None) => (),
            Err(error) => {
                let dialog = gtk::MessageDialog::builder()
                    .application(&app)
                    .message_type(gtk::MessageType::Error)
                    .buttons(gtk::ButtonsType::Close)
                    .text(tr!("Could not capture the screen"))
                    .secondary_text(tr!(
                        "Check your desktop screenshot portal and permissions.\n{}",
                        error
                    ))
                    .build();
                dialog.connect_response(|dialog, _| dialog.close());
                dialog.present();
            }
        }
    });
}

async fn capture() -> Result<Option<Pixbuf>, Box<dyn std::error::Error>> {
    let bus = gio::bus_get_future(gio::BusType::Session).await?;
    let sender = bus.unique_name().ok_or("No session bus name")?;
    let sender = sender.trim_start_matches(':').replace('.', "_");
    let token = format!("qkit_{}", glib::uuid_string_random().replace('-', "_"));
    let path = format!("{PATH}/request/{sender}/{token}");
    let options = HashMap::from([
        ("handle_token", token.to_variant()),
        ("interactive", true.to_variant()),
    ]);
    // Subscribe before calling Screenshot, since Response can arrive before the reply.
    let (tx, rx) = futures_channel::oneshot::channel();
    let tx = std::cell::Cell::new(Some(tx));
    let _subscription = bus.subscribe_to_signal(
        Some(PORTAL),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&path),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some(tx) = tx.take() {
                let _ = tx.send(signal.parameters.clone());
            }
        },
    );
    let reply = bus
        .call_future(
            Some(PORTAL),
            PATH,
            "org.freedesktop.portal.Screenshot",
            "Screenshot",
            Some(&("", options).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await?;
    if reply.child_value(0).str() != Some(&path) {
        return Err("Unexpected screenshot request path".into());
    }
    let response = glib::future_with_timeout(Duration::from_secs(180), rx).await??;
    let (code, results) = response
        .get::<(u32, HashMap<String, glib::Variant>)>()
        .ok_or("Invalid screenshot response")?;
    let uri = match results.get("uri") {
        Some(value) => value.str().ok_or("Invalid screenshot URI")?,
        None => "",
    };
    match code {
        1 => return Ok(None),
        // GNOME can report a dismissed interactive picker as a generic
        // failure with no file, rather than the explicit cancellation code.
        0 | 2 if uri.is_empty() && results.keys().all(|key| key == "uri") => return Ok(None),
        0 if !uri.is_empty() => (),
        _ => return Err(tr!("The desktop declined the screenshot request").into()),
    }
    let file = gio::File::for_uri(uri);
    if !file.is_native() {
        return Err("Expected a local screenshot file".into());
    }
    let stream = file.read_future(glib::Priority::DEFAULT).await?;
    Ok(Some(Pixbuf::from_stream_future(&stream).await?))
}
