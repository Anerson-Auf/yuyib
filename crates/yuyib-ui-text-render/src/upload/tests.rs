use super::*;
use crate::{
    GlyphAtlasConfig, GlyphBitmap, TextAtlasFrame, TextColor, TextDrawList, TextGlyphDrawOptions,
    TextQuad, TextRenderError, TextViewport, to_f32,
};
use yuyib_render::{ClearColor, OffscreenRenderer};

const EMPTY: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 0.0);

fn atlas(width: u32, height: u32, padding: u32) -> GlyphAtlas {
    GlyphAtlas::new(GlyphAtlasConfig {
        width,
        height,
        padding,
        ..Default::default()
    })
    .unwrap()
}

fn fill(atlas: &mut GlyphAtlas, width: u32, height: u32, value: u8) {
    let pixels = [value, 128, 64, 255].repeat((width * height) as usize);
    atlas
        .insert_bitmap(&GlyphBitmap::new(width, height, pixels).unwrap())
        .unwrap();
}

fn patches(cpu: &GlyphAtlas, since: &GlyphAtlas) -> Option<Vec<AtlasRegion>> {
    cpu.changes
        .since(&since.changes.revision)
        .map(Iterator::collect)
}

#[test]
fn failed_inserts_keep_pixels_shelf_and_snapshot() {
    let mut cpu = atlas(8, 4, 1);
    fill(&mut cpu, 2, 2, 11);
    let initial = cpu.clone();
    for broken in [
        GlyphBitmap {
            width: 0,
            height: 1,
            pixels: vec![],
        },
        GlyphBitmap {
            width: 1,
            height: 1,
            pixels: vec![0; 5],
        },
        GlyphBitmap {
            width: 2,
            height: 2,
            pixels: vec![0; 8],
        },
    ] {
        assert!(matches!(
            cpu.insert_bitmap(&broken),
            Err(TextRenderError::InvalidBitmap)
        ));
    }
    assert!(matches!(
        cpu.insert_bitmap(&GlyphBitmap {
            width: u32::MAX,
            height: u32::MAX,
            pixels: vec![],
        }),
        Err(TextRenderError::AtlasSizeOverflow)
    ));
    assert!(matches!(
        cpu.insert_bitmap(&GlyphBitmap::new(4, 2, vec![1; 32]).unwrap()),
        Err(TextRenderError::AtlasFull)
    ));
    assert_eq!(cpu.pixels(), initial.pixels());
    assert_eq!(cpu.glyph_count(), 1);
    assert_eq!(patches(&cpu, &initial), Some(vec![]));
    fill(&mut cpu, 2, 2, 22);
    assert_eq!(
        patches(&cpu, &initial).unwrap(),
        [AtlasRegion {
            x: 5,
            y: 1,
            width: 2,
            height: 2
        }]
    );
}

#[test]
fn bounded_snapshots_track_clones_until_they_diverge() {
    let mut cpu = atlas(128, 8, 0);
    let mut sibling = cpu.clone();
    let initial = cpu.clone();
    for _ in 0..MAX_ATLAS_CHANGES {
        fill(&mut cpu, 1, 1, 21);
        fill(&mut sibling, 1, 1, 77);
    }
    assert_eq!(
        patches(&cpu, &initial).unwrap(),
        [AtlasRegion {
            x: 0,
            y: 0,
            width: 64,
            height: 1
        }]
    );
    assert_eq!(patches(&sibling, &initial), patches(&cpu, &initial));
    assert_eq!(patches(&sibling, &cpu), None);
    assert_eq!(patches(&cpu, &sibling), None);
    let latest = cpu.clone();
    for _ in 0..MAX_ATLAS_CHANGES {
        fill(&mut cpu, 1, 1, 99);
    }
    assert_eq!(patches(&cpu, &initial), None);
    assert_eq!(patches(&cpu, &latest).unwrap()[0].x, 64);
    fill(&mut cpu, 1, 1, 99);
    assert_eq!(cpu.changes.recent.len(), MAX_ATLAS_CHANGES);
    assert_eq!(patches(&cpu, &latest), None);
    assert_eq!(patches(&latest, &cpu), None);
}

#[test]
fn shelf_bounds_hold_after_repeated_history_wraps() {
    let mut cpu = atlas(8, 1024, 0);
    let mut next_y = 0;
    for batch in 0..8 {
        let before = cpu.clone();
        let heights = [1, 2].into_iter().cycle().take(MAX_ATLAS_CHANGES);
        for height in heights.clone() {
            fill(&mut cpu, 8, height, batch + 1);
        }
        let regions = patches(&cpu, &before).unwrap();
        assert_eq!(regions.len(), MAX_ATLAS_CHANGES);
        for (region, height) in regions.into_iter().zip(heights) {
            assert_eq!(region.x, 0);
            assert_eq!(region.y, next_y);
            assert_eq!(region.width, 8);
            assert_eq!(region.height, height);
            next_y += region.height;
        }
        assert!(next_y <= cpu.size()[1]);
        assert_eq!(cpu.changes.recent.len(), MAX_ATLAS_CHANGES);
    }
}

// Sample the whole atlas at pixel centers to expose incorrect pitch, origin,
// uninitialized gaps and stale texels, even outside the last glyph's UVs.
fn whole(cpu: &GlyphAtlas) -> TextDrawList {
    TextDrawList {
        atlas_size: cpu.size(),
        quads: vec![TextQuad {
            x: 0.0,
            y: 0.0,
            width: to_f32(cpu.size()[0]),
            height: to_f32(cpu.size()[1]),
            uv: [0.0, 0.0, 1.0, 1.0],
            color: TextColor::white(),
        }],
    }
}

fn verify(
    host: &mut OffscreenRenderer,
    renderer: &mut TextGlyphRenderer,
    gpu: &mut GpuGlyphAtlas,
    cpu: &GlyphAtlas,
    expected: AtlasUpload,
) {
    let [width, height] = cpu.size();
    let draw = whole(cpu);
    let options = TextGlyphDrawOptions::new(TextViewport::new(0, 0, width, height));
    let image = host
        .render_and_capture_rgba8(EMPTY, |frame| {
            renderer
                .update_atlas(frame, gpu, cpu, options.limits)
                .unwrap();
            assert_eq!(gpu.last_upload(), expected);
            renderer.draw(frame, gpu, &draw, options).unwrap();
        })
        .unwrap();
    assert_eq!(image.pixels(), cpu.pixels());
}

fn renderer(host: &mut OffscreenRenderer) -> TextGlyphRenderer {
    let mut result = None;
    host.render_frame(EMPTY, |frame| {
        result = Some(TextGlyphRenderer::new_for_frame(frame));
    });
    result.unwrap()
}

#[test]
#[ignore = "requires a native WGPU adapter"]
fn empty_text_updates_the_snapshot_without_issuing_a_draw() {
    let mut host = OffscreenRenderer::new(8, 8).unwrap();
    let mut renderer = renderer(&mut host);
    let mut cpu = atlas(8, 8, 0);
    let options = TextGlyphDrawOptions::new(TextViewport::new(0, 0, 8, 8));
    let mut gpu = renderer.create_atlas(&cpu, options.limits).unwrap();
    fill(&mut cpu, 1, 1, 255);
    let empty = TextAtlasFrame {
        draw_list: TextDrawList {
            atlas_size: cpu.size(),
            quads: Vec::new(),
        },
        glyphs_added: 0,
    };
    host.render_frame(EMPTY, |frame| {
        let stats = renderer
            .update_and_draw(frame, &mut gpu, &cpu, &empty, options)
            .unwrap();
        assert_eq!(stats, crate::TextGlyphDrawStats::default());
        assert_eq!(
            gpu.last_upload(),
            AtlasUpload::Partial {
                bytes: 4,
                writes: 1
            }
        );
    });
    verify(
        &mut host,
        &mut renderer,
        &mut gpu,
        &cpu,
        AtlasUpload::Unchanged,
    );
}

#[test]
#[ignore = "requires a native WGPU adapter"]
fn shelf_writes_use_precise_origins_pitch_and_independent_resident_snapshots() {
    let mut host = OffscreenRenderer::new(16, 8).unwrap();
    let mut renderer = renderer(&mut host);
    let mut cpu = atlas(16, 8, 1);
    let limits = TextGlyphRenderLimits::default();
    let mut first = renderer.create_atlas(&cpu, limits).unwrap();
    let mut second = renderer.create_atlas(&cpu, limits).unwrap();
    assert_eq!(first.last_upload(), AtlasUpload::Full { bytes: 512 });
    fill(&mut cpu, 3, 2, 17);
    verify(
        &mut host,
        &mut renderer,
        &mut first,
        &cpu,
        AtlasUpload::Partial {
            bytes: 24,
            writes: 1,
        },
    );
    fill(&mut cpu, 6, 3, 112);
    fill(&mut cpu, 3, 1, 201);
    verify(
        &mut host,
        &mut renderer,
        &mut first,
        &cpu,
        AtlasUpload::Partial {
            bytes: 84,
            writes: 2,
        },
    );
    verify(
        &mut host,
        &mut renderer,
        &mut second,
        &cpu,
        AtlasUpload::Partial {
            bytes: 144,
            writes: 2,
        },
    );
    verify(
        &mut host,
        &mut renderer,
        &mut first,
        &cpu.clone(),
        AtlasUpload::Unchanged,
    );
    assert_eq!(first.last_upload().writes(), 0);
    assert_eq!(first.last_upload().bytes(), 0);
    let refresh = renderer
        .update_atlas_with_mode(&mut first, &cpu, limits, AtlasUpdateMode::Full)
        .unwrap();
    assert_eq!(refresh, AtlasUpload::Full { bytes: 512 });
}

#[test]
#[ignore = "requires a native WGPU adapter"]
fn stale_and_unrelated_snapshots_replace_every_texel() {
    let mut host = OffscreenRenderer::new(128, 4).unwrap();
    let mut renderer = renderer(&mut host);
    let mut cpu = atlas(128, 4, 0);
    let limits = TextGlyphRenderLimits::default();
    let mut resident = renderer.create_atlas(&cpu, limits).unwrap();
    let mut lagging = renderer.create_atlas(&cpu, limits).unwrap();
    let replaced = AtlasUpload::Replaced { bytes: 2048 };
    for _ in 0..MAX_ATLAS_CHANGES {
        fill(&mut cpu, 1, 1, 44);
    }
    verify(
        &mut host,
        &mut renderer,
        &mut resident,
        &cpu,
        AtlasUpload::Partial {
            bytes: 256,
            writes: 1,
        },
    );
    let mut sibling = cpu.clone();
    fill(&mut cpu, 1, 1, 33);
    fill(&mut sibling, 1, 1, 88);
    verify(&mut host, &mut renderer, &mut lagging, &cpu, replaced);
    verify(
        &mut host,
        &mut renderer,
        &mut resident,
        &sibling,
        AtlasUpload::Partial {
            bytes: 4,
            writes: 1,
        },
    );
    verify(&mut host, &mut renderer, &mut resident, &cpu, replaced);
    verify(&mut host, &mut renderer, &mut lagging, &sibling, replaced);

    let mut other = atlas(128, 4, 0);
    for _ in 0..cpu.glyph_count() {
        fill(&mut other, 1, 2, 222);
    }
    verify(&mut host, &mut renderer, &mut resident, &other, replaced);
    verify(
        &mut host,
        &mut renderer,
        &mut resident,
        &atlas(128, 4, 0),
        replaced,
    );
}

#[test]
#[ignore = "requires a native WGPU adapter"]
fn replacing_an_atlas_does_not_change_an_earlier_draw_before_submit() {
    let mut host = OffscreenRenderer::new(16, 8).unwrap();
    let mut left = atlas(8, 8, 0);
    let mut right = left.clone();
    fill(&mut left, 8, 8, 56);
    fill(&mut right, 8, 8, 230);
    let capture = host
        .render_and_capture_rgba8(EMPTY, |frame| {
            let mut renderer = TextGlyphRenderer::new_for_frame(frame);
            let view = TextGlyphDrawOptions::new(TextViewport::new(0, 0, 16, 8));
            let mut gpu = renderer.upload_atlas(frame, &left, view.limits).unwrap();
            let list = whole(&left);
            renderer.draw(frame, &gpu, &list, view).unwrap();
            renderer
                .update_atlas(frame, &mut gpu, &right, view.limits)
                .unwrap();
            assert_eq!(gpu.last_upload(), AtlasUpload::Replaced { bytes: 256 });
            renderer
                .draw(frame, &gpu, &list.translated(8.0, 0.0), view)
                .unwrap();
        })
        .unwrap();
    for row in capture.pixels().as_chunks::<64>().0 {
        assert_eq!(&row[..32], &left.pixels()[..32]);
        assert_eq!(&row[32..], &right.pixels()[..32]);
    }
}

#[test]
#[ignore = "requires a native WGPU adapter"]
fn a_rejected_frame_preserves_the_snapshot_until_a_successful_retry() {
    let mut host = OffscreenRenderer::new(8, 8).unwrap();
    let mut renderer = renderer(&mut host);
    let mut cpu = atlas(8, 8, 0);
    let limits = TextGlyphRenderLimits::default();
    let mut gpu = renderer.create_atlas(&cpu, limits).unwrap();
    let first = gpu.last_upload();
    let small = TextGlyphRenderLimits {
        max_atlas_bytes: 255,
        ..limits
    };
    let invalid = TextGlyphRenderLimits {
        max_quads: 0,
        ..limits
    };
    let sync = |gpu: &mut GpuGlyphAtlas, cpu: &GlyphAtlas, limits| {
        renderer.update_atlas_with_mode(gpu, cpu, limits, AtlasUpdateMode::Incremental)
    };
    assert_eq!(
        sync(&mut gpu, &cpu, invalid),
        Err(TextGpuRenderError::InvalidLimits)
    );
    assert_eq!(
        sync(&mut gpu, &cpu, small),
        Err(TextGpuRenderError::AtlasTooLarge {
            actual: 256,
            limit: 255
        })
    );
    fill(&mut cpu, 2, 4, 12);
    assert_eq!(
        sync(&mut gpu, &cpu, small),
        Err(TextGpuRenderError::AtlasTooLarge {
            actual: 256,
            limit: 255
        })
    );
    assert_eq!(
        sync(&mut gpu, &atlas(4, 8, 0), limits),
        Err(TextGpuRenderError::AtlasSizeChanged {
            cpu: [4, 8],
            gpu: [8, 8]
        })
    );
    let too_wide = host.with_raw_gpu(|device, _| device.limits().max_texture_dimension_2d + 1);
    assert!(matches!(
        renderer.create_atlas(&atlas(too_wide, 1, 0), limits),
        Err(TextGpuRenderError::AtlasDimensionUnsupported { .. })
    ));
    host.render_frame(EMPTY, |frame| {
        let text = TextAtlasFrame {
            draw_list: whole(&cpu),
            glyphs_added: 0,
        };
        let invalid = TextGlyphDrawOptions::new(TextViewport::new(0, 0, 9, 8));
        assert!(matches!(
            renderer.update_and_draw(frame, &mut gpu, &cpu, &text, invalid),
            Err(TextGpuRenderError::InvalidViewport { .. })
        ));
    });
    assert_eq!(gpu.last_upload(), first);
    fill(&mut cpu, 2, 2, 224);
    verify(
        &mut host,
        &mut renderer,
        &mut gpu,
        &cpu,
        AtlasUpload::Partial {
            bytes: 64,
            writes: 1,
        },
    );
}

#[test]
#[ignore = "requires a native WGPU adapter"]
fn another_queue_cannot_mark_a_texture_current_even_if_the_snapshot_matches() {
    let mut host = OffscreenRenderer::new(4, 4).unwrap();
    let mut other = OffscreenRenderer::new(4, 4).unwrap();
    let original = renderer(&mut host);
    let foreign = renderer(&mut other);
    let cpu = atlas(4, 4, 0);
    let limits = TextGlyphRenderLimits::default();
    let mut gpu = original.create_atlas(&cpu, limits).unwrap();
    other.render_frame(EMPTY, |frame| {
        for source in [&original, &foreign] {
            assert_eq!(
                source.update_atlas(frame, &mut gpu, &cpu, limits),
                Err(TextGpuRenderError::DeviceMismatch)
            );
        }
    });
    assert_eq!(gpu.last_upload(), AtlasUpload::Full { bytes: 64 });
    host.with_raw_gpu(|device, queue| {
        let standalone = || TextGlyphRenderer::new_for_gpu(device, queue, host.color_format());
        let mut detached = standalone().create_atlas(&cpu, limits).unwrap();
        assert_eq!(
            standalone().update_atlas_with_mode(
                &mut detached,
                &cpu,
                limits,
                AtlasUpdateMode::Incremental,
            ),
            Err(TextGpuRenderError::DeviceMismatch)
        );
    });
}
