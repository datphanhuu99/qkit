use qkit::tr;
use crate::app::widgets::{column, label};
use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};

const MEDIA: &str = "org.gnome.settings-daemon.plugins.media-keys";
const CUSTOM: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
const LIST: &str = "custom-keybindings";
const PATH: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/qkit-screenshot/";

struct Shortcuts {
    media: gio::Settings,
    capture: gio::Settings,
}

impl Shortcuts {
    fn load() -> Option<Self> {
        let source = gio::SettingsSchemaSource::default()?;
        source.lookup(MEDIA, true)?;
        source.lookup(CUSTOM, true)?;
        Some(Self {
            media: gio::Settings::new(MEDIA),
            capture: gio::Settings::with_path(CUSTOM, PATH),
        })
    }

    fn current(&self) -> Option<String> {
        // Menu Capture temporarily removes the path from GNOME's active list
        // while keeping the shortcut here for editing and restoration.
        let binding = self.capture.string("binding");
        (!binding.is_empty()).then(|| binding.to_string())
    }

    fn save(&self, binding: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
        // Re-read on save to preserve changes made in GNOME Settings.
        let mut paths = self
            .media
            .strv(LIST)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        if let Some(binding) = binding {
            for path in paths.iter().filter(|p| p.as_str() != PATH) {
                let other = gio::Settings::with_path(CUSTOM, path);
                if gtk::accelerator_parse(other.string("binding"))
                    == gtk::accelerator_parse(binding)
                {
                    return Err(tr!(
                        "Already assigned to {}. Choose another shortcut.",
                        other.string("name")
                    )
                    .into());
                }
            }
            let exe = glib::shell_quote(std::env::current_exe()?);
            let command = format!(
                "{} --screenshot",
                exe.to_str().ok_or(tr!("Invalid executable path"))?
            );
            self.capture.set_string("name", "QKit screenshot")?;
            self.capture.set_string("command", &command)?;
            self.capture.set_string("binding", binding)?;
            if !paths.iter().any(|p| p == PATH) {
                paths.push(PATH.into());
                self.media.set_strv(LIST, paths)?;
            }
        } else {
            paths.retain(|p| p != PATH);
            self.media.set_strv(LIST, paths)?;
            for key in ["binding", "command", "name"] {
                self.capture.reset(key);
            }
        }
        Ok(())
    }
}

pub fn open(app: &gtk::Application, parent: Option<&gtk::Window>) {
    const TITLE: &str = "Screenshot shortcut";
    if let Some(window) = app
        .windows()
        .iter()
        .find(|w| w.title().as_deref() == Some(TITLE))
    {
        window.present();
        return;
    }
    let window = gtk::Window::builder()
        .application(app)
        .title(TITLE)
        .resizable(false)
        .modal(true)
        .build();
    window.set_transient_for(parent);
    let content = column(16);
    content.add_css_class("app-content");
    window.set_child(Some(&content));
    let Some(settings) = Shortcuts::load() else {
        content.append(&gtk::Label::new(Some(
            tr!("Set a desktop shortcut for qkit --screenshot in your system settings."),
        )));
        window.present();
        return;
    };
    let hint = gtk::Label::new(Some(
        tr!("Press a key combination to capture from anywhere.\nUse Ctrl, Alt or Super with another key."),
    ));
    content.append(&hint);
    let current = settings.current();
    let display = label(tr!("No shortcut"), "phase");
    if let Some((key, mods)) = current.as_deref().and_then(gtk::accelerator_parse) {
        display.set_text(&gtk::accelerator_get_label(key, mods));
    }
    content.append(&display);
    let error = label("", "status");
    error.set_wrap(true);
    error.set_max_width_chars(44);
    content.append(&error);
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let clear = gtk::Button::with_label(tr!("Clear"));
    clear.set_sensitive(current.is_some());
    let cancel = gtk::Button::with_label(tr!("Cancel"));
    let save = gtk::Button::with_label(tr!("Save shortcut"));
    save.add_css_class("suggested-action");
    save.set_sensitive(false);
    for b in [&clear, &cancel, &save] {
        actions.append(b);
    }
    content.append(&actions);
    let pending = Rc::new(RefCell::new(current));
    let choice = pending.clone();
    let label = display.clone();
    let apply = save.clone();
    let message = error.clone();
    clear.connect_clicked(move |b| {
        choice.take();
        label.set_text(tr!("No shortcut"));
        message.set_text("");
        b.set_sensitive(false);
        apply.set_sensitive(true);
    });
    let weak = window.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(w) = weak.upgrade() {
            w.close()
        }
    });
    let weak = window.downgrade();
    let choice = pending.clone();
    let message = error.clone();
    save.connect_clicked(move |_| match settings.save(choice.borrow().as_deref()) {
        Ok(()) => {
            if let Some(w) = weak.upgrade() {
                w.close()
            }
        }
        Err(e) => message.set_text(&e.to_string()),
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = window.downgrade();
    keys.connect_key_pressed(move |controller, key, code, mods| {
        // GTK supplies the shifted symbol (e.g. $). Resolve the key on the
        // active layout without Shift, keeping Shift in the accelerator.
        let mut key = key;
        if mods.contains(gdk::ModifierType::SHIFT_MASK)
            && let Some(event) = controller.current_event()
            && let Some(press) = event.downcast_ref::<gdk::KeyEvent>()
            && let Some(display) = event.display()
            && let Some((base, ..)) = display.translate_key(
                code,
                mods - gdk::ModifierType::SHIFT_MASK,
                press.layout() as i32,
            )
        {
            key = base;
        }
        let mods = mods & gtk::accelerator_get_default_mod_mask();
        if key == gdk::Key::Escape {
            if let Some(w) = weak.upgrade() {
                w.close();
            }
        } else if !mods.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        ) {
            return glib::Propagation::Proceed;
        } else if gtk::accelerator_valid(key, mods) {
            let key = key.to_lower();
            pending.replace(Some(gtk::accelerator_name(key, mods).to_string()));
            display.set_text(&gtk::accelerator_get_label(key, mods));
            error.set_text("");
            clear.set_sensitive(true);
            save.set_sensitive(true);
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    window.present();
}
