use gtk::cairo;
use std::f64::consts::FRAC_PI_2;

// Let the panel choose a native size instead of shrinking a large bitmap.
pub(super) fn sparks() -> Vec<ksni::Icon> {
    [16, 20, 22, 24, 32, 40, 48].map(spark).into()
}

fn spark(size: i32) -> ksni::Icon {
    let mut mask = cairo::ImageSurface::create(cairo::Format::A8, size, size).unwrap();
    {
        let cr = cairo::Context::new(&mask).unwrap();
        let scale = f64::from(size) / 16.;
        cr.scale(scale, scale);
        cr.translate(8., 8.);
        cr.set_tolerance(0.01);
        cr.move_to(-0.85, -6.35);
        for _ in 0..4 {
            cr.curve_to(-0.55, -7.85, 0.55, -7.85, 0.85, -6.35);
            cr.curve_to(1.6, -2.65, 2.65, -1.6, 6.35, -0.85);
            cr.rotate(FRAC_PI_2);
        }
        cr.close_path();
        cr.fill().unwrap();
    }
    // Skip Cairo's row padding (e.g. 22px) and emit tightly packed network ARGB.
    let stride = mask.stride() as usize;
    let data = mask
        .data()
        .unwrap()
        .chunks_exact(stride)
        .flat_map(|row| &row[..size as usize])
        .flat_map(|&alpha| [alpha, 0xee, 0xf1, 0xf7])
        .collect();
    ksni::Icon {
        width: size,
        height: size,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_sizes_have_smooth_tips_and_no_row_padding() {
        let icons = sparks();
        assert_eq!(icons[0].width, 16);
        for icon in icons {
            let size = icon.width as usize;
            let mid = size / 2;
            let alpha = |x, y| icon.data[4 * (y * size + x)];
            assert_eq!(icon.data.len(), 4 * size * size);
            assert_eq!(alpha(0, 0), 0);
            assert_eq!(alpha(mid, mid), 255);
            for y in 0..mid {
                assert!(alpha(mid, y) <= alpha(mid, y + 1));
            }
            assert!((0..mid).any(|y| (1..255).contains(&alpha(mid, y))));
        }
    }
}
