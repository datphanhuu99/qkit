use super::*;

#[test]
fn plain_export_shares_only_the_full_image() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 80, 40).unwrap();
    image.fill(0xffffffff);
    image.new_subpixbuf(20, 10, 3, 2).fill(0x123456ff);
    let mut editor = Editor::new(image);
    assert_eq!(editor.export().unwrap(), editor.image);
    editor.commit(Stroke {
        tool: Tool::Crop,
        color: gdk::RGBA::RED,
        points: vec![(23., 12.), (20., 10.)],
        blur: OnceCell::new(),
    });
    let crop = editor.export().unwrap();
    assert_eq!((crop.width(), crop.height(), crop.n_channels()), (3, 2, 3));
    assert!(crop.rowstride() < editor.image.rowstride());
    let row = crop.rowstride() as usize;
    assert_eq!(&crop.read_pixel_bytes()[row..row + 3], &[0x12, 0x34, 0x56]);

    // An in-progress annotation must still appear in the exported crop.
    editor.draft = Some(Stroke {
        tool: Tool::Cover,
        color: gdk::RGBA::RED,
        points: vec![(20., 10.), (23., 12.)],
        blur: OnceCell::new(),
    });
    assert_eq!(
        &editor.export().unwrap().read_pixel_bytes()[..4],
        &[255, 0, 0, 255]
    );
}

#[test]
fn async_png_save_replaces_file_and_reports_write_failures() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    std::fs::write(&path, b"previous contents").unwrap();
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 3, 2).unwrap();
    image.fill(0x12345680);
    glib::MainContext::new().block_on(async {
        save_png(&image, &gio::File::for_path(&path)).await.unwrap();
        assert!(
            save_png(&image, &gio::File::for_path(dir.path()))
                .await
                .is_err()
        );
    });
    let saved = Pixbuf::from_file(path).unwrap();
    assert_eq!(saved.read_pixel_bytes(), image.read_pixel_bytes());
}

#[test]
fn preview_tracks_resize_and_scale_without_changing_export() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 80, 40).unwrap();
    image.fill(0xffffffff);
    image.new_subpixbuf(40, 0, 40, 40).fill(0x000000ff);
    image.new_subpixbuf(60, 20, 1, 1).fill(0xff0000ff);
    let mut editor = Editor::new(image);
    for (width, scale) in [(40, 1), (80, 1), (80, 2), (40, 2)] {
        let size = width * scale;
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, size, size).unwrap();
        surface.set_device_scale(scale as f64, scale as f64);
        editor
            .preview(&cairo::Context::new(&surface).unwrap(), width, width, scale)
            .unwrap();
        let row = gdk::pixbuf_get_from_surface(&surface, 0, size / 2, size, 1).unwrap();
        let pixels = row.read_pixel_bytes();
        assert_eq!(pixels[size as usize], 255);
        assert_eq!(pixels[size as usize * 3 + 1], 0);
    }
    editor.draft = Some(Stroke {
        tool: Tool::Crop,
        color: gdk::RGBA::RED,
        points: vec![(60., 20.)],
        blur: OnceCell::new(),
    });
    assert!(editor.export().is_err());
    editor.draft.as_mut().unwrap().update((62., 21.));
    assert_eq!(
        &editor.export().unwrap().read_pixel_bytes()[..],
        &[255, 0, 0, 255, 0, 0, 0, 255]
    );
}

#[test]
fn only_pen_keeps_intermediate_drag_points() {
    for tool in [
        Tool::Pen,
        Tool::Crop,
        Tool::Arrow,
        Tool::Box,
        Tool::Cover,
        Tool::Blur,
    ] {
        let mut stroke = Stroke {
            tool,
            color: gdk::RGBA::RED,
            points: vec![(40., 40.)],
            blur: OnceCell::new(),
        };
        assert!(stroke.update((20., 30.)));
        assert!(stroke.update((10., 10.)));
        assert!(!stroke.update((10., 10.)));
        if tool == Tool::Pen {
            assert_eq!(stroke.points, [(40., 40.), (20., 30.), (10., 10.)]);
        } else {
            assert_eq!(stroke.points, [(40., 40.), (10., 10.)]);
        }
    }
}

#[test]
fn box_color_matches_export_at_crop_edge() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 80, 60).unwrap();
    image.fill(0xffffffff);
    let stroke = |tool| Stroke {
        tool,
        color: gdk::RGBA::new(0.2, 0.82, 0.48, 1.),
        points: vec![(60., 50.), (10., 10.)],
        blur: OnceCell::new(),
    };
    let mut editor = Editor {
        history: vec![stroke(Tool::Crop), stroke(Tool::Box)],
        ..Editor::new(image)
    };
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 80, 60).unwrap();
    editor
        .preview(&cairo::Context::new(&surface).unwrap(), 80, 60, 1)
        .unwrap();
    let preview = gdk::pixbuf_get_from_surface(&surface, 20, 10, 1, 1).unwrap();
    let export = editor.export().unwrap();
    assert_eq!(&export.read_pixel_bytes()[40..44], &[51, 209, 122, 255]);
    assert_eq!(
        &preview.read_pixel_bytes()[..4],
        &export.read_pixel_bytes()[40..44]
    );

    let background = editor.background.clone().unwrap();
    editor.undo();
    editor
        .preview(&cairo::Context::new(&surface).unwrap(), 80, 60, 1)
        .unwrap();
    assert_eq!(
        editor.background.as_ref().unwrap().to_raw_none(),
        background.to_raw_none()
    );
    let restored = gdk::pixbuf_get_from_surface(&surface, 20, 10, 1, 1).unwrap();
    assert_eq!(&restored.read_pixel_bytes()[..4], &[255; 4]);
}

#[test]
fn blur_preserves_cover_and_pixels_outside_selection() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 40, 20).unwrap();
    image.fill(0xffffffff);
    image.new_subpixbuf(0, 0, 20, 20).fill(0x000000ff);
    let blur = Stroke {
        tool: Tool::Blur,
        color: gdk::RGBA::RED,
        points: vec![(30., 20.), (10., 0.)],
        blur: OnceCell::new(),
    };
    let cover = Stroke {
        tool: Tool::Cover,
        color: gdk::RGBA::new(0.2, 0.82, 0.48, 0.1),
        points: vec![(22., 0.), (25., 20.)],
        blur: OnceCell::new(),
    };
    let editor = Editor {
        history: vec![cover, blur],
        ..Editor::new(image)
    };
    let png = editor
        .export()
        .unwrap()
        .save_to_bufferv("png", &[])
        .unwrap();
    let stream = gtk::gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(png));
    let result = Pixbuf::from_stream(&stream, gtk::gio::Cancellable::NONE).unwrap();
    let pixels = result.read_pixel_bytes();
    assert_eq!(pixels[9 * 4], 0);
    assert!((110..=145).contains(&pixels[10 * 4]));
    assert_eq!(&pixels[23 * 4..24 * 4], &[51, 209, 122, 255]);
    assert_eq!(pixels[29 * 4], pixels[10 * 4]);
    assert_eq!(pixels[30 * 4], 255);
}

#[test]
fn reverse_crop_and_cover_export_at_original_resolution() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 80, 60).unwrap();
    image.fill(0xffffffff);
    let stroke = |tool, start, end| Stroke {
        tool,
        color: gdk::RGBA::RED,
        points: vec![start, end],
        blur: OnceCell::new(),
    };
    let mut editor = Editor {
        history: vec![
            stroke(Tool::Crop, (50., 40.), (10., 20.)),
            stroke(Tool::Cover, (10., 20.), (20., 30.)),
        ],
        ..Editor::new(image)
    };
    assert_eq!(editor.fit(160, 160), (0., 20., 2.));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Screenshot.png");
    editor.export().unwrap().savev(&path, "png", &[]).unwrap();
    let output = Pixbuf::from_file(path).unwrap();
    assert_eq!((output.width(), output.height()), (40, 20));
    let pixels = output.read_pixel_bytes();
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
    assert_eq!(&pixels[40..44], &[255; 4]);
    editor.undo();
    assert_eq!(&editor.export().unwrap().read_pixel_bytes()[..4], &[255; 4]);
    editor.undo();
    assert_eq!(editor.crop(), (0., 0., 80., 60.));
    editor.redo();
    assert_eq!(editor.crop(), (10., 20., 40., 20.));
    editor.redo();
    assert_eq!(editor.export().unwrap().read_pixel_bytes(), pixels);
    editor.undo();
    editor.commit(stroke(Tool::Box, (20., 30.), (30., 40.)));
    assert!(editor.undone.is_empty());
    editor.redo();
    assert_eq!(editor.history.len(), 2);
}

fn mark(tool: Tool, points: Vec<Point>) -> Stroke {
    Stroke {
        tool,
        points,
        color: gdk::RGBA::new(0.2, 0.7, 0.5, 0.65),
        blur: OnceCell::new(),
    }
}

#[test]
fn patch_matches_full_render_at_crop_edges() {
    for alpha in [false, true] {
        let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, alpha, 8, 340, 250).unwrap();
        image.fill(0x345678ff);
        image.new_subpixbuf(45, 35, 12, 12).fill(0x12345680);
        let mut editor = Editor::new(image);
        editor.commit(mark(Tool::Crop, vec![(20., 10.), (320., 210.)]));
        for stroke in [
            mark(
                Tool::Pen,
                vec![(28., 38.), (110., 90.), (100., 10.), (30., 40.)],
            ),
            mark(Tool::Arrow, vec![(26., 36.), (27., 95.)]),
            mark(Tool::Box, vec![(62., 42.), (16., 24.)]),
            mark(Tool::Cover, vec![(56., 62.), (17., 26.)]),
            mark(Tool::Blur, vec![(8., 7.), (100., 80.)]),
        ] {
            editor.commit(stroke);
            let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 300, 200).unwrap();
            let cr = cairo::Context::new(&surface).unwrap();
            cr.translate(-20., -10.);
            cr.set_source_pixbuf(&editor.image, 0., 0.);
            cr.paint().unwrap();
            for blur in [true, false] {
                for stroke in editor
                    .history
                    .iter()
                    .filter(|s| (s.tool == Tool::Blur) == blur)
                {
                    stroke.paint(&cr, &editor.image).unwrap();
                }
            }
            let reference = gdk::pixbuf_get_from_surface(&surface, 0, 0, 300, 200).unwrap();
            let actual = editor.export().unwrap();
            assert!(reference.read_pixel_bytes() == actual.read_pixel_bytes());
        }
    }
}

#[test]
fn cached_layers_follow_undo_redo_and_new_edits() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 80, 60).unwrap();
    image.fill(0x22446680);
    image.new_subpixbuf(0, 0, 40, 60).fill(0x88442280);
    let mut editor = Editor::new(image);
    let preview = |e: &mut Editor| {
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 80, 60).unwrap();
        e.preview(&cairo::Context::new(&surface).unwrap(), 80, 60, 1)
            .unwrap();
        gdk::pixbuf_get_from_surface(&surface, 0, 0, 80, 60)
            .unwrap()
            .read_pixel_bytes()
    };
    let original = preview(&mut editor);
    let mut blur = mark(Tool::Blur, vec![(20., 10.)]);
    for x in 21..=60 {
        blur.update((x as f64, 50.));
    }
    assert!(blur.blur.get().is_none());
    editor.draft = Some(blur);
    let blurred = preview(&mut editor);
    assert!(editor.draft.as_ref().unwrap().blur.get().is_some());
    let blur = editor.draft.take().unwrap();
    editor.commit(blur);
    assert!(preview(&mut editor) == blurred);
    editor.commit(mark(Tool::Cover, vec![(30., 15.), (46., 45.)]));
    let covered = preview(&mut editor);
    assert!(covered != blurred);
    editor.release_preview();
    assert!(editor.background.is_none());
    assert!(preview(&mut editor) == covered);
    editor.undo();
    assert!(preview(&mut editor) == blurred);
    editor.undo();
    assert!(preview(&mut editor) == original);
    editor.redo();
    editor.redo();
    assert!(preview(&mut editor) == covered);
    editor.undo();
    editor.commit(mark(Tool::Crop, vec![(0., 0.), (80., 60.)]));
    assert!(preview(&mut editor) == blurred);
}

#[test]
fn worker_exports_the_requested_revision() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 1024, 1024).unwrap();
    image.fill(0x123456ff);
    let mut editor = Editor::new(image);
    editor.commit(mark(Tool::Cover, vec![(0., 0.), (1024., 1024.)]));
    let pending = editor.export_task();
    editor.undo();
    let saved = glib::MainContext::new().block_on(pending).unwrap();
    assert_eq!(&saved.read_pixel_bytes()[..4], &[51, 179, 128, 255]);
    assert_eq!(&editor.image.read_pixel_bytes()[..4], &[18, 52, 86, 255]);
}

#[test]
fn crop_skips_blur_outside_export() {
    let image = Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, 160, 80).unwrap();
    image.fill(0xffffffff);
    let mut editor = Editor::new(image);
    editor.commit(mark(Tool::Blur, vec![(0., 0.), (80., 80.)]));
    editor.commit(mark(Tool::Crop, vec![(80., 0.), (160., 80.)]));
    editor.commit(mark(Tool::Cover, vec![(80., 0.), (90., 10.)]));
    let output = editor.export().unwrap();
    assert_eq!(&output.read_pixel_bytes()[..4], &[51, 179, 128, 255]);
    assert!(editor.history[0].blur.get().is_none());
}
