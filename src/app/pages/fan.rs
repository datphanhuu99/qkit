//! Trang Quạt: profile dạng thẻ (bấm 1 lần là áp dụng), trình sửa đường cong kéo điểm, Cooler Boost.
use qkit::tr;
use super::{PageUi, scrolled};
use crate::app::{
    Shared, Ui, actions,
    widgets::{column, label, page_shell},
};
use gtk::{cairo, glib, prelude::*};
use qkit::{
    fan::{self, Store},
    hw::ec::{self, ADVANCED, CURVE_TEMPS},
};
use std::{cell::RefCell, f64::consts::PI, rc::Rc};

// Màu vẽ = token tối (tokens.json base.dark) + primary QKit; giống theme.css.
const GRID: (f64, f64, f64) = (0.227, 0.255, 0.290);
const TEXT: (f64, f64, f64) = (0.639, 0.675, 0.722);
const CPU: (f64, f64, f64) = (0.659, 0.722, 1.0);
const GPU: (f64, f64, f64) = (0.561, 0.827, 0.690);
const HOT: (f64, f64, f64) = (0.910, 0.761, 0.478);

const LEFT: f64 = 40.;
const TOP: f64 = 12.;
const BOTTOM: f64 = 28.;
const RIGHT: f64 = 16.;
/// Nhiệt độ của điểm đầu tiên ("<40") dùng để đặt vạch nhiệt hiện tại.
const AXIS: [f64; 7] = [30., 40., 50., 60., 70., 80., 90.];

#[derive(Default)]
struct Editor {
    name: Option<String>,
    mode: u8,
    cpu: [u8; 7],
    gpu: [u8; 7],
    dirty: bool,
    temps: (u8, u8),
    drag: Option<(bool, usize, f64)>,
    blocked: bool,
}
impl Editor {
    fn load(&mut self, name: Option<&str>, v: &[u8]) {
        if v.len() == 15 {
            self.name = name.map(String::from);
            self.mode = v[0];
            self.cpu.copy_from_slice(&v[1..8]);
            self.gpu.copy_from_slice(&v[8..15]);
            self.dirty = false;
        }
    }
    fn values(&self) -> Vec<u8> {
        let mut v = vec![if self.dirty { ADVANCED } else { self.mode }];
        v.extend(self.cpu);
        v.extend(self.gpu);
        v
    }
}
type Ed = Rc<RefCell<Editor>>;
/// Danh sách profile + profile đang dùng đã vẽ thành thẻ (để biết khi nào cần vẽ lại).
type Rendered = (Store, Option<String>);

fn geometry(w: i32, h: i32) -> (f64, f64) {
    (f64::from(w) - LEFT - RIGHT, f64::from(h) - TOP - BOTTOM)
}
fn point_xy(i: usize, v: u8, pw: f64, ph: f64) -> (f64, f64) {
    (
        LEFT + pw * i as f64 / 6.,
        TOP + ph * (1. - f64::from(v) / 100.),
    )
}

fn draw(cr: &cairo::Context, w: i32, h: i32, ed: &Editor) {
    let (pw, ph) = geometry(w, h);
    cr.set_font_size(11.);
    cr.set_line_width(1.);
    for pct in [0u8, 25, 50, 75, 100] {
        let y = TOP + ph * (1. - f64::from(pct) / 100.);
        cr.set_source_rgb(GRID.0, GRID.1, GRID.2);
        cr.move_to(LEFT, y);
        cr.line_to(LEFT + pw, y);
        let _ = cr.stroke();
        cr.set_source_rgb(TEXT.0, TEXT.1, TEXT.2);
        cr.move_to(6., y + 4.);
        let _ = cr.show_text(&format!("{pct}%"));
    }
    for (i, t) in CURVE_TEMPS.iter().enumerate() {
        let (x, _) = point_xy(i, 0, pw, ph);
        cr.set_source_rgb(TEXT.0, TEXT.1, TEXT.2);
        cr.move_to(x - 12., f64::from(h) - 8.);
        let _ = cr.show_text(&if i == 0 { "<40°".into() } else { format!("{t}°") });
    }
    // Vạch nhiệt hiện tại (CPU/GPU).
    for (t, color) in [(ed.temps.0, CPU), (ed.temps.1, GPU)] {
        if t == 0 {
            continue;
        }
        let pos = ((f64::from(t) - AXIS[0]) / (AXIS[6] - AXIS[0])).clamp(0., 1.);
        let x = LEFT + pw * pos;
        cr.set_source_rgba(color.0, color.1, color.2, 0.55);
        cr.set_dash(&[4., 4.], 0.);
        cr.move_to(x, TOP);
        cr.line_to(x, TOP + ph);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.);
    }
    for (curve, color) in [(&ed.cpu, CPU), (&ed.gpu, GPU)] {
        cr.set_source_rgb(color.0, color.1, color.2);
        cr.set_line_width(2.);
        for (i, v) in curve.iter().enumerate() {
            let (x, y) = point_xy(i, *v, pw, ph);
            if i == 0 {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        let _ = cr.stroke();
        for (i, v) in curve.iter().enumerate() {
            let (x, y) = point_xy(i, *v, pw, ph);
            cr.arc(x, y, 6., 0., 2. * PI);
            let _ = cr.fill();
        }
    }
    cr.set_font_size(11.);
    for (i, (text, color)) in [("CPU", CPU), ("GPU", GPU), (tr!("dashed line = current temperature"), TEXT)]
        .into_iter()
        .enumerate()
    {
        let x = LEFT + 8. + 70. * i as f64;
        cr.set_source_rgb(color.0, color.1, color.2);
        if i < 2 {
            cr.arc(x, TOP + 6., 4., 0., 2. * PI);
            let _ = cr.fill();
            cr.move_to(x + 9., TOP + 10.);
        } else {
            cr.move_to(x, TOP + 10.);
        }
        let _ = cr.show_text(text);
    }
    if ed.blocked {
        cr.set_source_rgb(HOT.0, HOT.1, HOT.2);
        cr.move_to(LEFT + 8., TOP + ph - 8.);
        let _ = cr.show_text(tr!("Blocked: the fan must not be low when hot, and the curve must rise"));
    }
}

fn pick(ed: &Editor, x: f64, y: f64, w: i32, h: i32) -> Option<(bool, usize)> {
    let (pw, ph) = geometry(w, h);
    let mut best: Option<(f64, bool, usize)> = None;
    for (is_cpu, curve) in [(true, &ed.cpu), (false, &ed.gpu)] {
        for (i, v) in curve.iter().enumerate() {
            let (px, py) = point_xy(i, *v, pw, ph);
            let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
            if d < 18. && best.is_none_or(|b| d < b.0) {
                best = Some((d, is_cpu, i));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

fn editor_area(ed: &Ed) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_height(260)
        .hexpand(true)
        .build();
    let e = ed.clone();
    area.set_draw_func(move |_, cr, w, h| draw(cr, w, h, &e.borrow()));
    let drag = gtk::GestureDrag::new();
    let (e, a) = (ed.clone(), area.clone());
    drag.connect_drag_begin(move |_, x, y| {
        let mut ed = e.borrow_mut();
        ed.drag = pick(&ed, x, y, a.width(), a.height()).map(|(c, i)| (c, i, y));
        ed.blocked = false;
    });
    let (e, a) = (ed.clone(), area.clone());
    drag.connect_drag_update(move |_, _, dy| {
        let mut ed = e.borrow_mut();
        let Some((is_cpu, i, y0)) = ed.drag else {
            return;
        };
        let (_, ph) = geometry(a.width(), a.height());
        let raw = 100. * (1. - (y0 + dy - TOP) / ph);
        let curve = if is_cpu { ed.cpu } else { ed.gpu };
        let v = ec::clamp_point(&curve, i, raw.round() as i32);
        let wanted = ((raw / 5.).round() * 5.).clamp(0., 100.) as u8;
        ed.blocked = v != wanted;
        let target = if is_cpu { &mut ed.cpu } else { &mut ed.gpu };
        if target[i] != v {
            target[i] = v;
            ed.dirty = true;
        }
        drop(ed);
        a.queue_draw();
    });
    let (e, a) = (ed.clone(), area.clone());
    drag.connect_drag_end(move |_, _, _| {
        e.borrow_mut().drag = None;
        a.queue_draw();
    });
    area.add_controller(drag);
    area
}

/// Hộp thoại nhập tên nhỏ.
fn ask_name(parent: &gtk::Window, title: &str, initial: &str, ok: impl Fn(String) + 'static) {
    let w = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .resizable(false)
        .build();
    w.add_css_class("qk-win");
    let body = column(12);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_top(20);
    body.set_margin_bottom(20);
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    entry.set_width_chars(28);
    entry.set_max_length(24);
    body.append(&entry);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(tr!("Cancel"));
    let go = gtk::Button::with_label(tr!("Save"));
    go.add_css_class("suggested-action");
    row.append(&cancel);
    row.append(&go);
    body.append(&row);
    w.set_child(Some(&body));
    crate::app::widgets::release_focus_on_outside_click(&w);
    let ok = Rc::new(ok);
    let submit = {
        let (w, entry) = (w.clone(), entry.clone());
        move || {
            ok(entry.text().to_string());
            w.close();
        }
    };
    let s = submit.clone();
    go.connect_clicked(move |_| s());
    entry.connect_activate(move |_| submit());
    let w2 = w.clone();
    cancel.connect_clicked(move |_| w2.close());
    w.present();
}

fn small_button(text: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.set_valign(gtk::Align::Center);
    b
}

pub(super) fn build(ui: &Shared) -> PageUi {
    let page = page_shell(
        tr!("Fan"),
        tr!("Click a card to apply it now. Drag the points on the graph to edit the curve, then Apply or Save to profile."),
    );
    let ed: Ed = Rc::default();
    // Nạp đường cong ban đầu ở lần cập nhật đầu (lúc build `Ui` đang bị mượn).
    let loaded = Rc::new(std::cell::Cell::new(false));

    // Hàng trên: Cooler Boost + trạng thái
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let cooler = gtk::Button::with_label("Cooler Boost: …");
    let status = label("", "qk-dim");
    status.set_hexpand(true);
    status.set_halign(gtk::Align::Start);
    top.append(&cooler);
    top.append(&status);
    page.append(&top);
    {
        let weak = Rc::downgrade(ui);
        cooler.connect_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                let on = ui.borrow().ec.as_ref().and_then(|e| e.as_ref().ok()).is_some_and(|e| e.cooler);
                actions::set_cooler(&ui, !on);
            }
        });
    }

    // Thẻ profile
    let cards = gtk::FlowBox::new();
    cards.set_selection_mode(gtk::SelectionMode::None);
    cards.set_max_children_per_line(4);
    cards.set_min_children_per_line(2);
    cards.set_column_spacing(10);
    cards.set_row_spacing(10);
    cards.set_homogeneous(true);
    page.append(&label("PROFILE", "qk-tile-title"));
    if let Some(l) = page.last_child() {
        l.set_halign(gtk::Align::Start);
    }
    page.append(&cards);

    let msg = label("", "qk-dim");
    msg.set_halign(gtk::Align::Start);
    msg.set_wrap(true);

    // Đồ thị
    let graph = column(8);
    graph.add_css_class("qk-card");
    let area = editor_area(&ed);
    graph.append(&area);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let apply = small_button(tr!("Apply"));
    apply.add_css_class("suggested-action");
    let save = small_button(tr!("Save to profile"));
    let undo = small_button(tr!("Undo"));
    let reset = small_button(tr!("Restore defaults"));
    for b in [&apply, &save, &undo, &reset] {
        row.append(b);
    }
    graph.append(&row);
    page.append(&graph);

    // Quản lý profile
    let manage = gtk::FlowBox::new();
    manage.set_selection_mode(gtk::SelectionMode::None);
    manage.set_column_spacing(8);
    manage.set_row_spacing(8);
    manage.set_homogeneous(false);
    manage.set_max_children_per_line(6);
    manage.set_hexpand(true);
    let new = small_button(tr!("New profile"));
    let dup = small_button(tr!("Duplicate"));
    let rename = small_button(tr!("Rename"));
    let delete = small_button(tr!("Delete"));
    let snap = small_button(tr!("Save current EC state"));
    let import = small_button(tr!("Import from Dragon Center"));
    for b in [&new, &dup, &rename, &delete, &snap, &import] {
        manage.insert(b, -1);
    }
    page.append(&manage);
    page.append(&msg);

    // --- Hành động ---
    let weak = Rc::downgrade(ui);
    let refresh = {
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                glib::idle_add_local_once(move || crate::app::monitor_tick(&ui));
            }
        }
    };
    let set_msg = {
        let msg = msg.clone();
        move |t: &str| msg.set_label(t)
    };
    // Áp dụng đường cong đang sửa
    {
        let (ed, weak, set_msg) = (ed.clone(), weak.clone(), set_msg.clone());
        apply.connect_clicked(move |_| {
            let (v, name) = {
                let e = ed.borrow();
                (e.values(), e.name.clone())
            };
            if let Err(e) = ec::validate(&v) {
                set_msg(&e);
            } else if let Some(ui) = weak.upgrade() {
                set_msg("");
                // Đã sửa tay: không còn trùng profile gốc nên không đánh dấu profile đang dùng.
                let dirty = ed.borrow().dirty;
                actions::apply_curve(&ui, if dirty { None } else { name }, v);
            }
        });
    }
    // Lưu vào profile
    {
        let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
        save.connect_clicked(move |_| {
            let (v, name) = {
                let e = ed.borrow();
                (e.values(), e.name.clone())
            };
            let (Some(name), Some(ui)) = (name, weak.upgrade()) else {
                set_msg(tr!("Select a profile first, or use \"New profile\"."));
                return;
            };
            let r = ui.borrow_mut().fans.update(&name, v.clone());
            match r {
                Ok(()) => {
                    ui.borrow().fans.save();
                    ed.borrow_mut().load(Some(&name), &v);
                    ed.borrow_mut().dirty = false;
                    set_msg(&tr!("Saved to \"{}\".", name));
                    refresh();
                }
                Err(e) => set_msg(&e),
            }
        });
    }
    // Hoàn tác về giá trị đã lưu của profile
    {
        let (ed, weak, area) = (ed.clone(), weak.clone(), area.clone());
        undo.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let name = ed.borrow().name.clone();
            let v = name.as_deref().and_then(|n| ui.borrow().fans.get(n).map(|p| p.ec_values.clone()));
            if let Some(v) = v {
                ed.borrow_mut().load(name.as_deref(), &v);
                area.queue_draw();
            }
        });
    }
    // Khôi phục mặc định: giá trị gốc của profile dựng sẵn cùng tên, không có thì Balanced gốc
    {
        let (ed, area) = (ed.clone(), area.clone());
        reset.connect_clicked(move |_| {
            let name = ed.borrow().name.clone();
            let v = name
                .as_deref()
                .and_then(fan::factory)
                .or_else(|| fan::factory("Balanced"));
            if let Some(v) = v {
                ed.borrow_mut().load(name.as_deref(), &v);
                ed.borrow_mut().dirty = true;
                area.queue_draw();
            }
        });
    }
    let parent = move |w: &gtk::Widget| w.root().and_then(|r| r.downcast::<gtk::Window>().ok());
    // Tạo mới từ đường cong đang sửa
    {
        let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
        new.connect_clicked(move |b| {
            let Some(w) = parent(b.upcast_ref()) else { return };
            let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
            ask_name(&w, tr!("New profile name"), tr!("Untitled profile"), move |name| {
                let Some(ui) = weak.upgrade() else { return };
                let v = ed.borrow().values();
                let r = ui.borrow_mut().fans.add(&name, v.clone());
                match r {
                    Ok(n) => {
                        ui.borrow().fans.save();
                        ed.borrow_mut().load(Some(&n), &v);
                        set_msg(&tr!("Created \"{}\".", n));
                        refresh();
                    }
                    Err(e) => set_msg(&e),
                }
            });
        });
    }
    {
        let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
        dup.connect_clicked(move |_| {
            let (Some(name), Some(ui)) = (ed.borrow().name.clone(), weak.upgrade()) else { return };
            let r = ui.borrow_mut().fans.duplicate(&name);
            match r {
                Ok(n) => {
                    ui.borrow().fans.save();
                    set_msg(&tr!("Duplicated as \"{}\".", n));
                    refresh();
                }
                Err(e) => set_msg(&e),
            }
        });
    }
    {
        let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
        rename.connect_clicked(move |b| {
            let (Some(w), Some(old)) = (parent(b.upcast_ref()), ed.borrow().name.clone()) else { return };
            let (ed, weak, set_msg, refresh, old2) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone(), old.clone());
            ask_name(&w, tr!("Rename profile"), &old, move |new| {
                let Some(ui) = weak.upgrade() else { return };
                let r = ui.borrow_mut().fans.rename(&old2, &new);
                match r {
                    Ok(()) => {
                        ui.borrow().fans.save();
                        ed.borrow_mut().name = Some(new.trim().to_string());
                        refresh();
                    }
                    Err(e) => set_msg(&e),
                }
            });
        });
    }
    // Xoá: bấm hai lần trong 3 giây
    {
        let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
        let armed = Rc::new(std::cell::Cell::new(false));
        delete.connect_clicked(move |b| {
            let (Some(name), Some(ui)) = (ed.borrow().name.clone(), weak.upgrade()) else { return };
            if !armed.get() {
                armed.set(true);
                b.set_label(tr!("Click again to delete"));
                let (armed, b) = (armed.clone(), b.clone());
                glib::timeout_add_seconds_local_once(3, move || {
                    armed.set(false);
                    b.set_label(tr!("Delete"));
                });
                return;
            }
            armed.set(false);
            b.set_label(tr!("Delete"));
            let r = ui.borrow_mut().fans.delete(&name);
            match r {
                Ok(()) => {
                    let next = ui.borrow().fans.profiles.first().cloned();
                    ui.borrow().fans.save();
                    if let Some(p) = next {
                        ed.borrow_mut().load(Some(&p.name), &p.ec_values);
                    }
                    set_msg(&tr!("Deleted \"{}\".", name));
                    refresh();
                }
                Err(e) => set_msg(&e),
            }
        });
    }
    // Lưu trạng thái EC hiện tại thành profile
    {
        let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
        snap.connect_clicked(move |b| {
            let Some(w) = parent(b.upcast_ref()) else { return };
            let Some(ui) = weak.upgrade() else { return };
            let current = ui.borrow().ec.as_ref().and_then(|e| e.as_ref().ok()).map(|e| {
                let mut v = vec![e.mode];
                v.extend(&e.cpu_curve);
                v.extend(&e.gpu_curve);
                v
            });
            let Some(v) = current.filter(|v| v.len() == 15) else {
                set_msg(tr!("Cannot read the EC yet (the helper is needed)."));
                return;
            };
            let initial = ui.borrow().fans.unique_name(tr!("Current EC"));
            let (ed, weak, set_msg, refresh) = (ed.clone(), weak.clone(), set_msg.clone(), refresh.clone());
            ask_name(&w, tr!("Save EC state as a profile"), &initial, move |name| {
                let Some(ui) = weak.upgrade() else { return };
                let r = ui.borrow_mut().fans.add(&name, v.clone());
                match r {
                    Ok(n) => {
                        ui.borrow().fans.save();
                        ed.borrow_mut().load(Some(&n), &v);
                        set_msg(&tr!("Saved \"{}\" from the current EC state.", n));
                        refresh();
                    }
                    Err(e) => set_msg(&e),
                }
            });
        });
    }
    // Nhập Dragon Center
    {
        let (weak, set_msg, refresh) = (weak.clone(), set_msg.clone(), refresh.clone());
        import.connect_clicked(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(path) = dirs::home_dir().map(|h| h.join(fan::DRAGON_PROFILES)) else { return };
            if !path.exists() {
                set_msg(&tr!("Not found: {}", path.display()));
                return;
            }
            let (n, skipped) = ui.borrow_mut().fans.import_dragon(&path);
            ui.borrow().fans.save();
            let mut t = tr!("Imported {} profile(s).", n);
            if !skipped.is_empty() {
                t.push_str(&tr!(" Skipped (unsafe/invalid): {}", skipped.join("; ")));
            }
            set_msg(&t);
            refresh();
        });
    }

    // --- Cập nhật định kỳ ---
    let rendered: Rc<RefCell<Option<Rendered>>> = Rc::default();
    let weak_ui = Rc::downgrade(ui);
    let update = {
        let (ed, area, cards, cooler, status) = (ed.clone(), area.clone(), cards.clone(), cooler.clone(), status.clone());
        move |u: &Ui| {
            if !loaded.replace(true) {
                let first = u
                    .active_profile()
                    .as_deref()
                    .and_then(|n| u.fans.get(n))
                    .or_else(|| u.fans.get("Balanced"))
                    .or(u.fans.profiles.first());
                if let Some(p) = first {
                    ed.borrow_mut().load(Some(&p.name), &p.ec_values);
                }
            }
            // Vạch nhiệt hiện tại + trạng thái EC
            match &u.ec {
                Some(Ok(e)) => {
                    ed.borrow_mut().temps = (e.cpu_temp, e.gpu_temp);
                    cooler.set_label(if e.cooler { tr!("Cooler Boost: ON") } else { tr!("Cooler Boost: off") });
                    status.set_label(&format!(
                        "{} · CPU {}° {} v/p · GPU {}° {} v/p",
                        fan::mode_name(e.mode),
                        e.cpu_temp,
                        e.cpu_rpm,
                        e.gpu_temp,
                        e.gpu_rpm
                    ));
                }
                _ => {
                    ed.borrow_mut().temps = (0, 0);
                    cooler.set_label(tr!("Cooler Boost: helper needed"));
                    status.set_label(tr!("Cannot read the fans yet (install the helper)."));
                }
            }
            area.queue_draw();
            // Vẽ lại thẻ khi danh sách/profile đang dùng đổi
            let active = u.active_profile();
            let key = (u.fans.clone(), active.clone());
            if rendered.borrow().as_ref() != Some(&key) {
                *rendered.borrow_mut() = Some(key);
                while let Some(c) = cards.first_child() {
                    cards.remove(&c);
                }
                for p in &u.fans.profiles {
                    let b = gtk::Button::new();
                    b.add_css_class("qk-choice");
                    if active.as_deref() == Some(&p.name) {
                        b.add_css_class("selected");
                    }
                    let body = column(2);
                    let t = label(&p.name, "qk-choice-title");
                    let d = label(fan::mode_name(p.ec_values[0]), "qk-dim");
                    for l in [&t, &d] {
                        l.set_halign(gtk::Align::Start);
                        l.set_xalign(0.);
                    }
                    body.append(&t);
                    body.append(&d);
                    b.set_child(Some(&body));
                    let (weak, ed, area) = (weak_ui.clone(), ed.clone(), area.clone());
                    let (name, values) = (p.name.clone(), p.ec_values.clone());
                    b.connect_clicked(move |_| {
                        ed.borrow_mut().load(Some(&name), &values);
                        area.queue_draw();
                        if let Some(ui) = weak.upgrade() {
                            actions::apply_curve(&ui, Some(name.clone()), values.clone());
                        }
                    });
                    cards.append(&b);
                }
            }
        }
    };
    PageUi {
        root: scrolled(&page),
        update: Some(Box::new(update)),
        panel: None,
    }
}
