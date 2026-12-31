use super::*;
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_ui::Point;

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_seventeen_edits_reuse_bindings_until_the_first_pass_in_frame() {
    let id = UiImageId::new(1);
    let visible = BTreeSet::from([id]);
    let limits = UiImageLimits {
        max_upload_bytes_per_frame: 16,
        ..Default::default()
    };
    let images = UiImages::new(limits);
    images.insert_rgba8(id, Size::new(2, 1), &[0; 8]).unwrap();
    let mut gpu = OffscreenRenderer::new(2, 1).unwrap();
    let mut cache = TextureCache::default();
    let black = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
    gpu.render_frame(black, |frame| {
        assert_eq!(cache.prepare(frame, &images, &visible), Ok((1, 8)));
    });
    let texture = cache.residents[&id].texture.clone();
    let binding = cache.residents[&id].binding.clone();
    let edit = |value| {
        let pixel = (Point::new(1, 0), [value; 4]);
        assert_eq!(images.patch_pixels_rgba8(id, &[pixel]), Ok(1));
    };
    for value in 1..=17 {
        edit(value);
    }

    gpu.render_frame(black, |frame| {
        // Expired history still costs a full upload, but no new resources.
        assert_eq!(cache.prepare(frame, &images, &visible), Ok((1, 8)));
        assert_eq!(cache.residents[&id].texture, texture);
        assert_eq!(cache.residents[&id].binding, binding);
        assert_eq!(cache.prepare(frame, &images, &visible), Ok((0, 0)));

        // A subsequent pass must leave the previous binding untouched.
        edit(18);
        assert_eq!(cache.prepare(frame, &images, &visible), Ok((1, 8)));
        assert_ne!(cache.residents[&id].texture, texture);
        assert_ne!(cache.residents[&id].binding, binding);
        edit(19);
        assert_eq!(
            cache.prepare(frame, &images, &visible),
            Err(UiImageError::UploadLimit {
                uploads: 3,
                bytes: 24,
                limits,
            }
            .into())
        );
    });
    gpu.render_frame(black, |frame| {
        assert_eq!(cache.prepare(frame, &images, &visible), Ok((1, 4)));
    });
}
