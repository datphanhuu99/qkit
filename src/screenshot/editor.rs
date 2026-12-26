use qkit::tr;
mod export;
mod preview;

use crate::app::widgets::{column, margins};
use export::save_png;
use gtk::{cairo, gdk, gdk_pixbuf::Pixbuf, gio, glib, prelude::*};
use preview::Overlay;
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
};

type Point = (f64, f64);

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Crop,
    Pen,
    Arrow,
    Box,
    Cover,
    Blur,
}

impl Tool {
    fn icon(self, color: &gtk::ColorButton) -> gtk::DrawingArea {
        let icon = gtk::DrawingArea::builder()
            .content_width(20)
            .content_height(20)
            .build();
        if matches!(self, Self::Box | Self::Cover) {
            let target = icon.downgrade();
            color.connect_rgba_notify(move |_| {
                if let Some(icon) = target.upgrade() {
                    icon.queue_draw();
                }
            });
        }
        let color = color.clone();
        icon.set_draw_func(move |widget, cr, width, height| {
            cr.translate((width - 20) as f64 / 2., (height - 20) as f64 / 2.);
            cr.set_source_color(&widget.style_context().color());
            cr.set_line_width(1.8);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);
            match self {
                Self::Crop => {
                    cr.move_to(5., 1.);
                    cr.line_to(5., 15.);
                    cr.line_to(19., 15.);
                    cr.move_to(1., 5.);
                    cr.line_to(15., 5.);
                    cr.line_to(15., 19.);
                }
                Self::Pen => {
                    cr.move_to(2., 18.);
                    cr.line_to(3., 13.);
                    cr.line_to(14., 2.);
                    cr.line_to(18., 6.);
                    cr.line_to(7., 17.);
                    cr.close_path();
                    cr.move_to(11., 5.);
                    cr.line_to(15., 9.);
                }
                Self::Arrow => {
                    cr.move_to(3., 17.);
                    cr.line_to(17., 3.);
                    cr.move_to(7., 3.);
                    cr.line_to(17., 3.);
                    cr.line_to(17., 13.);
                }
                Self::Box | Self::Cover => {
                    // Keep a contrasting keyline around light and dark swatches.
                    cr.rectangle(2., 4., 16., 12.);
                    cr.set_line_width(3.5);
                    let _ = cr.stroke_preserve();
                    cr.set_line_width(2.);
                    let mut swatch = color.rgba();
                    if self == Self::Cover {
                        swatch.set_alpha(1.);
                        cr.set_source_color(&swatch);
                        let _ = cr.fill();
                        return;
                    }
                    cr.set_source_color(&swatch);
                }
                Self::Blur => {
                    for (column, radius) in [2., 1.5, 1., 0.65].into_iter().enumerate() {
                        for y in [5., 10., 15.] {
                            cr.new_sub_path();
                            cr.arc(
                                3. + column as f64 * 5.,
                                y,
                                radius,
                                0.,
                                std::f64::consts::TAU,
                            );
                        }
                    }
                    let _ = cr.fill();
                    return;
                }
            }
            let _ = cr.stroke();
        });
        icon
    }
}

// GTK Builder supports accessible labels on GTK 4.6, before the Rust
// bindings expose AccessibleExtManual.
fn toolbar_button<T: IsA<gtk::Button> + IsA<glib::Object>>(name: &str, tooltip: &str) -> T {
    let builder = gtk::Builder::from_string(&format!(
        r#"<interface><object class="{}" id="button">
            <accessibility><property name="label">{}</property></accessibility>
        </object></interface>"#,
        T::static_type().name(),
        glib::markup_escape_text(name)
    ));
    let button = builder.object::<T>("button").unwrap();
    button
        .upcast_ref::<gtk::Button>()
        .set_tooltip_text(Some(tooltip));
    button
}

fn action_button(icon: &str, name: &str, shortcut: &str) -> gtk::Button {
    let button: gtk::Button = toolbar_button(name, &format!("{name}  ({shortcut})"));
    button.set_icon_name(icon);
    button
}

const LINE_WIDTH: f64 = 4.;
const ARROW_HEAD: f64 = 20.;

// Pixbuf is thread-local. Share immutable pixels with a rendering worker
// and create a local Pixbuf view on the receiving thread.
#[derive(Clone)]
struct Pixels {
    bytes: glib::Bytes,
    width: i32,
    height: i32,
    stride: i32,
    alpha: bool,
}

impl Pixels {
    fn snapshot(image: &Pixbuf) -> Self {
        Self {
            bytes: image.read_pixel_bytes(),
            width: image.width(),
            height: image.height(),
            stride: image.rowstride(),
            alpha: image.has_alpha(),
        }
    }

    fn pixbuf(&self) -> Pixbuf {
        Pixbuf::from_bytes(
            &self.bytes,
            gtk::gdk_pixbuf::Colorspace::Rgb,
            self.alpha,
            8,
            self.width,
            self.height,
            self.stride,
        )
    }
}

#[derive(Clone)]
struct Stroke {
    tool: Tool,
    color: gdk::RGBA,
    points: Vec<Point>,
    blur: OnceCell<Option<Pixels>>,
}

impl Stroke {
    fn bounds(&self) -> (f64, f64, f64, f64) {
        let (x, y) = self.points[0];
        let (a, b) = *self.points.last().unwrap();
        (x.min(a), y.min(b), (x - a).abs(), (y - b).abs())
    }

    fn update(&mut self, point: Point) -> bool {
        // Keep the first segment even for a click so the pen can draw a dot.
        if self.points.len() > 1 {
            if self.points.last() == Some(&point) {
                return false;
            }
            if self.tool != Tool::Pen {
                self.points.truncate(1);
            }
        }
        self.points.push(point);
        // Several motion events can arrive before GTK draws a frame.
        self.blur.take();
        true
    }

    // Average the selected pixels into a small image. Only the selection
    // contributes to the blur, even when a crop intersects it.
    fn blur(&self, image: &Pixbuf) -> Option<Pixels> {
        let (x, y, w, h) = self.bounds();
        if w > 0. && h > 0. {
            image
                .new_subpixbuf(x as i32, y as i32, w as i32, h as i32)
                .scale_simple(
                    (w as i32 / 20).max(1),
                    (h as i32 / 20).max(1),
                    gtk::gdk_pixbuf::InterpType::Bilinear,
                )
                .as_ref()
                .map(Pixels::snapshot)
        } else {
            None
        }
    }

    fn paint(&self, cr: &cairo::Context, image: &Pixbuf) -> Result<(), cairo::Error> {
        let (x, y) = self.points[0];
        let (a, b) = *self.points.last().unwrap();
        cr.set_source_color(&self.color);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_width(LINE_WIDTH);
        match self.tool {
            Tool::Crop => return Ok(()),
            Tool::Pen => {
                cr.move_to(x, y);
                for &(px, py) in &self.points[1..] {
                    cr.line_to(px, py);
                }
            }
            Tool::Arrow => {
                cr.move_to(x, y);
                cr.line_to(a, b);
                let angle = (b - y).atan2(a - x);
                let size = ARROW_HEAD.min((a - x).hypot(b - y) * 0.5);
                for t in [angle - 0.5, angle + 0.5] {
                    cr.move_to(a, b);
                    cr.line_to(a - size * t.cos(), b - size * t.sin());
                }
            }
            Tool::Box => cr.rectangle(x, y, a - x, b - y),
            Tool::Blur => {
                let (x, y, w, h) = self.bounds();
                cr.save()?;
                cr.rectangle(x, y, w, h);
                cr.clip();
                if let Some(blur) = self.blur.get_or_init(|| self.blur(image)) {
                    let blur = blur.pixbuf();
                    cr.translate(x, y);
                    cr.scale(w / blur.width() as f64, h / blur.height() as f64);
                    cr.set_source_pixbuf(&blur, 0., 0.);
                    cr.source().set_filter(cairo::Filter::Bilinear);
                    cr.source().set_extend(cairo::Extend::Pad);
                } else {
                    // Never leave the original visible if scaling failed.
                    cr.set_source_rgb(0., 0., 0.);
                }
                cr.paint()?;
                return cr.restore();
            }
            Tool::Cover => {
                // A cover must stay opaque even if the swatch has transparency.
                let mut fill = self.color;
                fill.set_alpha(1.);
                cr.set_source_color(&fill);
                cr.rectangle(x, y, a - x, b - y);
                return cr.fill();
            }
        }
        cr.stroke()
    }
}

struct Editor {
    image: Pixbuf,
    background: Option<cairo::ImageSurface>,
    ink: Overlay,
    blurs: Overlay,
    tool: Tool,
    history: Vec<Stroke>,
    undone: Vec<Stroke>,
    draft: Option<Stroke>,
}

impl Editor {
    fn new(image: Pixbuf) -> Self {
        Self {
            image,
            background: None,
            ink: Overlay::default(),
            blurs: Overlay::default(),
            tool: Tool::Crop,
            history: vec![],
            undone: vec![],
            draft: None,
        }
    }

    fn commit(&mut self, stroke: Stroke) {
        self.history.push(stroke);
        self.undone.clear();
    }

    fn undo(&mut self) {
        if let Some(stroke) = self.history.pop() {
            self.ink.undo(
                self.history.len(),
                !matches!(stroke.tool, Tool::Crop | Tool::Blur),
            );
            self.blurs
                .undo(self.history.len(), stroke.tool == Tool::Blur);
            self.undone.push(stroke);
        }
    }

    fn redo(&mut self) {
        if let Some(stroke) = self.undone.pop() {
            self.history.push(stroke);
        }
    }

    fn fit(&self, width: i32, height: i32) -> (f64, f64, f64) {
        let (w, h) = (self.image.width() as f64, self.image.height() as f64);
        let s = (width as f64 / w).min(height as f64 / h);
        ((width as f64 - w * s) / 2., (height as f64 - h * s) / 2., s)
    }

    fn point(&self, area: &gtk::DrawingArea, x: f64, y: f64) -> Point {
        let (left, top, s) = self.fit(area.width(), area.height());
        (
            ((x - left) / s)
                .round()
                .clamp(0., self.image.width() as f64),
            ((y - top) / s)
                .round()
                .clamp(0., self.image.height() as f64),
        )
    }

    fn dimensions(&self) -> String {
        let (_, _, w, h) = self.crop();
        format!("{w} × {h} px")
    }

    fn crop(&self) -> (f64, f64, f64, f64) {
        self.history
            .iter()
            .chain(&self.draft)
            .rev()
            .find(|stroke| stroke.tool == Tool::Crop)
            .map(Stroke::bounds)
            .unwrap_or((
                0.,
                0.,
                self.image.width() as f64,
                self.image.height() as f64,
            ))
    }
}

pub fn open(app: &gtk::Application, image: Pixbuf) {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(tr!("Screenshot"))
        .default_width(1050)
        .default_height(720)
        .build();
    let layout = column(0);
    layout.add_css_class("app-content");
    layout.add_css_class("capture-editor");
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bar.add_css_class("capture-tools");
    margins(&bar, 10);
    layout.append(&bar);
    let area = gtk::DrawingArea::new();
    area.set_vexpand(true);
    area.set_cursor_from_name(Some("crosshair"));
    layout.append(&area);
    let status = gtk::Label::new(Some(
        tr!("Drag to crop  ·  Ctrl+Z Undo  ·  Ctrl+Y Redo  ·  Ctrl+C Copy  ·  Ctrl+S Save  ·  Esc Close"),
    ));
    margins(&status, 10);
    status.set_wrap(true);
    layout.append(&status);
    window.set_child(Some(&layout));

    let state = Rc::new(RefCell::new(Editor::new(image)));
    let color = gtk::ColorButton::with_rgba(&gdk::RGBA::new(1., 0.2, 0.15, 1.));
    let mut tools: Vec<gtk::ToggleButton> = Vec::new();
    for (name, tool, hint) in [
        (
            tr!("Crop"),
            Tool::Crop,
            tr!("Drag to select the area to copy or save"),
        ),
        (tr!("Pen"), Tool::Pen, tr!("Drag to draw freehand")),
        (
            tr!("Arrow"),
            Tool::Arrow,
            tr!("Drag toward the point you want to mark"),
        ),
        (tr!("Box"), Tool::Box, tr!("Drag to outline a rectangle")),
        (
            tr!("Cover"),
            Tool::Cover,
            tr!("Drag to cover an area with the selected color"),
        ),
        (
            tr!("Blur"),
            Tool::Blur,
            tr!("Drag to blur an area. Use Cover for secrets."),
        ),
    ] {
        let key = tools.len() + 1;
        let button: gtk::ToggleButton = toolbar_button(name, &format!("{name}  ({key})\n{hint}"));
        let face = gtk::Overlay::new();
        let icon = tool.icon(&color);
        icon.set_margin_end(4);
        icon.set_margin_bottom(4);
        face.set_child(Some(&icon));
        let shortcut = gtk::Label::new(Some(&key.to_string()));
        shortcut.add_css_class("tool-shortcut");
        shortcut.set_halign(gtk::Align::End);
        shortcut.set_valign(gtk::Align::End);
        shortcut.set_can_target(false);
        face.add_overlay(&shortcut);
        button.set_child(Some(&face));
        if let Some(first) = tools.first() {
            button.set_group(Some(first));
        } else {
            button.set_active(true);
        }
        let state = state.clone();
        let status = status.clone();
        button.connect_toggled(move |b| {
            if b.is_active() {
                state.borrow_mut().tool = tool;
                status.set_text(hint);
            }
        });
        bar.append(&button);
        tools.push(button);
    }
    bar.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    color.set_tooltip_text(Some(tr!("Choose a color for Pen, Arrow, Box, and Cover")));
    bar.append(&color);
    let undo = action_button("edit-undo-symbolic", tr!("Undo"), "Ctrl+Z");
    undo.set_sensitive(false);
    bar.append(&undo);
    let redo = action_button("edit-redo-symbolic", tr!("Redo"), tr!("Ctrl+Shift+Z or Ctrl+Y"));
    redo.set_sensitive(false);
    bar.append(&redo);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    bar.append(&spacer);
    let save = action_button("document-save-symbolic", tr!("Save PNG…"), "Ctrl+S");
    let copy = action_button("edit-copy-symbolic", tr!("Copy"), "Ctrl+C");
    copy.add_css_class("suggested-action");
    bar.append(&save);
    bar.append(&copy);

    // A pending copy or save can outlive the window. Drop the full-size
    // preview surfaces as soon as the canvas loses its native resources.
    let model = state.clone();
    area.connect_unrealize(move |_| model.borrow_mut().release_preview());
    let model = state.clone();
    area.set_draw_func(move |area, cr, w, h| {
        if let Err(error) = model.borrow_mut().preview(cr, w, h, area.scale_factor()) {
            eprintln!("{error}");
        }
    });
    let drag = gtk::GestureDrag::new();
    let model = state.clone();
    let canvas = area.downgrade();
    let origin = Rc::new(std::cell::Cell::new((0., 0.)));
    let start = origin.clone();
    drag.connect_drag_begin(move |_, x, y| {
        start.set((x, y));
        let Some(area) = canvas.upgrade() else { return };
        let mut e = model.borrow_mut();
        e.draft = Some(Stroke {
            tool: e.tool,
            color: color.rgba(),
            blur: OnceCell::new(),
            points: vec![e.point(&area, x, y)],
        });
    });
    let model = state.clone();
    let canvas = area.downgrade();
    let message = status.clone();
    let back = undo.clone();
    let forward = redo.clone();
    let update = Rc::new(move |dx: f64, dy: f64, done: bool| {
        let Some(area) = canvas.upgrade() else { return };
        let (x, y) = origin.get();
        let mut e = model.borrow_mut();
        let point = e.point(&area, x + dx, y + dy);
        let Some(mut stroke) = e.draft.take() else {
            return;
        };
        let changed = stroke.update(point);
        if !changed && !done {
            e.draft = Some(stroke);
            return;
        }
        let update_status = done || stroke.tool == Tool::Crop;
        if done {
            let (_, _, w, h) = stroke.bounds();
            if matches!(stroke.tool, Tool::Arrow | Tool::Pen) || (w > 0. && h > 0.) {
                e.commit(stroke);
                forward.set_sensitive(false);
                back.set_sensitive(true);
            }
        } else {
            e.draft = Some(stroke);
        }
        if update_status {
            let (_, _, w, h) = e.crop();
            message.set_text(&tr!(
                "{} × {} px  ·  Ctrl+Z Undo  ·  Ctrl+Y Redo  ·  Ctrl+C Copy  ·  Ctrl+S Save  ·  Esc Close",
                w,
                h
            ));
        }
        area.queue_draw();
    });
    let finish = update.clone();
    drag.connect_drag_update(move |_, x, y| update(x, y, false));
    drag.connect_drag_end(move |_, x, y| finish(x, y, true));
    area.add_controller(drag);
    for (button, other, is_redo) in [(&undo, &redo, false), (&redo, &undo, true)] {
        let model = state.clone();
        let message = status.clone();
        // The canvas drag callback already holds both buttons.
        let area = area.downgrade();
        let other = other.downgrade();
        button.connect_clicked(move |b| {
            let Some(area) = area.upgrade() else { return };
            let mut e = model.borrow_mut();
            if e.draft.is_some() {
                return;
            }
            if is_redo {
                e.redo();
            } else {
                e.undo();
            }
            b.set_sensitive(if is_redo {
                !e.undone.is_empty()
            } else {
                !e.history.is_empty()
            });
            if let Some(other) = other.upgrade() {
                other.set_sensitive(true);
            }
            message.set_text(&e.dimensions());
            area.queue_draw();
        });
    }
    let model = state.clone();
    let message = status.clone();
    copy.connect_clicked(move |button| {
        button.set_sensitive(false);
        let clipboard = button.clipboard();
        let button = button.downgrade();
        let message = message.clone();
        message.set_text(tr!("Copying…"));
        let export = model.borrow().export_task();
        let dimensions = model.borrow().dimensions();
        glib::spawn_future_local(async move {
            match export.await {
                Ok(image) => {
                    clipboard.set_texture(&gdk::Texture::for_pixbuf(&image));
                    if message.text() == tr!("Copying…") {
                        message.set_text(&dimensions);
                    }
                }
                Err(error) => message.set_text(&error),
            }
            if let Some(button) = button.upgrade() {
                button.set_sensitive(true);
            }
        });
    });
    let parent = window.downgrade();
    save.connect_clicked(move |button| {
        let Some(window) = parent.upgrade() else {
            return;
        };
        let chooser = gtk::FileChooserNative::new(
            Some(tr!("Save screenshot")),
            Some(&window),
            gtk::FileChooserAction::Save,
            Some(tr!("Save")),
            Some(tr!("Cancel")),
        );
        chooser.set_current_name("Screenshot.png");
        chooser.set_modal(true);
        let state = Rc::downgrade(&state);
        let status = status.clone();
        let button = button.downgrade();
        glib::spawn_future_local(async move {
            if chooser.run_future().await != gtk::ResponseType::Accept {
                return;
            }
            let Some(file) = chooser.file().filter(|f| f.is_native()) else {
                status.set_text(tr!("Choose a local file"));
                return;
            };
            let export = {
                let (Some(state), Some(button)) = (state.upgrade(), button.upgrade()) else {
                    return;
                };
                button.set_sensitive(false);
                status.set_text(tr!("Saving…"));
                state.borrow().export_task()
            };
            let result = match export.await {
                Ok(image) => save_png(&image, &file).await.map_err(|e| e.to_string()),
                Err(error) => Err(error),
            };
            let (Some(state), Some(button)) = (state.upgrade(), button.upgrade()) else {
                return;
            };
            button.set_sensitive(true);
            if let Err(error) = result {
                status.set_text(&error.to_string());
            } else if status.text() == tr!("Saving…") {
                status.set_text(&state.borrow().dimensions());
            }
        });
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let parent = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if key == gdk::Key::Escape {
            if let Some(window) = parent.upgrade() {
                window.close();
            }
        } else if mods.contains(gdk::ModifierType::CONTROL_MASK) {
            match key.to_lower() {
                gdk::Key::c if copy.is_sensitive() => copy.emit_clicked(),
                gdk::Key::s if save.is_sensitive() => save.emit_clicked(),
                gdk::Key::z if mods.contains(gdk::ModifierType::SHIFT_MASK) => {
                    if redo.is_sensitive() {
                        redo.emit_clicked();
                    }
                }
                gdk::Key::y if redo.is_sensitive() => redo.emit_clicked(),
                gdk::Key::z if undo.is_sensitive() => undo.emit_clicked(),
                _ => return glib::Propagation::Proceed,
            }
        } else if mods.is_empty()
            && let Some(digit @ 1..=6) = key.to_unicode().and_then(|c| c.to_digit(10))
            && let Some(button) = tools.get(digit as usize - 1)
        {
            button.set_active(true);
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    window.present();
}

#[cfg(test)]
mod perf;
#[cfg(test)]
mod tests;
