use qkit::tr;
mod overlay;
mod panel;

pub(crate) use overlay::sync_overlays;
pub(crate) use panel::Panel;

use crate::app::Shared;
use gtk::prelude::*;
use qkit::{Settings, Timer};
use std::{rc::Rc, time::Instant};

// The app is a continuous break reminder; the timer engine also supports manual cycles.
pub(crate) fn focus_timer(mut settings: Settings) -> Timer {
    // Normalize the legacy preference so existing installations cannot remain in manual mode.
    settings.auto_advance = true;
    let mut timer = Timer::new(settings).expect("validated settings");
    timer.toggle(Instant::now());
    timer
}
pub(crate) fn restart_cycle(timer: &mut Timer, now: Instant) {
    timer.reset();
    timer.toggle(now);
}

pub(crate) fn reset_dialog(ui: &Shared) {
    let u = ui.borrow();
    let Some(window) = u.fallback_window() else {
        return;
    };
    window.present();
    let dialog = gtk::MessageDialog::builder()
        .application(&u.app)
        .transient_for(window)
        .modal(true)
        .message_type(gtk::MessageType::Question)
        .buttons(gtk::ButtonsType::None)
        .text(tr!("Reset this Pomodoro cycle?"))
        .secondary_text(tr!("This clears completed sessions and returns to a fresh focus timer."))
        .build();
    dialog.add_button(tr!("Cancel"), gtk::ResponseType::Cancel);
    dialog.add_button(tr!("Reset cycle"), gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Cancel);
    let weak = Rc::downgrade(ui);
    dialog.connect_response(move |d, response| {
        if response == gtk::ResponseType::Accept
            && let Some(ui) = weak.upgrade()
        {
            let mut u = ui.borrow_mut();
            restart_cycle(&mut u.timer, Instant::now());
            u.overlay_dismissed = false;
            drop(u);
            crate::app::refresh(&ui);
        }
        d.close();
    });
    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    use qkit::{Phase, State};
    use std::time::Duration;
    #[test]
    fn focus_starts_automatically_even_with_legacy_manual_settings() {
        let mut timer = focus_timer(Settings {
            focus_minutes: 1,
            short_break_minutes: 1,
            auto_advance: false,
            ..Settings::default()
        });
        let now = Instant::now();
        assert_eq!(timer.phase, Phase::Focus);
        assert_eq!(timer.state, State::Running);
        assert!(timer.settings.auto_advance);
        assert_eq!(
            timer.tick(now + Duration::from_secs(61)),
            Some(Phase::Focus)
        );
        assert_eq!(timer.phase, Phase::ShortBreak);
        assert_eq!(timer.state, State::Running);
        assert_eq!(
            timer.tick(now + Duration::from_secs(122)),
            Some(Phase::ShortBreak)
        );
        assert_eq!(timer.phase, Phase::Focus);
        assert_eq!(timer.state, State::Running);
    }
    #[test]
    fn reset_starts_a_fresh_focus_countdown() {
        let mut timer = focus_timer(Settings::default());
        let now = Instant::now();
        timer.break_now(now);
        timer.toggle(now);
        assert_eq!(timer.state, State::Paused);
        restart_cycle(&mut timer, now);
        assert_eq!(timer.phase, Phase::Focus);
        assert_eq!(timer.state, State::Running);
        assert_eq!(timer.completed, 0);
        assert_eq!(timer.remaining(now), Duration::from_secs(25 * 60));
    }
}
