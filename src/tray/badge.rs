//! Các icon phụ trên thanh trên (🌡 số liệu, ⚡ power, [Q] mở QKit, ...) tạo từ cùng một tiến trình.
//! `Hub` giữ các icon đang hiện: tạo khi cần, tắt khi không còn lý do hiện, chỉ cập nhật khi đổi.
use qkit::tr;
use super::{Command, Page, icon};
use futures_channel::mpsc::UnboundedSender;
use ksni::{
    MenuItem,
    blocking::TrayMethods,
    menu::{CheckmarkItem, StandardItem},
};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Power,
    Fan,
    Hotspot,
    Music,
    Launcher,
}
impl Kind {
    fn slug(self) -> &'static str {
        match self {
            Kind::Power => "power",
            Kind::Fan => "fan",
            Kind::Hotspot => "hotspot",
            Kind::Music => "music",
            Kind::Launcher => "launcher",
        }
    }
    fn page(self) -> Page {
        match self {
            Kind::Launcher => Page::Overview,
            Kind::Power => Page::Perf,
            Kind::Fan => Page::Fan,
            Kind::Hotspot => Page::Hotspot,
            Kind::Music => Page::Music,
        }
    }
    /// Lệnh khi nhấp giữa; `None` = mở cửa sổ QKit.
    fn middle_click(self) -> Option<Command> {
        match self {
            Kind::Music => Some(Command::MusicToggle),
            Kind::Fan => Some(Command::CoolerBoost),
            Kind::Hotspot => Some(Command::HotspotToggle),
            Kind::Power => Some(Command::PowerCycle),
            Kind::Launcher => None,
        }
    }
    /// Lệnh khi cuộn. GNOME gửi delta âm khi cuộn lên, nên đảo dấu: cuộn lên = tăng.
    fn scroll(self, dir: i32) -> Option<Command> {
        match self {
            Kind::Music => Some(Command::MusicVolume(-dir)),
            Kind::Fan => Some(Command::FanStep(-dir)),
            Kind::Power => Some(Command::PowerStep(-dir)),
            _ => None,
        }
    }
    fn icons(self, alert: bool, dim: bool) -> Vec<ksni::Icon> {
        match self {
            Kind::Power => icon::bolt(),
            Kind::Fan => icon::fan(alert),
            Kind::Hotspot => icon::wifi(dim),
            Kind::Music => icon::note(),
            Kind::Launcher => icon::launcher(),
        }
    }
}

/// Mục bấm được trong menu (menu chỉ là chữ — giới hạn dbusmenu).
#[derive(Clone, PartialEq, Debug)]
pub struct Action {
    pub label: String,
    pub command: Command,
    pub checked: Option<bool>,
}

/// Mọi thứ hiển thị của một icon; so sánh bằng `==` để khỏi cập nhật thừa.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct View {
    pub visible: bool,
    pub label: String,
    pub guide: String,
    pub info: Vec<String>,
    pub actions: Vec<Action>,
    pub alert: bool,
    pub dim: bool,
    pub tip: String,
}

pub struct Badge {
    kind: Kind,
    icons: Vec<ksni::Icon>,
    view: View,
    sender: UnboundedSender<Command>,
}
impl Badge {
    fn show(&self) {
        let _ = self.sender.unbounded_send(Command::Page(self.kind.page()));
    }
}
impl ksni::Tray for Badge {
    fn id(&self) -> String {
        format!("{}.{}", crate::settings::APP_ID, self.kind.slug())
    }
    fn title(&self) -> String {
        format!("QKit {}", self.kind.slug())
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }
    fn x_ayatana_label(&self) -> String {
        self.view.label.clone()
    }
    fn x_ayatana_label_guide(&self) -> String {
        self.view.guide.clone()
    }
    // Nhấp giữa (SecondaryActivate) và nhấp đúp (Activate) mở thẳng cửa sổ; nhấp trái luôn mở menu.
    fn activate(&mut self, _: i32, _: i32) {
        self.show();
    }
    // Nhấp giữa: thao tác nhanh theo icon (nhạc play/pause, quạt Cooler Boost, hotspot bật/tắt).
    fn secondary_activate(&mut self, _: i32, _: i32) {
        match self.kind.middle_click() {
            Some(c) => {
                let _ = self.sender.unbounded_send(c);
            }
            None => self.show(),
        }
    }
    // Cuộn: nhạc = âm lượng, quạt = đổi profile, power = đổi chế độ.
    fn scroll(&mut self, delta: i32, orientation: ksni::Orientation) {
        if orientation != ksni::Orientation::Vertical || delta == 0 {
            return;
        }
        if let Some(c) = self.kind.scroll(delta.signum()) {
            let _ = self.sender.unbounded_send(c);
        }
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: self.view.tip.clone(),
            ..Default::default()
        }
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: tr!("Open QKit").into(),
                activate: Box::new(|t: &mut Self| t.show()),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
        ];
        items.extend(self.view.info.iter().map(|l| {
            StandardItem {
                label: l.clone(),
                enabled: false,
                ..Default::default()
            }
            .into()
        }));
        if !self.view.actions.is_empty() {
            items.push(MenuItem::Separator);
        }
        for a in &self.view.actions {
            let command = a.command;
            let activate = Box::new(move |t: &mut Self| {
                let _ = t.sender.unbounded_send(command);
            });
            items.push(match a.checked {
                Some(checked) => CheckmarkItem {
                    label: a.label.clone(),
                    checked,
                    activate,
                    ..Default::default()
                }
                .into(),
                None => StandardItem {
                    label: a.label.clone(),
                    activate,
                    ..Default::default()
                }
                .into(),
            });
        }
        items
    }
}

pub struct Hub {
    sender: UnboundedSender<Command>,
    handles: HashMap<Kind, ksni::blocking::Handle<Badge>>,
}
impl Hub {
    pub fn new(sender: UnboundedSender<Command>) -> Self {
        Self {
            sender,
            handles: HashMap::new(),
        }
    }
    /// Đưa trạng thái mong muốn của các icon về thực tế.
    pub fn sync(&mut self, wanted: impl IntoIterator<Item = (Kind, View)>) {
        for (kind, view) in wanted {
            if !view.visible {
                if let Some(h) = self.handles.remove(&kind) {
                    h.shutdown();
                }
                continue;
            }
            if let Some(h) = self.handles.get(&kind) {
                h.update(move |b| {
                    if b.view != view {
                        if b.view.alert != view.alert || b.view.dim != view.dim {
                            b.icons = kind.icons(view.alert, view.dim);
                        }
                        b.view = view;
                    }
                });
            } else if let Ok(h) = (Badge {
                kind,
                icons: kind.icons(view.alert, view.dim),
                view,
                sender: self.sender.clone(),
            })
            .assume_sni_available(true)
            .spawn()
            .map_err(|e| eprintln!("qkit: cannot create icon {kind:?}: {e}"))
            {
                self.handles.insert(kind, h);
            }
        }
    }
    pub fn shutdown(&mut self) {
        for (_, h) in self.handles.drain() {
            h.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_up_raises_and_middle_click_maps() {
        // GNOME: cuộn lên = delta âm → dir -1 → bước +1.
        assert_eq!(Kind::Music.scroll(-1), Some(Command::MusicVolume(1)));
        assert_eq!(Kind::Fan.scroll(1), Some(Command::FanStep(-1)));
        assert_eq!(Kind::Power.scroll(-1), Some(Command::PowerStep(1)));
        assert_eq!(Kind::Hotspot.scroll(1), None);
        assert_eq!(Kind::Music.middle_click(), Some(Command::MusicToggle));
        assert_eq!(Kind::Fan.middle_click(), Some(Command::CoolerBoost));
        assert_eq!(Kind::Hotspot.middle_click(), Some(Command::HotspotToggle));
        assert_eq!(Kind::Launcher.middle_click(), None);
    }
}
