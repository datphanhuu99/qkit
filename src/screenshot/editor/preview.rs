use super::*;

// Transparent layers use viewport pixels. Keep blur under ink so even a
// new blur leaves existing covers opaque. Allocate each layer on first use.
#[derive(Default)]
pub(super) struct Overlay {
    surface: Option<cairo::ImageSurface>,
    painted: usize,
}

impl Overlay {
    fn update(
        &mut self,
        history: &[Stroke],
        image: &Pixbuf,
        blur: bool,
        background: &cairo::ImageSurface,
        (left, top, scale): (f64, f64, f64),
    ) -> Result<(), cairo::Error> {
        let mut strokes = history[self.painted..]
            .iter()
            .filter(|s| s.tool != Tool::Crop && (s.tool == Tool::Blur) == blur)
            .peekable();
        if strokes.peek().is_some() {
            if self.surface.is_none() {
                let layer = cairo::ImageSurface::create(
                    cairo::Format::ARgb32,
                    background.width(),
                    background.height(),
                )?;
                let (sx, sy) = background.device_scale();
                layer.set_device_scale(sx, sy);
                self.surface = Some(layer);
            }
            let cr = cairo::Context::new(self.surface.as_ref().unwrap())?;
            cr.translate(left, top);
            cr.scale(scale, scale);
            for stroke in strokes {
                stroke.paint(&cr, image)?;
            }
        }
        self.painted = history.len();
        Ok(())
    }

    fn paint(&self, cr: &cairo::Context) -> Result<(), cairo::Error> {
        if let Some(surface) = &self.surface {
            cr.set_source_surface(surface, 0., 0.)?;
            cr.paint()?;
        }
        Ok(())
    }

    pub(super) fn undo(&mut self, remaining: usize, changed: bool) {
        if self.painted > remaining {
            if changed {
                *self = Self::default();
            } else {
                self.painted = remaining;
            }
        }
    }
}

impl Editor {
    pub(super) fn release_preview(&mut self) {
        self.background = None;
        self.ink = Overlay::default();
        self.blurs = Overlay::default();
    }

    pub(super) fn preview(
        &mut self,
        cr: &cairo::Context,
        width: i32,
        height: i32,
        scale: i32,
    ) -> Result<(), cairo::Error> {
        let (left, top, s) = self.fit(width, height);
        let (pw, ph) = (width * scale, height * scale);
        let factor = f64::from(scale);
        if self.background.as_ref().is_none_or(|surface| {
            surface.width() != pw
                || surface.height() != ph
                || surface.device_scale() != (factor, factor)
        }) {
            self.release_preview();
            let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, pw, ph)?;
            surface.set_device_scale(factor, factor);
            let bg = cairo::Context::new(&surface)?;
            bg.translate(left, top);
            let w = self.image.width() as f64 * s;
            let h = self.image.height() as f64 * s;
            // Downsample before converting to Cairo on large screenshots.
            let scaled = if s * factor < 0.75 {
                self.image.scale_simple(
                    (w * factor).ceil() as i32,
                    (h * factor).ceil() as i32,
                    gtk::gdk_pixbuf::InterpType::Bilinear,
                )
            } else {
                None
            };
            let source = scaled.as_ref().unwrap_or(&self.image);
            bg.scale(w / source.width() as f64, h / source.height() as f64);
            bg.set_source_pixbuf(source, 0., 0.);
            bg.paint()?;
            self.background = Some(surface);
        }
        let background = self.background.as_ref().unwrap();
        self.blurs
            .update(&self.history, &self.image, true, background, (left, top, s))?;
        self.ink.update(
            &self.history,
            &self.image,
            false,
            background,
            (left, top, s),
        )?;

        cr.rectangle(
            left,
            top,
            self.image.width() as f64 * s,
            self.image.height() as f64 * s,
        );
        cr.clip();
        cr.set_source_surface(background, 0., 0.)?;
        cr.paint()?;
        self.blurs.paint(cr)?;
        if let Some(blur) = self.draft.as_ref().filter(|s| s.tool == Tool::Blur) {
            cr.save()?;
            cr.translate(left, top);
            cr.scale(s, s);
            blur.paint(cr, &self.image)?;
            cr.restore()?;
        }
        self.ink.paint(cr)?;
        cr.translate(left, top);
        cr.scale(s, s);
        if let Some(draft) = self.draft.as_ref().filter(|s| s.tool != Tool::Blur) {
            draft.paint(cr, &self.image)?;
        }
        let (x, y, w, h) = self.crop();
        cr.set_source_rgba(0., 0., 0., 0.6);
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        cr.rectangle(
            0.,
            0.,
            self.image.width() as f64,
            self.image.height() as f64,
        );
        cr.rectangle(x, y, w, h);
        cr.fill()?;
        cr.set_source_rgb(1., 1., 1.);
        // Keep the crop guide outside the exported pixels, including box edges.
        let guide = 1.5 / s;
        cr.set_line_width(guide);
        cr.rectangle(x - guide / 2., y - guide / 2., w + guide, h + guide);
        cr.stroke()
    }
}
