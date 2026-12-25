//! MPRIS (org.mpris.MediaPlayer2.qkit): phím media của GNOME điều khiển nhạc QKit.
//! Chỉ giữ tên trên bus khi đang phát/tạm dừng, để không tranh phím media với trình phát khác lúc rảnh.
use super::music::{self, Music, PlayState};
use gio::prelude::*;
use gtk::{gio, glib};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

const NAME: &str = "org.mpris.MediaPlayer2.qkit";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const XML: &str = r#"<node>
 <interface name="org.mpris.MediaPlayer2">
  <method name="Raise"/><method name="Quit"/>
  <property name="CanQuit" type="b" access="read"/>
  <property name="CanRaise" type="b" access="read"/>
  <property name="HasTrackList" type="b" access="read"/>
  <property name="Identity" type="s" access="read"/>
  <property name="DesktopEntry" type="s" access="read"/>
  <property name="SupportedUriSchemes" type="as" access="read"/>
  <property name="SupportedMimeTypes" type="as" access="read"/>
 </interface>
 <interface name="org.mpris.MediaPlayer2.Player">
  <method name="Next"/><method name="Previous"/><method name="Pause"/><method name="PlayPause"/>
  <method name="Stop"/><method name="Play"/>
  <property name="PlaybackStatus" type="s" access="read"/>
  <property name="Metadata" type="a{sv}" access="read"/>
  <property name="Volume" type="d" access="read"/>
  <property name="Position" type="x" access="read"/>
  <property name="Rate" type="d" access="read"/>
  <property name="MinimumRate" type="d" access="read"/>
  <property name="MaximumRate" type="d" access="read"/>
  <property name="CanGoNext" type="b" access="read"/>
  <property name="CanGoPrevious" type="b" access="read"/>
  <property name="CanPlay" type="b" access="read"/>
  <property name="CanPause" type="b" access="read"/>
  <property name="CanSeek" type="b" access="read"/>
  <property name="CanControl" type="b" access="read"/>
 </interface>
</node>"#;

#[derive(Clone, Default, PartialEq)]
struct Snap {
    status: &'static str,
    title: String,
    volume: f64,
}

pub(crate) struct Mpris {
    owner: Option<gio::OwnerId>,
    conn: Rc<RefCell<Option<gio::DBusConnection>>>,
    snap: Rc<RefCell<Snap>>,
}

fn snapshot(m: &Music) -> Snap {
    Snap {
        status: match m.state {
            PlayState::Playing => "Playing",
            PlayState::Paused => "Paused",
            PlayState::Stopped => "Stopped",
        },
        title: m.title(),
        volume: if m.muted { 0. } else { f64::from(m.volume) / 100. },
    }
}

fn metadata(s: &Snap) -> glib::Variant {
    let mut d: HashMap<String, glib::Variant> = HashMap::new();
    if let Ok(path) = glib::variant::ObjectPath::try_from("/org/qkit/track") {
        d.insert("mpris:trackid".into(), path.to_variant());
    }
    d.insert("xesam:title".into(), s.title.to_variant());
    d.to_variant()
}

fn get(iface: &str, prop: &str, s: &Snap) -> glib::Variant {
    if iface == PLAYER {
        match prop {
            "PlaybackStatus" => s.status.to_variant(),
            "Metadata" => metadata(s),
            "Volume" => s.volume.to_variant(),
            "Position" => 0i64.to_variant(),
            "Rate" | "MinimumRate" | "MaximumRate" => 1.0f64.to_variant(),
            "CanSeek" => false.to_variant(),
            _ => true.to_variant(),
        }
    } else {
        match prop {
            "Identity" => "QKit".to_variant(),
            "DesktopEntry" => crate::settings::APP_ID.to_variant(),
            "SupportedUriSchemes" | "SupportedMimeTypes" => Vec::<String>::new().to_variant(),
            _ => false.to_variant(),
        }
    }
}

fn start(weak: std::rc::Weak<RefCell<super::Ui>>, snap: Rc<RefCell<Snap>>, conn_cell: Rc<RefCell<Option<gio::DBusConnection>>>) -> Option<gio::OwnerId> {
    let node = gio::DBusNodeInfo::for_xml(XML).ok()?;
    let acquired = move |conn: gio::DBusConnection, _: &str| {
        for name in ["org.mpris.MediaPlayer2", PLAYER] {
            let Some(info) = node.lookup_interface(name) else { continue };
            let (w, s) = (weak.clone(), snap.clone());
            let _ = conn
                .register_object(PATH, &info)
                .method_call(move |_, _, _, iface, method, _, invocation| {
                    if iface == Some(PLAYER)
                        && let Some(ui) = w.upgrade()
                    {
                        match method {
                            "PlayPause" => music::toggle(&ui),
                            "Play" if s.borrow().status != "Playing" => music::toggle(&ui),
                            "Pause" if s.borrow().status == "Playing" => music::toggle(&ui),
                            "Next" => music::next(&ui),
                            "Previous" => music::prev(&ui),
                            "Stop" => music::stop(&ui),
                            _ => {}
                        }
                    }
                    invocation.return_value(None);
                })
                .property({
                    let s = snap.clone();
                    move |_, _, _, iface, prop| get(iface, prop, &s.borrow())
                })
                .build();
        }
        *conn_cell.borrow_mut() = Some(conn);
    };
    Some(gio::bus_own_name(
        gio::BusType::Session,
        NAME,
        gio::BusNameOwnerFlags::NONE,
        acquired,
        |_, _| {},
        |_, _| {},
    ))
}

/// Đồng bộ MPRIS với trạng thái nhạc: giữ tên khi đang phát/tạm dừng, nhả khi dừng; phát PropertiesChanged khi đổi.
pub(crate) fn sync(m: &mut Music) {
    let now = snapshot(m);
    if m.active() && m.mpris.is_none() {
        let Some(weak) = m.ui.clone() else { return };
        let (snap, conn) = (Rc::new(RefCell::new(now.clone())), Rc::default());
        let owner = start(weak, snap.clone(), Rc::clone(&conn));
        m.mpris = Some(Mpris { owner, conn, snap });
        return;
    }
    if !m.active() {
        if let Some(mp) = m.mpris.take()
            && let Some(o) = mp.owner
        {
            gio::bus_unown_name(o);
        }
        return;
    }
    let Some(mp) = &m.mpris else { return };
    let old = mp.snap.replace(now.clone());
    if old == now {
        return;
    }
    if let Some(conn) = mp.conn.borrow().as_ref() {
        let mut changed: HashMap<String, glib::Variant> = HashMap::new();
        changed.insert("PlaybackStatus".into(), now.status.to_variant());
        changed.insert("Metadata".into(), metadata(&now));
        changed.insert("Volume".into(), now.volume.to_variant());
        let _ = conn.emit_signal(
            None,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            Some(&(PLAYER, changed, Vec::<String>::new()).to_variant()),
        );
    }
}
