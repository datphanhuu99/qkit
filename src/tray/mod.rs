use qkit::tr;
mod badge;
pub(crate) mod config;
mod icon;
pub use badge::{Action, Hub, Kind as BadgeKind, View as BadgeView};

use futures_channel::mpsc::UnboundedSender;
use ksni::{
    blocking::TrayMethods,
    menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu},
};
use qkit::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationField {
    Focus,
    ShortBreak,
    LongBreak,
    Sessions,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Overlay,
    Login,
}
/// Trang trong cửa sổ QKit (thứ tự = thứ tự thanh bên).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Fan,
    Battery,
    Perf,
    Hotspot,
    Music,
    Pomodoro,
    Screenshot,
    Settings,
}
impl Page {
    /// Các trang áp dụng cho máy này (quạt/pin EC chỉ có trên laptop MSI).
    pub fn visible() -> Vec<Page> {
        let hw = qkit::sys::Hardware::get();
        Self::ALL
            .into_iter()
            .filter(|p| hw.msi || !matches!(p, Page::Fan | Page::Battery))
            .collect()
    }
    pub const ALL: [Page; 9] = [
        Page::Overview,
        Page::Fan,
        Page::Battery,
        Page::Perf,
        Page::Hotspot,
        Page::Music,
        Page::Pomodoro,
        Page::Screenshot,
        Page::Settings,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Page::Overview => tr!("Overview"),
            Page::Fan => tr!("Fan"),
            Page::Battery => tr!("Battery"),
            Page::Perf => tr!("Performance"),
            Page::Hotspot => "Hotspot",
            Page::Music => tr!("Music"),
            Page::Pomodoro => "Pomodoro",
            Page::Screenshot => tr!("Screenshot"),
            Page::Settings => tr!(tr!("Settings")),
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Page::Overview => "utilities-system-monitor-symbolic",
            Page::Fan => "weather-windy-symbolic",
            Page::Battery => "battery-good-symbolic",
            Page::Perf => "system-run-symbolic",
            Page::Hotspot => "network-wireless-hotspot-symbolic",
            Page::Music => "audio-x-generic-symbolic",
            Page::Pomodoro => "alarm-symbolic",
            Page::Screenshot => "camera-photo-symbolic",
            Page::Settings => "emblem-system-symbolic",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show,
    Page(Page),
    FanProfile(usize),
    CoolerBoost,
    HotspotOn(usize),
    HotspotOff,
    MusicToggle,
    MusicNext,
    MusicPrev,
    MusicMute,
    MusicStop,
    PowerCycle,
    /// Cuộn trên icon: ±1 bước âm lượng / profile quạt / chế độ power.
    MusicVolume(i32),
    FanStep(i32),
    PowerStep(i32),
    HotspotToggle,
    Power(qkit::helper_proto::PowerMode),
    Gpu(qkit::helper_proto::GpuMode),
    Screenshot,
    Shortcut,
    Toggle,
    Break,
    Snooze,
    Reset,
    ConfirmReset,
    CancelReset,
    Quit,
    TrayOffline,
    TrayOnline,
    Set(DurationField, u32),
    ToggleFlag(Flag),
}
#[derive(Clone, PartialEq)]
pub struct View {
    pub title: String,
    pub primary: String,
    pub on_break: bool,
    pub completed: u64,
    pub settings: Settings,
    pub reset_pending: bool,
    pub message: String,
}
pub struct Tray {
    icons: Vec<ksni::Icon>,
    pub view: View,
    pub sender: UnboundedSender<Command>,
}
impl Tray {
    fn item(&self, label: impl Into<String>, command: Command) -> ksni::MenuItem<Self> {
        StandardItem {
            label: label.into(),
            activate: Box::new(move |t: &mut Self| {
                let _ = t.sender.unbounded_send(command);
            }),
            ..Default::default()
        }
        .into()
    }
    fn duration(
        &self,
        name: &str,
        field: DurationField,
        current: u32,
        presets: &[u32],
    ) -> ksni::MenuItem<Self> {
        let maximum = if matches!(field, DurationField::Sessions) {
            12
        } else {
            180
        };
        let mut values = presets.to_vec();
        values.push(current);
        values.sort();
        values.dedup();
        let mut submenu = vec![
            RadioGroup {
                selected: values.iter().position(|v| *v == current).unwrap(),
                options: values
                    .iter()
                    .map(|v| RadioItem {
                        label: v.to_string(),
                        ..Default::default()
                    })
                    .collect(),
                select: Box::new(move |t: &mut Self, index| {
                    if let Some(value) = values.get(index) {
                        let _ = t.sender.unbounded_send(Command::Set(field, *value));
                    }
                }),
            }
            .into(),
            ksni::MenuItem::Separator,
        ];
        for (label, value, enabled) in [
            (tr!("Decrease by 1"), current.saturating_sub(1), current > 1),
            (tr!("Increase by 1"), current + 1, current < maximum),
        ] {
            submenu.push(
                StandardItem {
                    label: label.into(),
                    enabled,
                    activate: Box::new(move |t: &mut Self| {
                        let _ = t.sender.unbounded_send(Command::Set(field, value));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        SubMenu {
            label: format!("{name}: {current}"),
            submenu,
            ..Default::default()
        }
        .into()
    }
    fn flag(&self, name: &str, flag: Flag, checked: bool) -> ksni::MenuItem<Self> {
        CheckmarkItem {
            label: name.into(),
            checked,
            activate: Box::new(move |t: &mut Self| {
                let _ = t.sender.unbounded_send(Command::ToggleFlag(flag));
            }),
            ..Default::default()
        }
        .into()
    }
}
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        crate::settings::APP_ID.into()
    }
    fn title(&self) -> String {
        self.view.title.clone()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "QKit".into(),
            description: self.view.title.clone(),
            ..Default::default()
        }
    }
    // The desktop owns the native menu. Activating this item must never present a GTK window.
    fn activate(&mut self, _: i32, _: i32) {}
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        let _ = self.sender.unbounded_send(Command::TrayOffline);
        true
    }
    fn watcher_online(&self) {
        let _ = self.sender.unbounded_send(Command::TrayOnline);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let s = &self.view.settings;
        let mut items = vec![
            StandardItem {
                label: self.view.title.clone(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: tr!("{} focus sessions completed", self.view.completed),
                enabled: false,
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            self.item(&self.view.primary, Command::Toggle),
            self.item(
                if self.view.on_break {
                    tr!("Skip this break")
                } else {
                    tr!("Take a break now")
                },
                Command::Break,
            ),
        ];
        if self.view.reset_pending {
            items.push(self.item(tr!("Confirm reset cycle"), Command::ConfirmReset));
            items.push(self.item(tr!("Cancel reset"), Command::CancelReset));
        } else {
            items.push(self.item(tr!("Reset cycle…"), Command::Reset));
        }
        items.push(ksni::MenuItem::Separator);
        items.push(self.item(tr!("Take screenshot…"), Command::Screenshot));
        items.push(
            SubMenu {
                label: tr!("Settings").into(),
                submenu: vec![
                    self.duration(
                        tr!("Focus minutes"),
                        DurationField::Focus,
                        s.focus_minutes,
                        &[15, 25, 30, 45, 50, 60],
                    ),
                    self.duration(
                        tr!("Short break minutes"),
                        DurationField::ShortBreak,
                        s.short_break_minutes,
                        &[3, 5, 10, 15],
                    ),
                    self.duration(
                        tr!("Long break minutes"),
                        DurationField::LongBreak,
                        s.long_break_minutes,
                        &[10, 15, 20, 30],
                    ),
                    self.duration(
                        tr!("Sessions per long break"),
                        DurationField::Sessions,
                        s.sessions,
                        &[1, 2, 3, 4, 5, 6, 8, 12],
                    ),
                    ksni::MenuItem::Separator,
                    self.flag(
                        tr!("Full-screen break reminders"),
                        Flag::Overlay,
                        s.break_overlay,
                    ),
                    self.flag(tr!("Launch at login"), Flag::Login, s.launch_on_login),
                    self.item(tr!("Screenshot shortcut…"), Command::Shortcut),
                ],
                ..Default::default()
            }
            .into(),
        );
        if !self.view.message.is_empty() {
            items.push(
                StandardItem {
                    label: self.view.message.clone(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(ksni::MenuItem::Separator);
        items.push(self.item(tr!("Quit"), Command::Quit));
        items
    }
}
pub fn spawn(
    sender: UnboundedSender<Command>,
) -> Result<ksni::blocking::Handle<Tray>, ksni::Error> {
    Tray {
        icons: icon::sparks(),
        view: View {
            title: tr!("Focus · starting…").into(),
            primary: tr!("Pause").into(),
            on_break: false,
            completed: 0,
            settings: Settings::default(),
            reset_pending: false,
            message: String::new(),
        },
        sender,
    }
    .assume_sni_available(true)
    .spawn()
}
