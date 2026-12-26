// Run with cargo test --release --bin qkit screenshot_workloads -- --ignored --nocapture
use super::*;
use std::time::Instant;

fn measure(label: &str, mut operation: impl FnMut()) {
    operation();
    let mut times = [std::time::Duration::ZERO; 11];
    for elapsed in &mut times {
        let start = Instant::now();
        operation();
        *elapsed = start.elapsed();
    }
    times.sort();
    eprintln!("{label}: {:?} median", times[times.len() / 2]);
}

#[test]
#[ignore = "manual screenshot performance measurements"]
fn screenshot_workloads() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 3840, 2160).unwrap();
    image.fill(0x123456ff);
    let mut editor = Editor::new(image);
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 1050, 600).unwrap();
    let preview = |e: &mut Editor| {
        e.preview(&cairo::Context::new(&surface).unwrap(), 1050, 600, 1)
            .unwrap();
    };
    let stroke = |tool, points| Stroke {
        tool,
        points,
        color: gdk::RGBA::RED,
        blur: OnceCell::new(),
    };
    measure("cold preview", || {
        let mut fresh = Editor::new(editor.image.clone());
        preview(&mut fresh);
    });
    measure("warm preview", || preview(&mut editor));
    editor.commit(stroke(Tool::Arrow, vec![(50., 60.), (300., 220.)]));
    measure("4K arrow export", || {
        std::hint::black_box(editor.export().unwrap());
    });
    let rgb = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 3840, 2160).unwrap();
    rgb.fill(0x876543ff);
    let mut rgb_editor = Editor::new(rgb);
    rgb_editor.commit(stroke(Tool::Arrow, vec![(50., 60.), (300., 220.)]));
    measure("4K RGB arrow export", || {
        std::hint::black_box(rgb_editor.export().unwrap());
    });
    for i in 0..100 {
        let points = (0..200)
            .map(|j| {
                (
                    (i % 10 * 360 + j) as f64,
                    (i / 10 * 200) as f64 + (j as f64 / 10.).sin() * 30. + 40.,
                )
            })
            .collect();
        editor.commit(stroke(Tool::Pen, points));
    }
    editor.draft = Some(stroke(Tool::Box, vec![(100., 100.), (800., 600.)]));
    measure("drag over 100 pen strokes", || preview(&mut editor));
    let blur = stroke(Tool::Blur, vec![(0., 0.), (3800., 2100.)]);
    measure("large blur", || {
        std::hint::black_box(blur.blur(&editor.image));
    });
    editor.draft = Some(blur);
    measure("blur over 100 pen strokes", || preview(&mut editor));
    let mut x = 3800;
    measure("four blur updates and one redraw", || {
        x = if x == 3800 { 3796 } else { 3800 };
        for i in 0..4 {
            editor
                .draft
                .as_mut()
                .unwrap()
                .update(((x + i) as f64, 2100.));
        }
        preview(&mut editor);
    });
    measure("dense export UI preparation", || {
        drop(editor.export_task());
    });
    measure("4K dense export", || {
        std::hint::black_box(editor.export().unwrap());
    });
}
