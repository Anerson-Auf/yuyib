//! Regression coverage for the layer that owns a registered scene.

use super::{
    Camera2d, Game2dScene, Game2dSceneError, RenderViewport, SceneView2d, ViewLayer, World,
};
use crate::{
    app::{ViewLayers, ViewRect},
    assets::Assets,
    game_2d::{Game2dSceneConfig, Sprite2d, TextureCacheConfig2d},
    image::{DecodePolicy, decode_bytes, encode_png_rgba8},
    render::{ClearColor, OffscreenRenderer},
    render_2d::SpriteRenderError,
    two_d::{PixelPoint, Texture, TextureRegion},
};
use std::{cell::Cell, rc::Rc};

fn queue(scene: &mut Game2dScene, textures: &mut Assets<Texture>, rgba: [u8; 4]) -> TextureRegion {
    let png = encode_png_rgba8(1, 1, &rgba).unwrap();
    let image = decode_bytes(&png, DecodePolicy::default()).unwrap();
    let size = image.texture().size();
    let handle = textures.insert(image.texture().clone());
    scene.queue_texture(handle, image).unwrap();
    TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap()
}

#[test]
fn observing_preserves_camera_and_extraction_errors_without_requesting_frames() {
    let mut world = World::new();
    let camera = Camera2d::new([2., 3.], 1.5);
    let mut view = SceneView2d::new(Game2dScene::default())
        .on_draw(|_| panic!("extraction is not a draw"))
        .with_camera(move |_, vp| {
            if vp.width() == 8 {
                camera
            } else {
                Camera2d::new([0.; 2], 0.)
            }
        });
    let viewport = RenderViewport::new(0, 0, 8, 8).unwrap();
    assert_eq!(view.extract(&mut world, viewport).unwrap().camera(), camera);
    let other = RenderViewport::new(0, 0, 4, 8).unwrap();
    assert!(matches!(
        view.extract(&mut world, other),
        Err(Game2dSceneError::SpriteRender(
            SpriteRenderError::InvalidCamera(_)
        ))
    ));
    assert!(!view.needs_redraw());
}

#[test]
fn superseded_snapshots_leave_uploads_pending_without_notifying() {
    let mut world = World::new();
    let mut scene = Game2dScene::default();
    let mut textures = Assets::new();
    world.spawn(Sprite2d::new(queue(&mut scene, &mut textures, [255; 4])));
    let mut view = SceneView2d::new(scene).on_draw(|_| panic!("no snapshot was drawn"));
    for width in [4, 8] {
        let viewport = RenderViewport::new(0, 0, width, 8).unwrap();
        let snapshot = view.extract(&mut world, viewport).unwrap();
        assert_eq!(snapshot.draws().len(), 1);
        assert!(view.needs_redraw());
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn blocked_view_releases_a_drawn_texture_and_resumes_without_spinning() {
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    let clear = ClearColor::linear(0., 0., 0., 1.);
    let mut target = OffscreenRenderer::new(8, 8).unwrap();
    let mut scene = Game2dScene::new(Game2dSceneConfig {
        texture_cache: TextureCacheConfig2d::new(2, 12, 4).unwrap(),
        ..Game2dSceneConfig::default()
    });
    let mut textures = Assets::new();
    let old = queue(&mut scene, &mut textures, RED);
    queue(&mut scene, &mut textures, [0, 0, 255, 255]);
    let next = queue(&mut scene, &mut textures, GREEN);
    let mut world = World::new();
    let previous = world.spawn(Sprite2d::new(old).with_size([8.; 2])).id();
    world.spawn(Sprite2d::new(next).with_size([8.; 2]).with_layer(1));

    let report = Rc::new(Cell::new(None));
    let retire = Rc::new(Cell::new(None));
    let mut view = SceneView2d::new(scene).on_draw({
        let report = Rc::clone(&report);
        let retire = Rc::clone(&retire);
        move |mut draw| {
            if draw.uploads_blocked
                && let Some(handle) = retire.take()
            {
                assert!(draw.remove_texture(handle));
                assert!(!draw.remove_texture(handle));
            }
            assert!(
                report
                    .replace(Some((draw.stats, draw.uploads_blocked)))
                    .is_none()
            );
        }
    });

    let wrong = view
        .extract(&mut world, RenderViewport::new(0, 0, 4, 4).unwrap())
        .unwrap();
    target.render_frame(clear, |frame| {
        assert!(matches!(
            view.draw(frame, wrong),
            Err(Game2dSceneError::IncompatibleSnapshot)
        ));
    });
    assert!(report.get().is_none());

    let mut layers = ViewLayers::default();
    layers.add("map", ViewRect::FULL, view).unwrap();
    let mut draw = |world: &mut World, color: [u8; 4]| {
        let image = target
            .render_and_capture_rgba8(clear, |frame| {
                layers.prepare(world, frame.viewport()).unwrap();
                layers.draw(frame).unwrap();
            })
            .unwrap();
        assert!(
            image
                .pixels()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == color)
        );
        let (stats, blocked) = report.take().unwrap();
        assert_eq!(stats.drawn_sprites, 1);
        assert_eq!(stats.missing_texture_draws, usize::from(color == RED));
        assert_eq!(stats.uploaded_bytes, 4 * stats.uploaded_textures);
        (
            stats.uploaded_textures,
            stats.resident_textures,
            stats.pending_textures,
            blocked,
            layers.needs_redraw(),
        )
    };
    // Byte budget, then full cache. Leave the slot occupied until an external redraw.
    assert_eq!(draw(&mut world, RED), (1, 1, 2, false, true));
    assert_eq!(draw(&mut world, RED), (1, 2, 1, true, false));
    retire.set(Some(old.texture()));
    assert_eq!(draw(&mut world, RED), (0, 2, 1, true, true));
    assert!(retire.get().is_none());
    world.despawn(previous);
    assert_eq!(draw(&mut world, GREEN), (1, 2, 0, false, false));
}
