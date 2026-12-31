use super::*;

// Visible lights, words per cell, viewport width. Start with an empty
// binding, shrink a full mask across every boundary, then grow it again.
const CASES: [(u32, u32, u16); 11] = [
    (0, 0, 96),
    (128, 4, 96),
    (97, 4, 96),
    (96, 3, 96),
    (65, 3, 64),
    (64, 2, 64),
    (33, 2, 64),
    (32, 1, 96),
    (1, 1, 96),
    (0, 0, 96),
    (65, 3, 96),
];

fn lights(visible: u32) -> [PointLight2d; MAX_LIGHTS] {
    let red = PointLight2d::new([16.5; 2], 8.0, [1.0 / 256.0, 0.0, 0.0]);
    let mut lights = [red; MAX_LIGHTS];
    for (i, light) in lights[..MAX_LIGHTS - visible as usize]
        .iter_mut()
        .enumerate()
    {
        if i.is_multiple_of(2) {
            light.position[0] = -32.0;
        } else {
            light.color = [0.0; 3];
        }
    }
    if visible != 0 {
        // Only the highest visible bit lights the second cell of the second row.
        lights[MAX_LIGHTS - 1] = PointLight2d::new([48.5; 2], 8.0, [0.0, 0.0, 1.0]);
    }
    lights
}

fn scene(lights: &[PointLight2d]) -> Lighting2d<'_> {
    Lighting2d {
        budget: LightingBudget2d::MAX,
        ..Lighting2d::new([0.0, 0.25, 0.0], lights, &[])
    }
}

#[test]
fn compact_masks_follow_visible_slots_and_clear_reused_storage() {
    let mut data = PreparedLights::new();
    for (visible, words, width) in CASES {
        let camera = Camera2d::new([f32::from(width) * 0.5, 32.0], 1.0);
        let view = RenderViewport::new(0, 0, u32::from(width), 64).unwrap();
        let lights = lights(visible);
        let (_, stats) = data
            .prepare(camera, view, scene(&lights), None)
            .unwrap()
            .unwrap();
        assert_eq!(stats.visible_lights, visible);
        assert_eq!(
            stats.pixel_tests,
            u64::from(width) * 64 + u64::from(visible) * 1024
        );
        assert_eq!(data.scene.words, words);
        let columns = usize::from(width / 32);
        let bytes = data.upload_slices(visible).cells.len();
        assert_eq!(bytes, columns * 2 * words as usize * 4);
        if visible == 0 {
            assert!(data.cells.is_empty());
            continue;
        }

        // Compare whole masks, including unused high bits, to a single u128.
        let blue = 1_u128 << (visible - 1);
        for (index, cell) in data.cells.chunks_exact(words as usize).enumerate() {
            let actual = cell
                .iter()
                .rev()
                .fold(0_u128, |mask, &word| (mask << 32) | u128::from(word));
            let expected = if index == 0 {
                blue - 1
            } else if index == columns + 1 {
                blue
            } else {
                0
            };
            assert_eq!(actual, expected, "visible={visible} cell={index}");
        }
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_compact_masks_keep_the_last_bit_across_resizes() {
    let mut target = OffscreenRenderer::new(96, 64).unwrap();
    let mut renderer = None;
    let clear = ClearColor::linear(1.0, 1.0, 1.0, 1.0);
    for (visible, words, width) in CASES {
        let camera = Camera2d::new([f32::from(width) * 0.5, 32.0], 1.0);
        let width = u32::from(width);
        target.resize(width, 64).unwrap();
        let lights = lights(visible);
        let input = scene(&lights);
        let capture = target
            .render_and_capture_rgba8(clear, |frame| {
                let renderer =
                    renderer.get_or_insert_with(|| LightRenderer2d::new_for_frame(frame));
                let stats = renderer.draw(frame, camera, input).unwrap();
                let mask_bytes = (width / 32) * 2 * words * 4;
                assert_eq!(
                    stats.uploaded_bytes,
                    u64::from(32 + 32 * visible + mask_bytes)
                );
            })
            .unwrap();
        for y in [16, 48] {
            for x in (16..width).step_by(32) {
                let center = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                expect_pixel(&capture, x, y, reference_rgb(center, input));
            }
        }
    }
}
