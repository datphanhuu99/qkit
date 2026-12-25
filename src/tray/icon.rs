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

const NORMAL: [u8; 3] = [0xee, 0xf1, 0xf7];
const ALERT: [u8; 3] = [0xff, 0x5c, 0x5c];
pub(super) fn tint(alert: bool) -> [u8; 3] {
    if alert { ALERT } else { NORMAL }
}

fn glyph(rgb: [u8; 3], draw: impl Fn(&cairo::Context)) -> Vec<ksni::Icon> {
    [16, 22, 24, 32]
        .map(|size| {
            let mut mask = cairo::ImageSurface::create(cairo::Format::A8, size, size).unwrap();
            {
                let cr = cairo::Context::new(&mask).unwrap();
                cr.scale(f64::from(size) / 16., f64::from(size) / 16.);
                draw(&cr);
            }
            let stride = mask.stride() as usize;
            let data = mask
                .data()
                .unwrap()
                .chunks_exact(stride)
                .flat_map(|row| &row[..size as usize])
                .flat_map(|&alpha| [alpha, rgb[0], rgb[1], rgb[2]])
                .collect();
            ksni::Icon {
                width: size,
                height: size,
                data,
            }
        })
        .into()
}

pub(super) fn thermometer(alert: bool) -> Vec<ksni::Icon> {
    glyph(tint(alert), |cr| {
        cr.arc(8., 12.2, 3.2, 0., 2. * std::f64::consts::PI);
        cr.fill().unwrap();
        cr.set_line_width(3.);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.move_to(8., 3.2);
        cr.line_to(8., 11.);
        cr.stroke().unwrap();
    })
}

pub(super) fn bolt() -> Vec<ksni::Icon> {
    glyph(NORMAL, |cr| {
        cr.move_to(9.5, 1.5);
        cr.line_to(4., 9.2);
        cr.line_to(7.4, 9.2);
        cr.line_to(6.3, 14.5);
        cr.line_to(12., 6.6);
        cr.line_to(8.6, 6.6);
        cr.close_path();
        cr.fill().unwrap();
    })
}

pub(super) fn fan() -> Vec<ksni::Icon> {
    glyph(NORMAL, |cr| {
        cr.translate(8., 8.);
        for _ in 0..3 {
            // Mỗi cánh là một giọt nước quay quanh tâm.
            cr.move_to(0., -1.2);
            cr.curve_to(-3.6, -2.2, -3.4, -7.4, 0.4, -7.2);
            cr.curve_to(2.6, -7., 2.2, -3.2, 0., -1.2);
            cr.fill().unwrap();
            cr.rotate(2. * std::f64::consts::PI / 3.);
        }
        cr.arc(0., 0., 1.5, 0., 2. * std::f64::consts::PI);
        cr.fill().unwrap();
    })
}

pub(super) fn wifi() -> Vec<ksni::Icon> {
    glyph(NORMAL, |cr| {
        cr.set_line_width(1.8);
        cr.set_line_cap(cairo::LineCap::Round);
        // Ba cung sóng + chấm, đáy tại (8, 13).
        for r in [3.2, 6.0, 8.8] {
            let a = std::f64::consts::FRAC_PI_4;
            cr.arc(8., 13., r, -std::f64::consts::FRAC_PI_2 - a, -std::f64::consts::FRAC_PI_2 + a);
            cr.stroke().unwrap();
        }
        cr.arc(8., 13., 1.2, 0., 2. * std::f64::consts::PI);
        cr.fill().unwrap();
    })
}

pub(super) fn note() -> Vec<ksni::Icon> {
    glyph(NORMAL, |cr| {
        // Nốt nhạc: đầu nốt + cán + cờ.
        cr.arc(5.2, 12., 2.6, 0., 2. * std::f64::consts::PI);
        cr.fill().unwrap();
        cr.set_line_width(1.8);
        cr.move_to(7.6, 12.);
        cr.line_to(7.6, 2.5);
        cr.stroke().unwrap();
        cr.move_to(7.6, 2.5);
        cr.curve_to(10., 3., 12.5, 4.5, 12.5, 8.);
        cr.curve_to(11.5, 6., 9.5, 5.8, 7.6, 5.8);
        cr.close_path();
        cr.fill().unwrap();
    })
}

pub(super) fn launcher() -> Vec<ksni::Icon> {
    glyph(NORMAL, |cr| {
        cr.set_line_width(2.);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.arc(8., 7.6, 5.6, 0., 2. * std::f64::consts::PI);
        cr.stroke().unwrap();
        cr.move_to(8.6, 8.6);
        cr.line_to(14., 14.);
        cr.stroke().unwrap();
    })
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
