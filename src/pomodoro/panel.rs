use crate::app::widgets::{column, label};
use gtk::prelude::*;
use qkit::{Phase, Timer};
use std::time::Instant;

pub(crate) struct Panel {
    clock: gtk::Label,
    phase: gtk::Label,
    count: gtk::Label,
    pub(crate) primary: gtk::Button,
    pub(crate) break_button: gtk::Button,
    progress: gtk::ProgressBar,
}

impl Panel {
    pub(crate) fn append_to(outer: &gtk::Box) -> Self {
        let card = column(12);
        card.add_css_class("card");
        let phase = label("Focus", "phase");
        let clock = label("25:00", "timer");
        let count = label("0 completed · Ready", "caption");
        let progress = gtk::ProgressBar::new();
        progress.set_show_text(false);
        for l in [&phase, &clock, &count] {
            card.append(l);
        }
        card.append(&progress);
        outer.append(&card);
        let primary = gtk::Button::with_label("Start");
        primary.add_css_class("suggested-action");
        outer.append(&primary);
        let break_button = gtk::Button::with_label("Take a break now");
        outer.append(&break_button);
        Self {
            clock,
            phase,
            count,
            primary,
            break_button,
            progress,
        }
    }

    pub(crate) fn refresh(&self, timer: &Timer, now: Instant, display: &str, state: &str) {
        self.clock.set_label(display);
        self.phase.set_label(timer.phase.label());
        self.count
            .set_label(&format!("{} completed · {state}", timer.completed));
        self.primary.set_label(timer.primary_label());
        self.break_button.set_label(if timer.phase == Phase::Focus {
            "Take a break now"
        } else {
            "Skip this break"
        });
        self.progress.set_fraction(timer.progress(now));
    }
}
