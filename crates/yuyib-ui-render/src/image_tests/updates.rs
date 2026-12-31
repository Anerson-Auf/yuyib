use super::*;

fn icon(bounds: Rect) -> UiPaintList {
    let c = at(
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
    );
    let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(Widget::image(id("map"), ICON).with_constraints(c))
        .build()
        .unwrap();
    ordered(&tree, Size::new(8, 4))
}

#[test]
fn patch_rejects_bad_ranges_before_mutation_and_skips_identical_bytes() {
    let images = UiImages::default();
    let pixel = [254, 12, 71, 255];
    let last = rect(2, 1, 1, 1);
    assert_eq!(
        images.patch_rgba8(ICON, last, &pixel),
        Err(UiImageError::Missing(ICON))
    );
    let size = Size::new(3, 2);
    images.insert_rgba8(ICON, size, &[0; 24]).unwrap();
    for area in [
        rect(-1, 1, 1, 1),
        rect(0, -1, 1, 1),
        rect(3, 1, 1, 1),
        rect(1, 1, 3, 1),
        rect(0, 0, 0, 1),
        rect(0, 0, 1, 0),
        rect(i32::MAX, 0, u32::MAX, 1),
    ] {
        assert!(matches!(
            images.patch_rgba8(ICON, area, &pixel),
            Err(UiImageError::InvalidRegion { .. })
        ));
    }
    assert!(matches!(
        images.patch_rgba8(ICON, rect(1, 0, 2, 2), &[1; 15]),
        Err(UiImageError::InvalidLength {
            expected: 16,
            actual: 15,
            ..
        })
    ));
    assert!(
        !images
            .patch_rgba8(ICON, rect(0, 0, 3, 2), &[0; 24])
            .unwrap()
    );
    assert!(images.clone().patch_rgba8(ICON, last, &pixel).unwrap());
    assert!(!images.patch_rgba8(ICON, last, &pixel).unwrap());
    assert_eq!((images.bytes(), images.len()), (24, 1));
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_sparse_corners_keep_uploads_proportional_to_damage() {
    let images = UiImages::default();
    let size = Size::new(1024, 1024);
    images
        .insert_rgba8(ICON, size, &vec![0; 1024 * 1024 * 4])
        .unwrap();
    let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(Widget::image(id("map"), ICON).with_constraints(at(0, 0, 1024, 1024)))
        .build()
        .unwrap();
    let list = ordered(&tree, size);
    let mut gpu = OffscreenRenderer::new(1024, 1024).unwrap();
    let mut renderer = None;
    gpu.render_frame(BLACK, |frame| {
        let painter = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
        let stats = painter
            .draw_paint_list(frame, &list, &images, UiScale::default())
            .unwrap();
        assert_eq!(stats.uploaded_bytes, 4_194_304);
    });
    let mut painter = renderer.unwrap();
    let first = [72, 152, 165, 255];
    let last = [232, 188, 18, 255];
    images.patch_rgba8(ICON, rect(0, 0, 1, 1), &first).unwrap();
    images
        .patch_rgba8(ICON, rect(1023, 1023, 1, 1), &last)
        .unwrap();
    let mut stats = UiPaintStats::default();
    let captured = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            stats = painter
                .draw_paint_list(frame, &list, &images, UiScale::default())
                .unwrap();
        })
        .unwrap();
    assert_eq!(pixel(&captured, 0, 0), first);
    assert_eq!(pixel(&captured, 1023, 1023), last);
    assert_eq!(pixel(&captured, 512, 512), [0, 0, 0, 255]);
    // Both writes belong to a single image publication.
    assert_eq!((stats.uploads, stats.uploaded_bytes), (1, 8));

    // Two distant patches from the same observation frame. A pixel batch
    // must not exhaust the history before the renderer gets to see it.
    let mut edits = Vec::new();
    for i in 0..256 {
        let x = i % 16;
        let y = i / 16;
        edits.push((Point::new(x, y), last));
        edits.push((Point::new(1008 + x, 1008 + y), first));
    }
    assert_eq!(images.patch_pixels_rgba8(ICON, &edits), Ok(512));
    let captured = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            stats = painter
                .draw_paint_list(frame, &list, &images, UiScale::default())
                .unwrap();
        })
        .unwrap();
    assert_eq!((stats.uploads, stats.uploaded_bytes), (1, 2048));
    for (point, color) in edits {
        assert_eq!(pixel(&captured, point.x as u32, point.y as u32), color);
    }
    assert_eq!(pixel(&captured, 16, 15), [0, 0, 0, 255]);
    assert_eq!(pixel(&captured, 1007, 1008), [0, 0, 0, 255]);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_ninth_edit_fits_the_upload_budget_alongside_a_new_image() {
    let images = UiImages::new(UiImageLimits {
        max_upload_bytes_per_frame: 4 * 1024 * 1024 + 4096,
        ..Default::default()
    });
    let size = Size::new(1024, 1024);
    let mut expected = vec![[17, 43, 61, 255]; 1024 * 1024];
    images
        .insert_rgba8(ICON, size, expected.as_flattened())
        .unwrap();

    let surface = Size::new(2048, 1024);
    let map = || {
        UiBuilder::new(id("root"), LayoutKind::Absolute)
            .child(Widget::image(id("map"), ICON).with_constraints(at(0, 0, 1024, 1024)))
    };
    let first = ordered(&map().build().unwrap(), surface);
    let mut gpu = OffscreenRenderer::new(surface.width, surface.height).unwrap();
    let mut renderer = None;
    gpu.render_frame(BLACK, |frame| {
        let painter = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
        let stats = painter
            .draw_paint_list(frame, &first, &images, UiScale::default())
            .unwrap();
        assert_eq!((stats.uploads, stats.uploaded_bytes), (1, 4_194_304));
    });

    // Let this renderer miss nine distinct revisions. The far corner must
    // stay separate so the map fits in the 4 KiB left by the second image.
    let mut edit = |x: u16, y: u16, color| {
        let point = Point::new(i32::from(x), i32::from(y));
        assert_eq!(images.patch_pixels_rgba8(ICON, &[(point, color)]), Ok(1));
        expected[usize::from(y) * 1024 + usize::from(x)] = color;
    };
    for y in 0..2 {
        for x in 0..4 {
            edit(u16::from(x) * 260, u16::from(y) * 260, source(x, y));
        }
    }
    edit(1023, 1023, source(4, 2));
    let second_row = [189, 112, 31, 255].repeat(1024);
    images
        .insert_rgba8(SECOND, size, &second_row.repeat(1024))
        .unwrap();
    let tree = map()
        .child(Widget::image(id("second"), SECOND).with_constraints(at(1024, 0, 1024, 1024)))
        .build()
        .unwrap();
    let both = ordered(&tree, surface);
    let mut painter = renderer.unwrap();
    let captured = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            let stats = painter
                .draw_paint_list(frame, &both, &images, UiScale::default())
                .unwrap();
            assert_eq!((stats.uploads, stats.uploaded_bytes), (2, 4_194_304 + 1072));
        })
        .unwrap();
    assert_eq!(captured.pixels().len(), 2048 * 1024 * 4);
    for (y, row) in captured.pixels().chunks_exact(2048 * 4).enumerate() {
        let (left, right) = row.split_at(1024 * 4);
        let map_row = &expected[y * 1024..(y + 1) * 1024];
        assert!(left == map_row.as_flattened(), "map row {y}");
        assert!(right == second_row.as_slice(), "second image row {y}");
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_patches_coalesce_across_rows_for_each_renderer_and_expire_safely() {
    let images = UiImages::default();
    let size = Size::new(6, 4);
    let mut cpu: Vec<_> = (0..4)
        .flat_map(|y| (0..6).flat_map(move |x| [x * 37 + 10, y * 50 + 20, 200, 255]))
        .collect();
    images.insert_rgba8(ICON, size, &cpu).unwrap();
    let list = icon(rect(0, 0, 6, 4));
    let mut gpu = OffscreenRenderer::new(8, 4).unwrap();
    let mut renderers = [None, None];
    let mut draw = |which: usize, expected: &[u8], bytes| {
        let captured = gpu
            .render_and_capture_rgba8(BLACK, |frame| {
                let renderer =
                    renderers[which].get_or_insert_with(|| UiRenderer::new_for_frame(frame));
                let stats = renderer
                    .draw_paint_list(frame, &list, &images, UiScale::default())
                    .unwrap();
                assert_eq!(
                    (stats.uploads, stats.uploaded_bytes),
                    (usize::from(bytes != 0), bytes)
                );
            })
            .unwrap();
        for y in 0..4 {
            for x in 0..6 {
                let i = (y * 6 + x) as usize * 4;
                assert_eq!(pixel(&captured, x, y), &expected[i..i + 4], "pixel {x},{y}");
            }
        }
    };
    draw(0, &cpu, 96);
    draw(1, &cpu, 96);
    let patch = [
        11, 2, 102, 255, 36, 19, 202, 255, 41, 33, 78, 255, 101, 17, 28, 255,
    ];
    assert!(images.patch_rgba8(ICON, rect(2, 1, 2, 2), &patch).unwrap());
    cpu[32..40].copy_from_slice(&patch[..8]);
    cpu[56..64].copy_from_slice(&patch[8..]);
    draw(0, &cpu, 16);
    draw(0, &cpu, 0);
    let last = [1, 2, 3, 255];
    images.patch_rgba8(ICON, rect(5, 3, 1, 1), &last).unwrap();
    cpu[92..96].copy_from_slice(&last);
    draw(0, &cpu, 4);
    draw(1, &cpu, 48);
    for value in 1..=16 {
        cpu[0] = value;
        images
            .patch_rgba8(ICON, rect(0, 0, 1, 1), &cpu[..4])
            .unwrap();
    }
    draw(0, &cpu, 4);
    cpu[0] = 42;
    images
        .patch_rgba8(ICON, rect(0, 0, 1, 1), &cpu[..4])
        .unwrap();
    draw(1, &cpu, 96);
    draw(0, &cpu, 4);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_keeps_prior_pass_pixels_when_a_source_is_patched_in_frame() {
    let images = UiImages::default();
    images
        .insert_rgba8(ICON, Size::new(2, 1), &[7, 35, 221, 255, 8, 157, 92, 255])
        .unwrap();
    let left = icon(rect(0, 0, 4, 4));
    let right = icon(rect(4, 0, 4, 4));
    let mut gpu = OffscreenRenderer::new(8, 4).unwrap();
    let mut renderer = None;
    gpu.render_frame(BLACK, |frame| {
        let painter = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
        painter
            .draw_paint_list(frame, &left, &images, UiScale::default())
            .unwrap();
    });
    let mut painter = renderer.unwrap();
    let captured = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            assert_eq!(
                painter
                    .draw_paint_list(frame, &left, &images, UiScale::default())
                    .unwrap()
                    .uploads,
                0
            );
            images
                .patch_rgba8(ICON, rect(1, 0, 1, 1), &[217, 107, 52, 255])
                .unwrap();
            assert_eq!(
                painter
                    .draw_paint_list(frame, &right, &images, UiScale::default())
                    .unwrap()
                    .uploaded_bytes,
                8
            );
        })
        .unwrap();
    assert_eq!(pixel(&captured, 3, 1), [8, 157, 92, 255]);
    assert_eq!(pixel(&captured, 7, 1), [217, 107, 52, 255]);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_budget_failure_retries_a_partial_write_in_the_next_frame() {
    let limits = UiImageLimits {
        max_upload_bytes_per_frame: 8,
        ..Default::default()
    };
    let images = UiImages::new(limits);
    images.insert_rgba8(ICON, Size::new(2, 1), &[0; 8]).unwrap();
    let list = icon(rect(0, 0, 8, 4));
    let mut gpu = OffscreenRenderer::new(8, 4).unwrap();
    let mut renderer = None;
    gpu.render_frame(BLACK, |frame| {
        let painter = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
        painter
            .draw_paint_list(frame, &list, &images, UiScale::default())
            .unwrap();
        images
            .patch_rgba8(ICON, rect(1, 0, 1, 1), &[200, 131, 32, 255])
            .unwrap();
        assert_eq!(
            painter.draw_paint_list(frame, &list, &images, UiScale::default()),
            Err(UiImageError::UploadLimit {
                uploads: 2,
                bytes: 16,
                limits
            }
            .into())
        );
    });
    let mut painter = renderer.unwrap();
    let frame = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            assert_eq!(
                painter
                    .draw_paint_list(frame, &list, &images, UiScale::default())
                    .unwrap()
                    .uploaded_bytes,
                4
            );
        })
        .unwrap();
    assert_eq!(pixel(&frame, 7, 2), [200, 131, 32, 255]);
}
