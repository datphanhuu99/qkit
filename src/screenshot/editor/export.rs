use qkit::tr;
use super::*;

fn area(rect: gdk::Rectangle) -> i64 {
    i64::from(rect.width()) * i64::from(rect.height())
}

impl Stroke {
    // Bound all painted pixels, including interior pen points, round caps
    // and the arrowhead. Gesture positions are snapped to whole pixels.
    fn damage(&self) -> gdk::Rectangle {
        let (mut left, mut top) = self.points[0];
        let (mut right, mut bottom) = (left, top);
        for &(x, y) in &self.points[1..] {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
        let pad = match self.tool {
            Tool::Arrow => ARROW_HEAD + LINE_WIDTH / 2.,
            Tool::Pen | Tool::Box => LINE_WIDTH / 2.,
            _ => 0.,
        };
        gdk::Rectangle::new(
            (left - pad) as i32,
            (top - pad) as i32,
            (right - left + 2. * pad) as i32,
            (bottom - top + 2. * pad) as i32,
        )
    }
}

impl Editor {
    pub(super) fn export_task(
        &self,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<Pixbuf, String>>>> {
        let (x, y, w, h) = self.crop();
        let crop = gdk::Rectangle::new(x as i32, y as i32, w as i32, h as i32);
        // Collect only the strokes intersecting this crop, in paint order.
        let mut damage: Option<gdk::Rectangle> = None;
        let strokes: Vec<_> = self
            .history
            .iter()
            .chain(&self.draft)
            .filter(|s| s.tool != Tool::Crop)
            .filter_map(|s| {
                let rect = crop.intersect(&s.damage())?;
                damage = Some(damage.map_or(rect, |d| d.union(&rect)));
                Some(s)
            })
            .collect();
        // Below a megapixel the worker's snapshot can cost more than rendering.
        if damage.is_none_or(|rect| area(rect) < 1_000_000) {
            let result = export_region(&self.image, crop, damage, strokes.into_iter())
                .map_err(|e| e.to_string());
            return Box::pin(std::future::ready(result));
        }

        let pixels = Pixels::snapshot(&self.image);
        let strokes: Vec<_> = strokes.into_iter().cloned().collect();
        Box::pin(async move {
            gio::spawn_blocking(move || {
                export_region(&pixels.pixbuf(), crop, damage, strokes.iter())
                    .map(|image| Pixels::snapshot(&image))
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|_| tr!("Screenshot rendering failed"))?
            .map(|pixels| pixels.pixbuf())
        })
    }

    #[cfg(test)]
    pub(super) fn export(&self) -> Result<Pixbuf, String> {
        glib::MainContext::new().block_on(self.export_task())
    }
}

fn export_region<'a>(
    image: &Pixbuf,
    crop: gdk::Rectangle,
    damage: Option<gdk::Rectangle>,
    strokes: impl Iterator<Item = &'a Stroke> + Clone,
) -> Result<Pixbuf, Box<dyn std::error::Error>> {
    let (x, y, w, h) = (crop.x(), crop.y(), crop.width(), crop.height());
    if w == 0 || h == 0 {
        return Err(tr!("Select a non-empty area").into());
    }
    if let Some(rect) = damage {
        // A large patch would cost more to copy than rendering the whole crop.
        if area(rect) * 2 >= area(crop) {
            return render(image, crop, strokes);
        }
    } else if (w, h) == (image.width(), image.height()) {
        return Ok(image.clone());
    }
    // Keep the rest of the screenshot out of the clipboard's backing storage.
    let result = Pixbuf::new(
        image.colorspace(),
        image.has_alpha() || damage.is_some(),
        8,
        w,
        h,
    )
    .ok_or(tr!("Could not allocate screenshot"))?;
    image.copy_area(x, y, w, h, &result, 0, 0);
    if let Some(rect) = damage {
        let patch = render(image, rect, strokes)?;
        patch.copy_area(
            0,
            0,
            rect.width(),
            rect.height(),
            &result,
            rect.x() - x,
            rect.y() - y,
        );
    }
    Ok(result)
}

fn render<'a>(
    image: &Pixbuf,
    rect: gdk::Rectangle,
    strokes: impl Iterator<Item = &'a Stroke> + Clone,
) -> Result<Pixbuf, Box<dyn std::error::Error>> {
    let (w, h) = (rect.width(), rect.height());
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?;
    let cr = cairo::Context::new(&surface)?;
    let crop = if (w, h) == (image.width(), image.height()) {
        image.clone()
    } else {
        image.new_subpixbuf(rect.x(), rect.y(), w, h)
    };
    cr.set_source_pixbuf(&crop, 0., 0.);
    cr.paint()?;
    cr.translate(-f64::from(rect.x()), -f64::from(rect.y()));
    // Blurs sample the screenshot beneath the ink so covers remain opaque.
    for stroke in strokes.clone().filter(|s| s.tool == Tool::Blur) {
        stroke.paint(&cr, image)?;
    }
    for stroke in strokes.filter(|s| s.tool != Tool::Blur) {
        stroke.paint(&cr, image)?;
    }
    drop(cr);
    // Opaque pixels need only a channel reorder. Hand the same allocation
    // to Pixbuf and leave unpremultiplication of translucent pixels to GDK.
    let stride = surface.stride();
    let mut data = surface.take_data()?;
    let opaque = !image.has_alpha()
        || data
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| u32::from_ne_bytes(*p) >> 24 == 255);
    if !opaque {
        return gdk::pixbuf_get_from_surface(&data.into_inner(), 0, 0, w, h)
            .ok_or(tr!("Could not render screenshot").into());
    }
    for pixel in data.as_chunks_mut::<4>().0 {
        let [a, r, g, b] = u32::from_ne_bytes(*pixel).to_be_bytes();
        *pixel = [r, g, b, a];
    }
    Ok(Pixels {
        bytes: glib::Bytes::from_owned(data),
        width: w,
        height: h,
        stride,
        alpha: true,
    }
    .pixbuf())
}

pub(super) async fn save_png(image: &Pixbuf, file: &gio::File) -> Result<(), glib::Error> {
    // Finish encoding before replacing an existing file.
    let stream = gio::MemoryOutputStream::new_resizable();
    image.save_to_streamv_future(&stream, "png", &[]).await?;
    stream.close(gio::Cancellable::NONE)?;
    file.replace_contents_future(
        stream.steal_as_bytes(),
        None,
        false,
        gio::FileCreateFlags::NONE,
    )
    .await
    .map_err(|(_, error)| error)?;
    Ok(())
}
