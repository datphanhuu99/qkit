use crate::tr;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub focus_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    pub sessions: u32,
    pub auto_advance: bool,
    pub break_overlay: bool,
    pub launch_on_login: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            sessions: 4,
            auto_advance: true,
            break_overlay: true,
            launch_on_login: false,
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<(), &'static str> {
        if ![
            self.focus_minutes,
            self.short_break_minutes,
            self.long_break_minutes,
        ]
        .iter()
        .all(|v| (1..=180).contains(v))
        {
            return Err(tr!("Durations must be between 1 and 180 minutes."));
        }
        if !(1..=12).contains(&self.sessions) {
            return Err(tr!("Sessions must be between 1 and 12."));
        }
        Ok(())
    }
    fn duration(&self, phase: Phase) -> Duration {
        Duration::from_secs(
            u64::from(match phase {
                Phase::Focus => self.focus_minutes,
                Phase::ShortBreak => self.short_break_minutes,
                Phase::LongBreak => self.long_break_minutes,
            }) * 60,
        )
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}
impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Focus => tr!("Focus"),
            Self::ShortBreak => tr!("Short break"),
            Self::LongBreak => tr!("Long break"),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ready,
    Running,
    Paused,
}
#[derive(Debug)]
pub struct Timer {
    pub settings: Settings,
    pub phase: Phase,
    pub state: State,
    pub completed: u64,
    remaining: Duration,
    total: Duration,
    deadline: Option<Instant>,
    deferred_break: Option<(Phase, Duration, Duration)>,
}
impl Timer {
    pub fn new(settings: Settings) -> Result<Self, &'static str> {
        settings.validate()?;
        let remaining = settings.duration(Phase::Focus);
        Ok(Self {
            settings,
            phase: Phase::Focus,
            state: State::Ready,
            completed: 0,
            remaining,
            total: remaining,
            deadline: None,
            deferred_break: None,
        })
    }
    pub fn remaining(&self, now: Instant) -> Duration {
        self.deadline
            .map_or(self.remaining, |d| d.saturating_duration_since(now))
    }
    pub fn progress(&self, now: Instant) -> f64 {
        (1. - self.remaining(now).as_secs_f64() / self.total.as_secs_f64()).clamp(0., 1.)
    }
    pub fn display(&self, now: Instant) -> String {
        let value = self.remaining(now).as_secs_f64().ceil() as u64;
        format!("{:02}:{:02}", value / 60, value % 60)
    }
    pub fn primary_label(&self) -> &'static str {
        match self.state {
            State::Ready => tr!("Start"),
            State::Running => tr!("Pause"),
            State::Paused => tr!("Resume"),
        }
    }
    /// Reconcile expiry before applying a user command so a delayed tick cannot lose a completion.
    pub fn toggle(&mut self, now: Instant) -> Option<Phase> {
        if let Some(done) = self.tick(now) {
            return Some(done);
        }
        if self.state == State::Running {
            self.remaining = self.remaining(now);
            self.deadline = None;
            self.state = State::Paused;
        } else {
            self.start(now);
        }
        None
    }
    fn start(&mut self, now: Instant) {
        self.deadline = Some(now + self.remaining);
        self.state = State::Running;
    }
    pub fn tick(&mut self, now: Instant) -> Option<Phase> {
        if !self.deadline.is_some_and(|d| now >= d) {
            return None;
        }
        let done = self.phase;
        if let Some((phase, remaining, total)) = self.deferred_break.take() {
            self.phase = phase;
            self.remaining = remaining;
            self.total = total;
            self.start(now);
            return Some(done);
        }
        let next = if done == Phase::Focus {
            self.completed += 1;
            if self
                .completed
                .is_multiple_of(u64::from(self.settings.sessions))
            {
                Phase::LongBreak
            } else {
                Phase::ShortBreak
            }
        } else {
            Phase::Focus
        };
        self.prepare(next);
        if self.settings.auto_advance {
            self.start(now);
        }
        Some(done)
    }
    fn prepare(&mut self, phase: Phase) {
        self.deferred_break = None;
        self.phase = phase;
        self.state = State::Ready;
        self.deadline = None;
        self.remaining = self.settings.duration(phase);
        self.total = self.remaining;
    }
    pub fn reset(&mut self) {
        self.completed = 0;
        self.prepare(Phase::Focus);
    }
    pub fn break_now(&mut self, now: Instant) -> Option<Phase> {
        let done = self.tick(now);
        if let Some((phase, remaining, total)) = self.deferred_break.take() {
            self.phase = phase;
            self.remaining = remaining;
            self.total = total;
            self.start(now);
        } else if self.phase == Phase::Focus {
            self.prepare(Phase::ShortBreak);
        }
        if self.state != State::Running {
            self.start(now);
        }
        done
    }
    pub fn skip_break(&mut self, now: Instant) -> Option<Phase> {
        let done = self.tick(now);
        if self.phase != Phase::Focus {
            self.prepare(Phase::Focus);
            self.start(now);
        } else if done.is_some() && self.state == State::Ready {
            self.start(now);
        }
        done
    }
    /// Postpone the current break without counting the delay as a completed focus session.
    pub fn snooze_break(&mut self, now: Instant) -> Option<Phase> {
        let done = self.tick(now);
        if self.phase != Phase::Focus {
            self.deferred_break = Some((self.phase, self.remaining(now), self.total));
            self.phase = Phase::Focus;
            self.remaining = Duration::from_secs(5 * 60);
            self.total = self.remaining;
            self.start(now);
        }
        done
    }
    pub fn apply_settings(&mut self, settings: Settings) -> Result<(), &'static str> {
        settings.validate()?;
        self.settings = settings;
        if self.state == State::Ready {
            self.remaining = self.settings.duration(self.phase);
            self.total = self.remaining;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn timer() -> Timer {
        Timer::new(Settings {
            focus_minutes: 1,
            short_break_minutes: 1,
            long_break_minutes: 2,
            auto_advance: false,
            ..Settings::default()
        })
        .unwrap()
    }
    #[test]
    fn pause_resume_preserves_fractional_time() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        t.toggle(now + Duration::from_millis(1500));
        assert_eq!(t.state, State::Paused);
        assert_eq!(
            t.remaining(now + Duration::from_secs(500)),
            Duration::from_millis(58500)
        );
        t.toggle(now + Duration::from_secs(500));
        assert_eq!(t.tick(now + Duration::from_millis(558499)), None);
        assert_eq!(
            t.tick(now + Duration::from_millis(558500)),
            Some(Phase::Focus)
        );
    }
    #[test]
    fn long_break_after_four_completed_sessions() {
        let mut t = timer();
        let mut now = Instant::now();
        for session in 1..=4 {
            t.toggle(now);
            now += Duration::from_secs(60);
            assert_eq!(t.tick(now), Some(Phase::Focus));
            assert_eq!(t.completed, session);
            assert_eq!(
                t.phase,
                if session == 4 {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            );
            assert_eq!(t.state, State::Ready);
            t.skip_break(now);
            t.toggle(now); // Pause the fresh focus to prepare the next iteration.
        }
    }
    #[test]
    fn interruption_and_skipping_do_not_count_as_completion() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        t.break_now(now + Duration::from_secs(10));
        assert_eq!(t.phase, Phase::ShortBreak);
        assert_eq!(t.completed, 0);
        assert_eq!(t.skip_break(now + Duration::from_secs(20)), None);
        assert_eq!(t.phase, Phase::Focus);
        assert_eq!(t.state, State::Running);
        assert_eq!(t.completed, 0);
    }
    #[test]
    fn delayed_pause_reports_completion_once() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        assert_eq!(t.toggle(now + Duration::from_secs(70)), Some(Phase::Focus));
        assert_eq!(t.tick(now + Duration::from_secs(71)), None);
        assert_eq!(t.completed, 1);
        assert_eq!(t.state, State::Ready);
    }
    #[test]
    fn auto_advance_starts_next_phase_at_observation_time() {
        let mut t = timer();
        t.settings.auto_advance = true;
        let now = Instant::now();
        t.toggle(now);
        t.tick(now + Duration::from_secs(1000));
        assert_eq!(t.completed, 1);
        assert_eq!(t.state, State::Running);
        assert_eq!(
            t.remaining(now + Duration::from_secs(1000)),
            Duration::from_secs(60)
        );
    }
    #[test]
    fn settings_preserve_active_and_paused_session() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        let s = Settings {
            focus_minutes: 10,
            ..t.settings.clone()
        };
        t.apply_settings(s.clone()).unwrap();
        assert_eq!(t.remaining(now), Duration::from_secs(60));
        t.toggle(now + Duration::from_secs(10));
        t.apply_settings(s).unwrap();
        assert_eq!(t.remaining(now), Duration::from_secs(50));
        t.reset();
        assert_eq!(t.remaining(now), Duration::from_secs(600));
    }
    #[test]
    fn snooze_restores_break_without_counting_a_focus_session() {
        let mut t = timer();
        let now = Instant::now();
        t.settings.auto_advance = true;
        t.toggle(now);
        t.tick(now + Duration::from_secs(60));
        t.snooze_break(now + Duration::from_secs(70));
        assert_eq!(t.phase, Phase::Focus);
        assert_eq!(
            t.remaining(now + Duration::from_secs(70)),
            Duration::from_secs(300)
        );
        t.tick(now + Duration::from_secs(370));
        assert_eq!(t.phase, Phase::ShortBreak);
        assert_eq!(
            t.remaining(now + Duration::from_secs(370)),
            Duration::from_secs(50)
        );
        assert_eq!(t.completed, 1);
        assert_eq!(t.state, State::Running);
    }
    #[test]
    fn snooze_preserves_long_break_and_reset_cancels_it() {
        let mut t = timer();
        let now = Instant::now();
        t.prepare(Phase::LongBreak);
        t.start(now);
        t.snooze_break(now + Duration::from_secs(10));
        t.break_now(now + Duration::from_secs(20));
        assert_eq!(t.phase, Phase::LongBreak);
        assert_eq!(
            t.remaining(now + Duration::from_secs(20)),
            Duration::from_secs(110)
        );
        t.snooze_break(now + Duration::from_secs(30));
        t.reset();
        t.toggle(now + Duration::from_secs(40));
        t.tick(now + Duration::from_secs(100));
        assert_eq!(t.phase, Phase::ShortBreak);
        assert_eq!(t.completed, 1);
    }
    #[test]
    fn invalid_external_settings_are_rejected() {
        for value in [0, 181, u32::MAX] {
            assert!(
                Timer::new(Settings {
                    focus_minutes: value,
                    ..Settings::default()
                })
                .is_err()
            );
        }
        assert!(
            Timer::new(Settings {
                sessions: 0,
                ..Settings::default()
            })
            .is_err()
        );
        assert!(serde_json::from_str::<Settings>(r#"{"focus_minutes":-1}"#).is_err());
    }
    #[test]
    fn break_commands_at_expiry_apply_to_the_next_phase() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        assert_eq!(
            t.break_now(now + Duration::from_secs(60)),
            Some(Phase::Focus)
        );
        assert_eq!(t.phase, Phase::ShortBreak);
        assert_eq!(t.state, State::Running);
        assert_eq!(
            t.skip_break(now + Duration::from_secs(120)),
            Some(Phase::ShortBreak)
        );
        assert_eq!(t.phase, Phase::Focus);
        assert_eq!(t.state, State::Running);
        assert_eq!(t.completed, 1);
    }
    #[test]
    fn settings_do_not_change_active_progress() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        let progress = t.progress(now + Duration::from_secs(30));
        t.apply_settings(Settings {
            focus_minutes: 100,
            ..Settings::default()
        })
        .unwrap();
        assert_eq!(t.progress(now + Duration::from_secs(30)), progress);
        assert_eq!(progress, 0.5);
    }
    #[test]
    fn reset_clears_deadline_and_count() {
        let mut t = timer();
        let now = Instant::now();
        t.toggle(now);
        t.tick(now + Duration::from_secs(60));
        t.reset();
        assert_eq!(t.completed, 0);
        assert_eq!(t.phase, Phase::Focus);
        assert_eq!(t.state, State::Ready);
        assert_eq!(t.tick(now + Duration::from_secs(500)), None);
    }
}
