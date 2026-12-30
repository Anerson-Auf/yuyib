use super::Result;
use super::street::{FAR, H, N, NEAR, PIXEL, Picture, Street, W, dual, views};
use yuyib_game_3d::Transform3d;
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{DirectionalShadowPolicy, shadow_coverage_contains};

fn red(pic: &Picture, dx: i32, dz: i32, x: f32) -> u8 {
    let col = W as i32 / 2 + (x / PIXEL).floor() as i32 - dx;
    pic.line(0, (H as i32 / 2 - dz) as usize)[col as usize][0]
}

// Вдоль дороги ищем один сплошной силуэт заданной ширины. Отсчёт в
// координатах мира, камера за шаг проходит ровно один пиксель.
fn silhouette(pic: &Picture, step: i32, x: f32) {
    let mut width = 0;
    let mut starts = 0;
    let mut inside = false;
    for offset in -24..24 {
        let dark = red(pic, step, 0, x + offset as f32 * PIXEL) < 78;
        starts += usize::from(dark && !inside);
        width += usize::from(dark);
        inside = dark;
    }
    assert_eq!(starts, 1, "split or missing shadow at {x} on step {step}");
    assert!(
        (14..=18).contains(&width),
        "width={width} at {x} on step {step}"
    );
}

fn independent(
    scene: &mut Street,
    target: &mut OffscreenRenderer,
    step: i32,
    combined: &Picture,
) -> Result<()> {
    for cam in 0..2 {
        let one = scene.capture(target, views(step), &[cam])?;
        assert!(
            one.view(cam) == combined.view(cam),
            "view {cam} overwritten at {step}"
        );
        assert_eq!(one.matrices[cam], combined.matrices[cam]);
        let stats = &combined.stats[cam];
        assert!(stats.used_scene_light && stats.directional_lights == 1);
        assert_eq!(stats.shadow.render_passes, 2);
        assert_eq!(stats.shadow.draw_calls, 4);
    }
    Ok(())
}

pub(super) fn motion(target: &mut OffscreenRenderer, textured: bool) -> Result<()> {
    let mut street = Street::new(dual()?, textured)?;
    let mut single = Street::new(DirectionalShadowPolicy::street_city(), textured)?;
    let near = single.capture(target, views(0), &[0, 1])?;
    let first = street.capture(target, views(0), &[0, 1])?;
    assert_eq!(near.stats[0].shadow.render_passes, 1);
    assert!(first.stats[0].frustum.culled_draws >= 3);
    assert!(red(&near, 0, 0, 12.) < 30);
    assert!(red(&near, 0, 0, -12.) > 130 && red(&near, 0, 0, 82.) > 130);
    assert!(red(&first, 0, 0, 128.) > 130);
    assert_ne!(first.matrices[0], first.matrices[1]);
    let darker = [0, 1].map(|i| {
        near.view(i)
            .as_chunks::<4>()
            .0
            .iter()
            .zip(first.view(i).as_chunks::<4>().0)
            .filter(|(a, b)| a[0].saturating_sub(b[0]) > 25)
            .count()
    });
    println!("textured={textured} darker_pixels={darker:?}");
    assert!(darker.iter().all(|n| *n > 100), "missing shadow in a view");
    street
        .scene
        .set_directional_shadow(DirectionalShadowPolicy::street_city());
    let restored = street.capture(target, views(0), &[1, 0])?;
    assert_eq!(restored.stats[0].shadow.render_passes, 1);
    assert!(restored.rgba == near.rgba);
    street.scene.set_directional_shadow(dual()?);
    let again = street.capture(target, views(0), &[1, 0])?;
    assert!(again.rgba == first.rgba);
    let mut drift = [0f32; 2];
    let mut dark = 0u8;
    let mut detail = 0u8;
    let mut jitter = 0u8;
    let mut last: Option<[u8; 48]> = None;
    let mut seam = 0;
    let mut outer = 0;
    let mut last_border = None;
    for step in -24..=64 {
        let order = if step % 2 == 0 { [0, 1] } else { [1, 0] };
        let c = street.capture(target, views(step), &order)?;
        if matches!(step, -23 | 0 | 24) {
            independent(&mut street, target, step, &c)?;
        }
        for cam in 0..2 {
            for (layer, err) in drift.iter_mut().enumerate() {
                for axis in [12, 13] {
                    let delta = (c.matrices[cam][layer][axis] - first.matrices[cam][layer][axis])
                        * (N / 2) as f32;
                    *err = err.max((delta - delta.round()).abs());
                }
            }
        }
        for x in [0., 12., -12., NEAR[0], 82.] {
            silhouette(&c, step, x);
            dark = dark.max(red(&c, step, 0, x));
        }
        let edge = std::array::from_fn(|i| red(&c, step, 0, NEAR[0] + (i as f32 - 24.) * PIXEL));
        if let Some(prev) = last {
            for (a, b) in edge.into_iter().zip(prev) {
                seam = seam.max(a.abs_diff(b));
            }
        }
        last = Some(edge);
        let border = red(&c, step, 0, FAR[0]);
        if let Some(prev) = last_border {
            outer = outer.max(border.abs_diff(prev));
            assert!(
                border <= prev.saturating_add(1),
                "outer shadow duplicated at {step}"
            );
        } else {
            assert!(border > 130);
        }
        last_border = Some(border);
        if step == 64 {
            assert!(border < 30);
            for cam in 0..2 {
                for layer in 0..2 {
                    assert_ne!(first.matrices[cam][layer][12], c.matrices[cam][layer][12]);
                }
            }
        }
        for i in -24..24 {
            let at = i as f32 * PIXEL;
            detail = detail.max(red(&near, 0, 0, at).abs_diff(red(&c, step, 0, at)));
            jitter = jitter.max(red(&first, 0, 0, 82. + at).abs_diff(red(&c, step, 0, 82. + at)));
        }
    }
    // Передняя плоскость ближнего объёма проходит сквозь плиту толщиной 12,5 см.
    let mut depth = 0;
    let mut depth_edge = 0;
    let mut depth_change = 0;
    let mut initial = None;
    let mut previous: Option<[u8; 48]> = None;
    for step in -24..=72 {
        let mut camera = views(0);
        camera[0].target[2] = step as f32 * PIXEL;
        camera[0].position[2] = camera[0].target[2];
        let c = street.capture(target, camera, &[0])?;
        depth = depth.max(red(&c, 0, step, -24.0));
        let line = std::array::from_fn(|i| red(&c, 0, step, -24. + (i as f32 - 24.) * PIXEL));
        let baseline = initial.get_or_insert(line);
        for (a, b) in line.into_iter().zip(*baseline) {
            depth_change = depth_change.max(a.abs_diff(b));
        }
        if let Some(prev) = previous {
            for (a, b) in line.into_iter().zip(prev) {
                depth_edge = depth_edge.max(a.abs_diff(b));
            }
        }
        previous = Some(line);
    }
    println!(
        "textured={textured} texel_error={drift:?} dark_max={dark} near_error={detail} far_jitter={jitter} seam={seam} outer={outer} depth_max={depth} depth_edge={depth_edge} depth_change={depth_change} culled={}",
        first.stats[0].frustum.culled_draws
    );
    assert!(
        drift.iter().all(|d| *d < 0.001),
        "fractional light-grid movement"
    );
    assert!(dark < 30 && detail <= 2 && jitter <= 2 && seam <= 10 && outer <= 10);
    assert!(depth < 30, "occluder lost at the depth boundary");
    assert!(depth_change > 20, "depth sweep did not change cascades");
    assert!(depth_edge <= 10, "hard switch at the depth boundary");
    Ok(())
}

pub(super) fn borders(target: &mut OffscreenRenderer, textured: bool) -> Result<()> {
    let mut cameras = [views(0)[0]; 2];
    cameras[1].up = [1., 0., 0.];
    // Над камерой сплошная крыша. Тень покрывает все четыре края обеих карт.
    let slab = Transform3d::from_translation([0., 30., 0.]).with_scale([320., 0.5, 320.]);
    let mut covered = Street::overhead(textured, [0., -1., 0.], Some(slab))?;
    let mut open = Street::overhead(textured, [0., -1., 0.], None)?;
    let roof = covered.capture(target, cameras, &[0, 1])?;
    let lit = open.capture(target, cameras, &[1, 0])?;
    let radius = W as usize / 2;
    let mut max_jump = 0;
    let mut ramp = [0; 4];
    for (side, count) in ramp.iter_mut().enumerate() {
        let cam = side / 2;
        let row = roof.line(cam, H as usize / 2);
        let reference = lit.line(cam, H as usize / 2);
        let mut prev = row[radius][0];
        for i in 0..radius {
            let x = if side % 2 == 0 {
                radius + i
            } else {
                radius - i - 1
            };
            let distance = (i as f32 + 0.5) * PIXEL;
            let value = row[x][0];
            assert!(reference[x][0] > 130);
            if distance <= FAR[0] - 7.5 {
                assert!(value < 30, "light leak on side {side} at {distance}");
            } else if distance >= FAR[0] - 1.5 * (2. * FAR[0] / N as f32) {
                assert_eq!(
                    row[x], reference[x],
                    "clamped border on side {side} at {distance}"
                );
            } else {
                *count += i32::from(value > 30 && value.saturating_add(10) < reference[x][0]);
            }
            assert!(
                value.saturating_add(1) >= prev,
                "duplicate edge at {distance}"
            );
            max_jump = max_jump.max(value.abs_diff(prev));
            prev = value;
        }
    }
    println!("textured={textured} edge_steps={ramp:?} edge_max_delta={max_jump}");
    assert!(ramp.iter().all(|count| *count > 20) && max_jump <= 8);

    // Центр блока лежит за пределами 120 м в мире, но луч приходит в центр дороги.
    let caster = [139.5, 62., 0.];
    let config = dual()?.config_for_camera(cameras[0])?;
    assert!(shadow_coverage_contains(caster, config, 0.));
    let cube = Transform3d::from_translation(caster).with_scale([4.; 3]);
    let mut low_sun = Street::overhead(textured, [-0.9, -0.4, 0.], Some(cube))?;
    let shade = low_sun.capture(target, cameras, &[0])?;
    let under = red(&shade, 0, 0, 0.);
    let outside = red(&shade, 0, 0, 12.);
    println!("oblique_shadow={under} oblique_lit={outside}");
    assert_eq!(shade.stats[0].frustum.culled_draws, 1);
    assert!(under < 30 && outside > 65);
    Ok(())
}
