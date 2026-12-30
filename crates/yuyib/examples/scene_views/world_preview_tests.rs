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
fn choose_initial_level_and_keep_each_floors_cameras_on_its_page() -> Result<()> {
    assert!(load(example(), Some("Missing")).is_err());
    let mut scene = WorldPreview::new(load(example(), Some("Тоннель"))?, Mode::Volume)?;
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
    let mut scene = WorldPreview::new(load(example(), None)?, Mode::Plan)?;
    let p = &mut scene.pages;
    let vp = RenderViewport::new(81, 27, 1001, 641)?;
    assert_eq!(p.current, 1);
    assert_eq!(p.steps, Some(35));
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
    let mut scene = WorldPreview::new(load(example(), None)?, Mode::Split)?;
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
