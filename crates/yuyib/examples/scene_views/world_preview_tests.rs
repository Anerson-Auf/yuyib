use super::*;
use crate::world_file::load;
use std::path::Path;
use yuyib::platform::winit::keyboard::{Key, NamedKey, PhysicalKey};

fn example() -> &'static Path {
    Path::new("../../tools/maps/examples/levels.yworld")
}

fn plan_point(controls: &Controls, view: RenderViewport, cell: [u32; 2]) -> Result<[f64; 2]> {
    let v = controls.plan.viewport(view).unwrap();
    let [x, y] = controls
        .navigation
        .get()
        .camera(v)
        .world_to_screen(cell.map(|c| c as f32 + 0.5), [v.width(), v.height()])?;
    Ok([
        f64::from(v.x()) + f64::from(x),
        f64::from(v.y()) + f64::from(y),
    ])
}

fn volume_point(c: &Controls, view: RenderViewport, cell: [u32; 2]) -> Result<[f64; 2]> {
    let v = c.volume.viewport(view).unwrap();
    let [x, z] = cell.map(|n| n as f32 + 0.5);
    c.orbit
        .get()
        .camera(c.size, v)
        .world_to_viewport(v, [x, 0.105, z])?
        .ok_or_else(|| "exit outside 3D viewport".into())
}

#[test]
fn the_cursor_preserves_the_mode_and_rewinds_one_way_transfers_for_inspection() -> Result<()> {
    let vp = RenderViewport::new(73, 9, 1001, 641)?;
    for mode in [Mode::Split, Mode::Volume, Mode::Plan] {
        let mut scene = WorldPreview::new(load(example(), None, &[])?, mode)?;
        assert!(scene.start(Some(36)).is_err());
        let p = &mut scene.pages;
        assert!(!p.change(KeyCode::Space, None));
        assert_eq!(p.step, None);
        for i in 0..=35 {
            assert!(p.change(KeyCode::Space, Some(vp)));
            let (level, cell) = p.route[i];
            assert_eq!(p.step, Some(i));
            assert_eq!(p.current, level);
            let c = &p.floors[level].controls;
            assert!(c.mode == mode);
            assert_eq!(c.selected.get(), Some(cell));
            assert_eq!(c.orbit.get().center, cell.map(|n| n as f32 + 0.5));
            if i == 32 {
                assert_eq!((level, cell), (1, [10, 5]));
                assert!(!p.change(KeyCode::Enter, Some(vp)));
            }
        }
        assert!(!p.change(KeyCode::Space, Some(vp)));
        assert!(p.title().contains("35 / 35  (13, 5)"));
        for i in (0..35).rev() {
            assert!(p.change(KeyCode::Backspace, Some(vp)));
            assert_eq!(p.step, Some(i));
            if i == 31 {
                assert_eq!(p.current, 0);
                assert_eq!(p.selected_exit(), Some((1, [10, 5])));
            }
        }
        assert!(!p.change(KeyCode::Backspace, Some(vp)));
        assert!(p.change(KeyCode::PageDown, Some(vp)));
        assert_eq!(p.step, None);
        assert!(p.change(KeyCode::Backspace, Some(vp)));
        assert_eq!(p.step, Some(35));
        assert!(p.seek(3, vp));
        assert!(p.change(KeyCode::Enter, Some(vp)));
        assert_eq!(p.step, None);
        assert_eq!(p.current, 0);
    }
    Ok(())
}

#[test]
fn no_trip_and_a_zero_step_trip_are_distinct() -> Result<()> {
    let vp = RenderViewport::new(0, 0, 600, 400)?;
    let mut scene = WorldPreview::new(load(example(), None, &[])?, Mode::Split)?;
    scene.pages.route.clear();
    assert!(scene.start(Some(0)).is_err());
    assert!(!scene.pages.change(KeyCode::Space, Some(vp)));
    assert!(!scene.pages.change(KeyCode::Backspace, Some(vp)));
    scene.pages.route.push((1, [3, 5]));
    scene.start(Some(0))?;
    assert_eq!(scene.pages.step, Some(0));
    assert!(!scene.pages.change(KeyCode::Space, Some(vp)));
    assert!(!scene.pages.change(KeyCode::Backspace, Some(vp)));
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn both_cameras_mark_the_same_step_and_return_to_identical_pixels() -> Result<()> {
    let mut scene = WorldPreview::new(load(example(), None, &[])?, Mode::Split)?;
    let (w, h) = (1001, 641);
    let vp = RenderViewport::new(0, 0, w, h)?;
    let mut gpu = OffscreenRenderer::new(w, h)?;
    assert!(scene.pages.seek(3, vp));
    let before = scene.capture(&mut gpu)?;
    assert!(scene.pages.change(KeyCode::Space, Some(vp)));
    let marked = scene.capture(&mut gpu)?;
    let c = &scene.pages.floors[0].controls;
    let split = c.plan.viewport(vp).unwrap().x() as usize;
    assert_eq!(c.selected.replace(None), Some([4, 14]));
    let plain = scene.capture(&mut gpu)?;
    let mut cyan = [0; 2];
    for (i, (a, b)) in marked
        .chunks_exact(4)
        .zip(plain.chunks_exact(4))
        .enumerate()
    {
        if a != b && a[0] < 50 && a[1] > 120 && a[2] > 135 {
            cyan[usize::from(i % w as usize >= split)] += 1;
        }
    }
    eprintln!("Route outline pixels {cyan:?}");
    assert!(cyan.iter().all(|n| *n > 40), "{cyan:?}");
    assert!(scene.pages.change(KeyCode::Backspace, Some(vp)));
    assert!(before == scene.capture(&mut gpu)?);
    assert!(scene.pages.change(KeyCode::Space, Some(vp)));
    assert!(marked == scene.capture(&mut gpu)?);
    Ok(())
}

#[test]
fn choose_initial_level_and_keep_each_floors_cameras_on_its_page() -> Result<()> {
    assert!(load(example(), Some("Missing"), &[]).is_err());
    let mut scene = WorldPreview::new(load(example(), Some("Тоннель"), &[])?, Mode::Volume)?;
    let vp = RenderViewport::new(73, 5, 1001, 641)?;
    let p = &mut scene.pages;
    assert_eq!(p.current, 0);
    assert!(!p.change(KeyCode::PageDown, Some(vp)));
    let c = &mut p.floors[0].controls;
    c.show(Mode::Plan);
    assert!(c.plan_key(vp, KeyCode::Equal));
    c.pointer = Some([483.0, 212.0]);
    c.panning = true;
    let zoom = c.navigation.get().zoom();
    assert!(p.change(KeyCode::PageUp, Some(vp)));
    assert!(!p.change(KeyCode::PageUp, Some(vp)));
    assert!(!p.floors[0].controls.panning);
    assert_eq!(p.floors[1].controls.pointer, Some([483.0, 212.0]));
    assert!(p.floors[1].controls.mode == Mode::Volume);
    assert!(p.floors[1].controls.key(KeyCode::ArrowRight));
    assert!(p.change(KeyCode::PageDown, Some(vp)));
    assert!(p.floors[0].controls.mode == Mode::Plan);
    assert_eq!(p.floors[0].controls.navigation.get().zoom(), zoom);
    assert_eq!(p.floors[0].controls.orbit.get().angle, 0.49);
    for (physical, named, command) in [
        (KeyCode::Numpad9, NamedKey::PageUp, KeyCode::PageUp),
        (KeyCode::Numpad3, NamedKey::PageDown, KeyCode::PageDown),
        (KeyCode::NumpadEnter, NamedKey::Enter, KeyCode::Enter),
        (KeyCode::NumpadEnter, NamedKey::Space, KeyCode::Space),
        (
            KeyCode::NumpadEnter,
            NamedKey::Backspace,
            KeyCode::Backspace,
        ),
    ] {
        assert_eq!(
            navigation::command(PhysicalKey::Code(physical), &Key::Named(named)),
            Some(command)
        );
    }
    Ok(())
}

#[test]
fn plan_clicks_follow_links_in_the_declared_direction_only() -> Result<()> {
    let mut scene = WorldPreview::new(load(example(), None, &[])?, Mode::Plan)?;
    let p = &mut scene.pages;
    let vp = RenderViewport::new(81, 27, 1001, 641)?;
    assert_eq!(p.current, 1);
    assert_eq!(p.route.len(), 36);
    assert!(!p.change(KeyCode::Enter, Some(vp)));
    let c = &mut p.floors[1].controls;
    let exit = plan_point(c, vp, [6, 5])?;
    assert!(c.focus(vp, exit).is_some());
    assert!(c.mode == Mode::Split);
    assert_eq!(p.selected_exit(), Some((0, [4, 14])));
    assert!(p.title().contains("Тоннель (4, 14)"));
    assert!(!p.change(KeyCode::Enter, None));
    assert!(p.change(KeyCode::Enter, Some(vp)));
    assert_eq!(p.current, 0);
    let c = &p.floors[0].controls;
    assert!(c.mode == Mode::Split);
    assert_eq!(c.orbit.get().center, [4.5, 14.5]);
    assert!(c.navigation.get().zoom() >= 4.);
    assert_eq!(c.selected.get(), Some([4, 14]));
    assert!(p.change(KeyCode::Enter, Some(vp)));
    assert_eq!(p.current, 1);
    assert!(p.change(KeyCode::Enter, Some(vp)));
    let c = &mut p.floors[0].controls;
    c.key(KeyCode::Home);
    let to_upper = plan_point(c, vp, [21, 14])?;
    assert!(c.focus(vp, to_upper).is_some());
    assert!(p.change(KeyCode::Enter, Some(vp)));
    assert_eq!(p.current, 1);
    assert_eq!(p.floors[1].controls.selected.get(), Some([10, 5]));
    assert!(!p.change(KeyCode::Enter, Some(vp)));
    let c = &mut p.floors[1].controls;
    let ordinary = plan_point(c, vp, [11, 5])?;
    assert!(c.focus(vp, ordinary).is_some());
    assert_eq!(c.selected.get(), None);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn both_cameras_draw_the_active_route_and_follow_a_visible_exit() -> Result<()> {
    let mut scene = WorldPreview::new(load(example(), None, &[])?, Mode::Split)?;
    let (w, h) = (1001, 641);
    let vp = RenderViewport::new(0, 0, w, h)?;
    let mut target = OffscreenRenderer::new(w, h)?;
    let upper = scene.capture(&mut target)?;
    let c = &scene.pages.floors[1].controls;
    let split = c.plan.viewport(vp).unwrap().x() as usize;
    let pick = volume_point(c, vp, [6, 5])?;
    let pin = plan_point(c, vp, [6, 5])?;
    let arrival = plan_point(c, vp, [10, 5])?;
    let at = |[x, y]: [f64; 2]| upper.as_chunks::<4>().0[y as usize * w as usize + x as usize];
    for blue in [at(pin), at(pick)] {
        assert!(
            blue[2] > 130 && blue[0] < 32 && blue[1] < blue[2],
            "{blue:?}"
        );
    }
    let purple = at(arrival);
    assert!(
        purple[0] > 100 && purple[1] < 65 && purple[2] > 200,
        "{purple:?}"
    );
    assert!(scene.pages.change(KeyCode::PageDown, Some(vp)));
    let lower = scene.capture(&mut target)?;
    assert!(upper != lower);
    for pixels in [&upper, &lower] {
        let mut green = [0; 2];
        for (index, &[r, g, b, _]) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if g > 120 && g > b && r < 32 {
                green[usize::from(index % w as usize >= split)] += 1;
            }
        }
        assert!(green.iter().all(|n| *n > 30), "{green:?}");
        eprintln!("Active route pixels {green:?}");
    }
    assert!(scene.pages.change(KeyCode::PageUp, Some(vp)));
    assert!(scene.capture(&mut target)? == upper);
    let c = &mut scene.pages.floors[1].controls;
    let center = pick.map(|v| v.floor() + 0.5);
    assert!(c.pick_volume(vp, center).is_some());
    assert_eq!(c.selected.get(), Some([6, 5]));
    assert!(scene.pages.change(KeyCode::Enter, Some(vp)));
    let landing = scene.capture(&mut target)?;
    assert!(landing != lower);
    assert_eq!(scene.pages.floors[0].controls.selected.get(), Some([4, 14]));
    assert!(scene.pages.change(KeyCode::Enter, Some(vp)));
    assert!(scene.pages.floors[1].controls.key(KeyCode::Home));
    assert!(scene.capture(&mut target)? == upper);
    Ok(())
}

#[test]
fn closing_an_exit_prevents_manual_transfer_and_does_not_change_the_source() -> Result<()> {
    use yuyib::profile_2d::world_file::Address;
    let vp = RenderViewport::new(0, 0, 1001, 641)?;
    let blocked = [Address::parse("Тоннель", "4,14")?];
    let mut scene = WorldPreview::new(load(example(), None, &blocked)?, Mode::Split)?;
    assert!(scene.pages.title().contains("Маршрут перекрыт"));
    assert!(scene.start(Some(0)).is_err());
    assert!(!scene.pages.change(KeyCode::Space, Some(vp)));
    scene.pages.floors[1].controls.selected.set(Some([6, 5]));
    assert!(!scene.pages.change(KeyCode::Enter, Some(vp)));
    assert!(scene.pages.change(KeyCode::PageDown, Some(vp)));
    scene.pages.floors[0].controls.selected.set(Some([4, 14]));
    assert!(!scene.pages.change(KeyCode::Enter, Some(vp)));
    scene.pages.floors[0].controls.selected.set(Some([21, 14]));
    assert!(scene.pages.change(KeyCode::Enter, Some(vp)));
    assert_eq!(scene.pages.current, 1);

    let detour = [Address::parse("Верх", "4,5")?];
    let mut other = WorldPreview::new(load(example(), None, &detour)?, Mode::Plan)?;
    assert!(!other.pages.blocked_route);
    assert_eq!(other.pages.route.len(), 38);
    assert!(!other.pages.route.contains(&(1, [4, 5])));
    assert!(other.pages.seek(6, vp));
    assert_eq!(other.pages.current, 0);
    assert_eq!(other.pages.floors[0].controls.selected.get(), Some([4, 14]));
    assert_eq!(load(example(), None, &[])?.route.len(), 36);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn both_views_render_the_closed_exit_and_drop_the_stale_route() -> Result<()> {
    use yuyib::profile_2d::world_file::Address;
    let blocked = [Address::parse("Верх", "6,5")?];
    let mut scene = WorldPreview::new(load(example(), None, &blocked)?, Mode::Split)?;
    let (w, h) = (1001, 641);
    let vp = RenderViewport::new(0, 0, w, h)?;
    let mut gpu = OffscreenRenderer::new(w, h)?;
    let image = scene.capture(&mut gpu)?;
    let c = &scene.pages.floors[1].controls;
    let plan = plan_point(c, vp, [6, 5])?;
    let v = c.volume.viewport(vp).unwrap();
    let volume = c
        .orbit
        .get()
        .camera(c.size, v)
        .world_to_viewport(v, [6.5, 0.41, 5.5])?
        .ok_or("closure outside view")?;
    let mut red = [0; 2];
    let mut green = 0;
    for (i, &[r, g, b, _]) in image.as_chunks::<4>().0.iter().enumerate() {
        let x = (i % w as usize) as f64;
        let y = (i / w as usize) as f64;
        if r > 130 && g < 55 && b < 55 {
            for (counter, [cx, cy]) in red.iter_mut().zip([volume, plan]) {
                if (x - cx).abs() <= 20.0 && (y - cy).abs() <= 20.0 {
                    *counter += 1;
                }
            }
        }
        green += usize::from(g > 120 && g > b && r < 32);
    }
    for [x, y] in [volume, plan] {
        let stripe = image.as_chunks::<4>().0[y as usize * w as usize + x as usize];
        assert!(stripe[..3].iter().all(|&v| v > 140), "{stripe:?}");
    }
    assert!(red.iter().all(|&n| n > 30), "{red:?}");
    assert_eq!(green, 0);
    eprintln!("Closed exit pixels {red:?}, obsolete route pixels {green}");
    assert!(scene.pages.change(KeyCode::PageDown, Some(vp)));
    assert!(scene.capture(&mut gpu)? != image);
    assert!(scene.pages.change(KeyCode::PageUp, Some(vp)));
    assert!(scene.capture(&mut gpu)? == image);
    Ok(())
}
