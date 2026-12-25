// Keep the timer usable without the GTK application.
#[path = "pomodoro/timer.rs"]
mod timer;

pub use timer::{Phase, Settings, State, Timer};
pub mod helper_proto;
pub mod hw;
pub mod sys;
