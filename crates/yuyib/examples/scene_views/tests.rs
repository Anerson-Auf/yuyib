use super::*;
use yuyib::platform::winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, ElementState, MouseScrollDelta, TouchPhase},
    keyboard::PhysicalKey,
};

fn fixture() -> Result<map::Map> {
    map::Map::load(
        std::path::Path::new("../../tools/maps/examples/survey.tmx"),
        None,
    )
}

fn routed(start: [u32; 2], goal: [u32; 2]) -> Result<map::Map> {
    map::Map::load(
        std::path::Path::new("../../tools/maps/examples/survey.tmx"),
        Some(route::Query { start, goal }),
    )
}

#[test]
fn endpoints_must_be_on_the_map_and_off_walls() -> Result<()> {
    let start = [3, 14];
    routed(start, start)?;
    routed(start, [22, 14])?;
    for cell in [[0, 0], [3, 17], [26, 1], [0, u32::MAX]] {
        assert!(routed(start, cell).is_err());
        assert!(routed(cell, start).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn route_reaches_both_cameras_and_survives_view_changes() -> Result<()> {
    let mut gpu = OffscreenRenderer::new(WIDTH, HEIGHT)?;
    let mut clean = Preview::new(fixture()?, Mode::Split)?;
    let mut measured = Preview::new(routed([3, 14], [22, 14])?, Mode::Split)?;
    let parent = RenderViewport::new(0, 0, WIDTH, HEIGHT)?;
    let edge = measured.controls.plan.viewport(parent).unwrap().x() as usize;
    for mode in [Mode::Split, Mode::Volume, Mode::Plan, Mode::Split] {
        clean.controls.show(mode);
        measured.controls.show(mode);
        let before = clean.capture(&mut gpu)?;
        let after = measured.capture(&mut gpu)?;
        let mut ink = [0; 2];
        for (index, (a, b)) in before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0)
            .enumerate()
        {
            if a != b && b[1] > 100 && b[0] < 32 && b[2] < b[1] {
                ink[usize::from(index % WIDTH as usize >= edge)] += 1;
            }
        }
        eprintln!("Route pixels by split column {ink:?}");
        assert!(ink.iter().sum::<usize>() > 250);
        if mode == Mode::Split {
            assert!(ink[0] > 100 && ink[1] > 100);
        }
    }
    Ok(())
}

#[test]
fn full_size_editor_checkerboard_fits_the_preview() -> Result<()> {
    let mut map = map::full_size_plan(true)?;
    assert_eq!(map.size, [128.; 2]);
    let vp = RenderViewport::new(0, 0, 850, 820)?;
    let camera = Orbit::initial(map.size).camera(map.size, vp);
    let config = Game3dSceneConfig::new(map::MAX_MODELS)?.with_camera(camera);
    let mut scene = Game3dScene::new(".", config)?.with_view_mask(ViewMask::BASE);
    let snapshot = scene.extract_snapshot(&mut map.world, &map.models, [850, 820])?;
    assert_eq!(snapshot.models().model_count(), 2 * 8192 + 256);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn full_size_editor_checkerboard_renders_in_both_views() -> Result<()> {
    let (w, h) = (1024, 512);
    let mut gpu = OffscreenRenderer::new(w, h)?;
    let parent = RenderViewport::new(0, 0, w, h)?;
    let mut empty = Preview::new(map::full_size_plan(false)?, Mode::Split)?;
    let mut filled = Preview::new(map::full_size_plan(true)?, Mode::Split)?;
    let edge = filled.controls.plan.viewport(parent).unwrap().x() as usize;
    let floor = empty.capture(&mut gpu)?;
    let checker = filled.capture(&mut gpu)?;
    let mut changed = [0; 2];
    for (i, (a, b)) in floor
        .chunks_exact(4)
        .zip(checker.chunks_exact(4))
        .enumerate()
    {
        if a != b {
            changed[usize::from(i % w as usize >= edge)] += 1;
        }
    }
    eprintln!("Checkerboard pixels by split column {changed:?}");
    assert!(changed[0] > 4096 && changed[1] > 4096);
    Ok(())
}

#[test]
fn survey_has_floor_walls_and_object_markers() -> Result<()> {
    let mut map = fixture()?;
    let vp = RenderViewport::new(0, 0, 850, 820)?;
    let camera = Orbit::initial(map.size).camera(map.size, vp);
    let mut scene = Game3dScene::new(".", Game3dSceneConfig::default().with_camera(camera))?
        .with_view_mask(ViewMask::BASE);
    let snapshot = scene.extract_snapshot(&mut map.world, &map.models, [850, 820])?;
    let geometry = snapshot.models();
    // Two floor boxes, 42 grid lines, 24 walls with caps and eight beacons.
    assert_eq!(geometry.model_count(), 116);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn mixed_views_preserve_materials_and_isolate_repeated_draws() -> Result<()> {
    let (w, h) = (789, 493);
    let mut preview = Preview::new(fixture()?, Mode::Split)?;
    let parent = RenderViewport::new(0, 0, w, h)?;
    let edge = preview.controls.plan.viewport(parent).unwrap().x() as usize;
    let mut gpu = OffscreenRenderer::new(w, h)?;
    let both = preview.capture(&mut gpu)?;
    preview.controls.plan.set_visible(false);
    let volume = preview.capture(&mut gpu)?;
    preview.controls.volume.set_visible(false);
    preview.controls.plan.set_visible(true);
    let plan = preview.capture(&mut gpu)?;
    let background = &both[..4];
    let mut beacons = [0; 2];
    let mut walls = 0;
    for (i, pixel) in both.as_chunks::<4>().0.iter().enumerate() {
        let right = i % w as usize >= edge;
        let part = i * 4..i * 4 + 4;
        let (shown, hidden) = if right {
            (&plan, &volume)
        } else {
            (&volume, &plan)
        };
        assert_eq!(pixel, &shown[part.clone()]);
        assert_eq!(background, &hidden[part]);
        if pixel[0] > 140 && pixel[1] > 45 && pixel[2] < 90 {
            beacons[usize::from(right)] += 1;
        }
        if !right && pixel[..3].iter().all(|&v| v > 150) {
            walls += 1;
        }
    }
    assert!(
        beacons[0] > 32 && beacons[1] > 32,
        "orange pixels {beacons:?}"
    );
    assert!(walls > 1000, "wall pixels {walls}");
    preview.controls.show(Mode::Split);
    assert!(preview.capture(&mut gpu)? == both);
    preview.controls.key(KeyCode::ArrowLeft);
    let moved = preview.capture(&mut gpu)?;
    assert!(moved != both);
    for (a, b) in moved
        .chunks_exact(w as usize * 4)
        .zip(both.chunks_exact(w as usize * 4))
    {
        assert_eq!(&a[edge * 4..], &b[edge * 4..]);
    }
    Ok(())
}

fn moved(x: f64, y: f64) -> WindowEvent {
    WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, y),
    }
}

fn button(button: MouseButton, state: ElementState) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button,
    }
}

fn wheel(delta: MouseScrollDelta, phase: TouchPhase) -> WindowEvent {
    WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta,
        phase,
    }
}

#[test]
fn keypad_navigation_respects_num_lock_and_preserves_physical_pan_keys() {
    use yuyib::platform::winit::keyboard::{Key, NamedKey};
    for (pad, named, command) in [
        (KeyCode::Numpad7, NamedKey::Home, KeyCode::Home),
        (KeyCode::Numpad4, NamedKey::ArrowLeft, KeyCode::ArrowLeft),
        (KeyCode::Numpad6, NamedKey::ArrowRight, KeyCode::ArrowRight),
        (KeyCode::Numpad8, NamedKey::ArrowUp, KeyCode::ArrowUp),
        (KeyCode::Numpad2, NamedKey::ArrowDown, KeyCode::ArrowDown),
    ] {
        let physical = PhysicalKey::Code(pad);
        assert_eq!(
            navigation::command(physical, &Key::Named(named)),
            Some(command)
        );
        assert_eq!(
            navigation::command(physical, &Key::Character("7".into())),
            Some(pad)
        );
    }
    assert_eq!(
        navigation::command(
            PhysicalKey::Code(KeyCode::KeyD),
            &Key::Character("в".into())
        ),
        Some(KeyCode::KeyD)
    );
}

#[test]
fn dragged_map_keeps_the_clicked_location_in_the_3d_camera() -> Result<()> {
    let mut c = Preview::new(fixture()?, Mode::Split)?.controls;
    let parent = RenderViewport::new(37, 19, 1103, 605)?;
    let vp = Some(parent);
    let view = c.plan.viewport(parent).unwrap();
    let x = f64::from(view.x()) + f64::from(view.width()) * 0.59;
    let y = f64::from(view.y()) + f64::from(view.height()) * 0.47;
    let original = c.navigation.get();
    let point = original.world_at(view, [x, y]).unwrap();
    let click = button(MouseButton::Left, ElementState::Pressed);
    let step = MouseScrollDelta::LineDelta(0.0, 7.0);
    assert!(!c.pointer_event(vp, &wheel(step, TouchPhase::Moved)));
    assert!(!c.pointer_event(vp, &moved(x, y)));
    assert!(!c.pointer_event(vp, &wheel(step, TouchPhase::Cancelled)));
    for offset in [0.0, f64::NAN, f64::INFINITY] {
        let d = MouseScrollDelta::PixelDelta(PhysicalPosition::new(18.0, offset));
        assert!(!c.pointer_event(vp, &wheel(d, TouchPhase::Moved)));
    }
    assert_eq!(c.navigation.get(), original);
    assert!(c.pointer_event(vp, &wheel(step, TouchPhase::Moved)));
    assert!(!c.pointer_event(vp, &button(MouseButton::Right, ElementState::Pressed)));
    assert!(c.pointer_event(vp, &moved(x - 35.25, y + 23.75)));
    assert!(!c.pointer_event(vp, &click));
    assert!(!c.pointer_event(vp, &button(MouseButton::Right, ElementState::Released)));
    assert!(c.pointer_event(vp, &click));
    let orbit = c.orbit.get();
    for (a, b) in orbit.center.into_iter().zip(point) {
        assert!((a - b).abs() < 0.0001, "{a} vs {b}");
    }
    let nav = c.navigation.get();
    c.pointer_event(vp, &moved(50.0, y));
    let pixel = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, 40.0));
    assert!(c.pointer_event(vp, &wheel(pixel, TouchPhase::Moved)));
    assert!(c.orbit.get().zoom > orbit.zoom);
    assert_eq!(c.navigation.get(), nav);
    assert!(c.key(KeyCode::Home));
    assert_eq!(c.navigation.get(), original);
    assert_eq!(c.orbit.get().center, [13.0, 9.0]);
    Ok(())
}

#[test]
fn crossing_the_split_or_losing_focus_cancels_the_drag() -> Result<()> {
    let mut c = Preview::new(fixture()?, Mode::Split)?.controls;
    let parent = RenderViewport::new(0, 0, 1019, 509)?;
    let vp = Some(parent);
    for _ in 0..6 {
        assert!(c.plan_key(parent, KeyCode::NumpadAdd));
    }
    for stop in [
        moved(38.0, 250.0),
        WindowEvent::CursorLeft {
            device_id: DeviceId::dummy(),
        },
        WindowEvent::Focused(false),
        WindowEvent::Resized(PhysicalSize::new(501, 701)),
    ] {
        c.pointer_event(vp, &moved(830.0, 250.0));
        c.pointer_event(vp, &button(MouseButton::Right, ElementState::Pressed));
        assert!(c.panning);
        let before = c.navigation.get();
        assert!(!c.pointer_event(vp, &stop));
        assert!(!c.panning);
        assert!(!c.pointer_event(vp, &button(MouseButton::Left, ElementState::Pressed)));
        assert!(!c.pointer_event(vp, &moved(850.0, 250.0)));
        assert_eq!(c.navigation.get(), before);
    }
    c.pointer_event(vp, &button(MouseButton::Right, ElementState::Pressed));
    c.key(KeyCode::Tab);
    assert!(!c.panning);
    assert!(!c.plan_key(parent, KeyCode::Minus));
    c.key(KeyCode::Tab);
    assert!(c.plan_key(parent, KeyCode::Minus));
    assert!(c.plan_key(parent, KeyCode::ArrowRight));
    assert!(!c.key(KeyCode::ArrowRight));
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn map_navigation_changes_only_plan_pixels_until_focus_and_resets_exactly() -> Result<()> {
    let (w, h) = (1025, 513);
    let mut preview = Preview::new(routed([3, 14], [22, 14])?, Mode::Split)?;
    let mut target = OffscreenRenderer::new(w, h)?;
    let parent = RenderViewport::new(0, 0, w, h)?;
    let edge = preview.controls.plan.viewport(parent).unwrap().x() as usize;
    let initial = preview.capture(&mut target)?;
    for _ in 0..5 {
        assert!(preview.controls.plan_key(parent, KeyCode::Equal));
    }
    assert!(preview.controls.plan_key(parent, KeyCode::KeyD));
    let after = preview.capture(&mut target)?;
    let mut changed = 0;
    for (a, b) in initial
        .chunks_exact(4 * w as usize)
        .zip(after.chunks_exact(4 * w as usize))
    {
        assert!(a[..4 * edge] == b[..4 * edge]);
        changed += a[4 * edge..]
            .chunks_exact(4)
            .zip(b[4 * edge..].chunks_exact(4))
            .filter(|(p, q)| p != q)
            .count();
    }
    eprintln!("Map navigation changed {changed} pixels");
    assert!(changed > 10_000);
    assert!(preview.controls.focus(parent, [810.0, 251.0]).is_some());
    let focused = preview.capture(&mut target)?;
    assert!(after != focused);
    for (a, b) in after
        .chunks_exact(4 * w as usize)
        .zip(focused.chunks_exact(4 * w as usize))
    {
        assert!(a[4 * edge..] == b[4 * edge..]);
    }
    preview.controls.key(KeyCode::Home);
    assert!(preview.capture(&mut target)? == initial);
    Ok(())
}

fn project(c: &Controls, parent: RenderViewport, point: [f32; 3]) -> Result<[f64; 2]> {
    let v = c.volume.viewport(parent).unwrap();
    c.orbit
        .get()
        .camera(c.size, v)
        .world_to_viewport(v, point)?
        .ok_or_else(|| "point outside volume".into())
}

fn separated_floor(name: &str, empty: bool, path: Option<route::Query>) -> Result<map::Map> {
    use yuyib::{assets::ImportSource, tiled::TiledMapImporter};

    let tiles = (0..63)
        .map(|i| {
            if empty || (3..6).contains(&(i % 9)) {
                "0"
            } else {
                "1"
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    let tmx = format!(
        r#"<map orientation="orthogonal" width="9" height="7" tilewidth="32" tileheight="32">
          <tileset firstgid="1" name="tiles" tilewidth="32" tileheight="32" tilecount="2" columns="2">
          <image source="tiles.png" width="64" height="32"/></tileset>
          <layer name="{name}" width="9" height="7"><data encoding="csv">{tiles}</data></layer>
        </map>"#
    );
    let imported = TiledMapImporter::new(map::limits())?
        .import_map(ImportSource::new("gap.tmx", tmx.as_bytes()))?
        .asset;
    let png = include_bytes!("../../../../tools/maps/examples/post07.png");
    map::Map::from_parts(imported, png, path)
}

#[test]
fn missing_floor_excludes_the_same_cells_from_picking_and_navigation() -> Result<()> {
    let path = route::Query {
        start: [1, 3],
        goal: [7, 3],
    };
    assert!(separated_floor("fLoOr", false, Some(path)).is_err());
    let parent = RenderViewport::new(0, 0, 1001, 641)?;
    let mut c = Preview::new(separated_floor("floor", false, None)?, Mode::Split)?.controls;
    for point in [[4.5, 0.0, 3.5], [4.0, 0.0, 3.0]] {
        let gap = project(&c, parent, point)?;
        assert!(
            c.pick_volume(parent, gap).is_none(),
            "floating geometry at {point:?}"
        );
        assert_eq!(c.selected.get(), None);
    }
    for x in [1, 7] {
        let solid = project(&c, parent, [x as f32 + 0.5, 0.0, 3.5])?;
        assert!(c.pick_volume(parent, solid).is_some());
        assert_eq!(c.selected.get(), Some([x, 3]));
    }
    let mut regular =
        Preview::new(separated_floor("decor", false, Some(path))?, Mode::Split)?.controls;
    let center = project(&regular, parent, [4.5, 0.0, 2.5])?;
    assert!(regular.pick_volume(parent, center).is_some());
    assert_eq!(regular.selected.get(), Some([4, 2]));
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn missing_floor_has_no_slab_or_grid_in_either_view() -> Result<()> {
    let (w, h) = (1001, 641);
    let mut gpu = OffscreenRenderer::new(w, h)?;
    let parent = RenderViewport::new(0, 0, w, h)?;
    let mut scene = Preview::new(separated_floor("floor", false, None)?, Mode::Split)?;
    let frame = scene.capture(&mut gpu)?;
    let bg = &frame[..4];
    let sample = |[x, y]: [f64; 2]| {
        let index = 4 * (y as usize * w as usize + x as usize);
        &frame[index..index + 4]
    };
    let plan = scene.controls.plan.viewport(parent).unwrap();
    let center = [plan.x() as f64 + plan.width() as f64 * 0.5, h as f64 * 0.5];
    assert_eq!(sample(center), bg);
    for p in [[4.5, 0.0, 3.5], [4.0, 0.0, 3.0]] {
        assert_eq!(
            sample(project(&scene.controls, parent, p)?),
            bg,
            "gap at {p:?}"
        );
    }
    for x in [1.5, 7.5] {
        assert_ne!(sample(project(&scene.controls, parent, [x, 0.0, 3.5])?), bg);
    }
    let mut blank = Preview::new(separated_floor("floor", true, None)?, Mode::Split)?;
    let pixels = blank.capture(&mut gpu)?;
    assert!(pixels.chunks_exact(4).all(|p| p == bg));
    Ok(())
}

#[test]
fn picking_rendered_geometry_opens_the_corresponding_plan_cell() -> Result<()> {
    let parent = RenderViewport::new(73, 49, 1267, 753)?;
    let mut c = Preview::new(fixture()?, Mode::Volume)?.controls;
    let click = button(MouseButton::Left, ElementState::Pressed);
    assert!(c.pick_volume(parent, [73.5, 49.5]).is_none());
    assert!(c.pick_volume(parent, [0.0, 0.0]).is_none());
    assert!(!c.plan.visible());
    for cell in [
        [3, 3],
        [12, 3],
        [21, 3],
        [8, 8],
        [17, 8],
        [3, 14],
        [12, 14],
        [22, 14],
    ] {
        let [x, z] = cell.map(|v| v as f32 + 0.5);
        let [px, py] = project(&c, parent, [x, 1.55, z])?;
        c.pointer_event(Some(parent), &moved(px, py));
        assert!(c.pointer_event(Some(parent), &click));
        assert!(c.plan.visible());
        assert_eq!(c.selected.get(), Some(cell));
        assert!(c.navigation.get().zoom() >= 4.0);
        let view = c.plan.viewport(parent).unwrap();
        let [a, b] = c
            .navigation
            .get()
            .camera(view)
            .world_to_screen([x, z], [view.width(), view.height()])?;
        assert!(a > 0.0 && b > 0.0 && a < view.width() as f32 && b < view.height() as f32);
        c.key(KeyCode::ArrowRight);
    }
    let wall = project(&c, parent, [4.5, 1.44, 0.5])?;
    assert!(c.pick_volume(parent, wall).is_some());
    assert_eq!(c.selected.get(), Some([4, 0]));
    assert!(c.pick_volume(parent, wall).is_none());
    c.key(KeyCode::Home);
    assert_eq!(c.selected.get(), None);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn projected_beacon_pixels_select_the_matching_tile_and_keep_the_volume_still() -> Result<()> {
    let (w, h) = (1001, 641);
    let mut gpu = OffscreenRenderer::new(w, h)?;
    let parent = RenderViewport::new(0, 0, w, h)?;
    let mut preview = Preview::new(fixture()?, Mode::Split)?;
    let before = preview.capture(&mut gpu)?;
    // Aim at the lit top face, since the centre can project onto a darker side.
    let [x, y] = project(&preview.controls, parent, [12.5, 1.55 + 0.43 / 2.0, 3.5])?;
    let beacon = (y as usize * w as usize + x as usize) * 4;
    assert!(before[beacon] > 140 && before[beacon + 1] > 45 && before[beacon + 2] < 90);
    let pointer = [x.floor() + 0.5, y.floor() + 0.5];
    assert!(preview.controls.pick_volume(parent, pointer).is_some());
    assert_eq!(preview.controls.selected.get(), Some([12, 3]));
    let after = preview.capture(&mut gpu)?;
    let view = preview.controls.plan.viewport(parent).unwrap();
    let nav = preview.controls.navigation.get();
    let mut border = 0;
    for (i, pixel) in after.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w as usize, i / w as usize);
        if x < view.x() as usize {
            assert_eq!(pixel, &before[i * 4..i * 4 + 4]);
        } else if pixel[0] < 50 && pixel[1] > 200 && pixel[2] > 210 {
            let at = [x as f64 + 0.5, y as f64 + 0.5];
            let world = nav.world_at(view, at).expect("selection inside plan");
            assert_eq!(world.map(|v| v.floor() as u32), [12, 3]);
            border += 1;
        }
    }
    eprintln!("Selected tile border pixels {border}");
    assert!(border > 100);
    assert!(after == preview.capture(&mut gpu)?);
    preview.controls.key(KeyCode::Home);
    assert!(before == preview.capture(&mut gpu)?);
    Ok(())
}

#[test]
fn picking_uses_physical_plan_coordinates_and_ignores_borders() -> Result<()> {
    let mut preview = Preview::new(fixture()?, Mode::Split)?;
    let c = &mut preview.controls;
    let parent = RenderViewport::new(37, 19, 1103, 605)?;
    let right = c.plan.viewport(parent).unwrap();
    let x = f64::from(right.x()) + f64::from(right.width()) / 2.0;
    let y = f64::from(right.y()) + f64::from(right.height()) / 2.0;
    assert!(c.focus(parent, [50.0, y]).is_none());
    assert!(c.focus(parent, [x, 20.0]).is_none());
    assert!(c.focus(parent, [x + 38.0, y]).is_some());
    assert!(c.orbit.get().center[0] > 15.0);
    assert!((c.orbit.get().center[1] - 9.0).abs() < 0.001);
    c.key(KeyCode::Home);
    assert_eq!(c.orbit.get().center, [13.0, 9.0]);
    c.key(KeyCode::Tab);
    assert!(!c.plan.visible());
    assert_eq!(c.volume.viewport(parent), Some(parent));
    c.key(KeyCode::Tab);
    assert!(!c.volume.visible());
    assert_eq!(c.plan.viewport(parent), Some(parent));
    assert!(c.focus(parent, [588.5, 321.5]).is_some());
    assert_eq!(c.plan.viewport(parent), Some(right));
    assert!(c.volume.visible());
    Ok(())
}

#[test]
fn rectangle_partition_preserves_every_solid_cell_once() {
    for bits in 0..4096 {
        let input: Vec<bool> = (0..12).map(|i| (bits >> i) & 1 == 1).collect();
        let mut output = [false; 12];
        for [x, z, w, h] in map::rectangles(input.clone(), 4) {
            assert!(x + w <= 4 && z + h <= 3 && w > 0 && h > 0);
            for row in z..z + h {
                for col in x..x + w {
                    assert!(!std::mem::replace(&mut output[row * 4 + col], true));
                }
            }
        }
        assert_eq!(input, output);
    }
}

#[test]
fn display_transfer_keeps_alpha_linear() {
    let mut pixels = [0, 128, 255, 97];
    display_pixels(&mut pixels);
    assert_eq!(pixels, [0, 188, 255, 97]);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn pbr_keeps_distinct_transforms_and_colors_until_submit() -> Result<()> {
    use yuyib::{
        assets::Assets,
        game_3d::{Model3d, Transform3d},
        model::{Material, Model},
        render_3d::Game3dShading,
    };
    let mut assets = Assets::new();
    let mut world = World::new();
    for (x, color) in [(-0.75, [1.0, 0.0, 0.0]), (0.75, [0.0, 1.0, 0.0])] {
        let mut model = Model::cube(0.39)?;
        let material = model.add_material(
            Material::new()
                .with_base_color_factor([0.0, 0.0, 0.0, 1.0])
                .with_emissive_factor(color),
        )?;
        model.set_primitive_material(0, 0, material)?;
        world.spawn((
            Model3d::new(assets.insert(model)),
            Transform3d::from_translation([x, 0.0, 0.0]),
        ));
    }
    let scene = Game3dScene::new(
        ".",
        Game3dSceneConfig::default().with_shading(Game3dShading::Pbr),
    )?;
    let mut layers = ViewLayers::default();
    layers.add("objects", ViewRect::FULL, SceneView3d::new(scene, assets))?;
    let mut target = OffscreenRenderer::new(192, 96)?;
    for _ in 0..2 {
        let mut result = Ok(());
        let image = target.render_and_capture_rgba8(CLEAR, |frame| {
            result = layers
                .prepare(&mut world, frame.viewport())
                .and_then(|()| layers.draw(frame));
        })?;
        result?;
        for (c, x) in [75, 117].into_iter().enumerate() {
            let at = (48 * 192 + x) * 4;
            let pixel = &image.pixels()[at..at + 3];
            assert!(
                pixel[c] > 110 && pixel[1 - c] < 30,
                "pixel at {x} is {pixel:?}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn on_demand_views_drain_uploads_without_spinning_on_a_full_cache() -> Result<()> {
    use yuyib::{
        assets::Assets,
        game_2d::{Game2dScene, Game2dSceneConfig, TextureCacheConfig2d},
        image::{DecodePolicy, decode_bytes},
    };
    let mut gpu = OffscreenRenderer::new(72, 48)?;
    let png = encode_png_rgba8(1, 1, &[255; 4])?;
    for (capacity, expected) in [(3, [true, true, false]), (2, [true, false, false])] {
        let mut scene = Game2dScene::new(Game2dSceneConfig {
            texture_cache: TextureCacheConfig2d::new(capacity, 12, 4)?,
            ..Default::default()
        });
        let mut textures = Assets::new();
        for _ in 0..3 {
            let image = decode_bytes(&png, DecodePolicy::default())?;
            let texture = textures.insert(image.texture().clone());
            scene.queue_texture(texture, image)?;
        }
        let mut layers = ViewLayers::default();
        let view = layers.add("plan", ViewRect::FULL, SceneView2d::new(scene))?;
        let mut world = World::new();
        for (visible, requested) in [
            (true, expected[0]),
            (false, false),
            (true, expected[1]),
            (true, expected[2]),
        ] {
            view.set_visible(visible);
            let mut draw = Ok(());
            gpu.render_frame(CLEAR, |frame| {
                draw = layers
                    .prepare(&mut world, frame.viewport())
                    .and_then(|()| layers.draw(frame));
            });
            draw?;
            assert_eq!(layers.needs_redraw(), requested);
        }
    }
    Ok(())
}
