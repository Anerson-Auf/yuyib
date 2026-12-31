use super::*;

const ICON: UiImageId = UiImageId::new(1);

fn single(x: u32, y: u32) -> Region {
    Region {
        left: x,
        top: y,
        width: 1,
        height: 1,
    }
}

#[test]
fn arbitrary_clusters_are_bounded_cover_every_point_and_never_cost_more_than_the_union() {
    // Includes sparse corners, one-pixel strips, dense areas, duplicates,
    // a large cloud and far more disconnected points than the queue cap.
    for [width, height] in [
        [1, 1],
        [1, 4096],
        [4096, 1],
        [8, 8],
        [421, 333],
        [4096, 4096],
    ] {
        let mut seed = 41_u32;
        let mut sample = |size: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % size
        };
        let mut points = Vec::new();
        let mut damage = Damage::default();
        for n in 1..=1000 {
            let p = single(sample(width), sample(height));
            points.push(p);
            damage.extend(p);
            if [1, 2, 8, 10, 64, 500, 1000].contains(&n) {
                let plan = damage.clone().compact();
                let bounds = points.iter().copied().reduce(Region::union).unwrap();
                assert!(plan.bytes() <= bounds.len());
                assert!((1..=MAX_REGIONS).contains(&plan.regions().len()));
                for &point in &points {
                    assert!(
                        plan.regions()
                            .iter()
                            .any(|&r| r.union(point).len() == r.len())
                    );
                }
            }
        }
    }
}

#[test]
fn palette_edits_are_validated_as_a_unit_and_do_not_spend_history_on_noops() {
    let images = UiImages::default();
    let size = Size::new(3, 2);
    let at = Point::new(2, 1);
    let red = [255, 0, 0, 255];
    let gold = [255, 195, 32, 255];
    let set = |edits: &[(Point, [u8; 4])]| images.patch_pixels_rgba8(ICON, edits);
    assert_eq!(set(&[]), Err(UiImageError::Missing(ICON)));
    images.insert_rgba8(ICON, size, &[0; 24]).unwrap();
    assert_eq!(set(&[]), Ok(0));
    for bad in [
        Point::new(-1, 1),
        Point::new(3, 0),
        Point::new(1, 2),
        Point::new(0, i32::MAX),
    ] {
        assert!(matches!(
            set(&[(at, red), (bad, gold)]),
            Err(UiImageError::InvalidRegion { id: ICON, bounds, .. }) if bounds.origin == bad
        ));
    }
    assert_eq!(set(&[(at, [0; 4])]), Ok(0));
    assert_eq!(set(&[(at, red), (at, red), (at, gold)]), Ok(2));
    assert_eq!(set(&[(at, gold)]), Ok(0));
    let catalog = images.sources.borrow();
    let source = &catalog.entries[&ICON];
    assert_eq!(source.history.revision, 1);
    assert_eq!(&source.pixels[..20], &[0; 20]);
    assert_eq!(&source.pixels[20..], &gold);
}

#[test]
fn hundreds_of_cells_share_one_revision_and_disjoint_islands_stay_separate() {
    let images = UiImages::default();
    let width = 1024;
    images
        .insert_rgba8(ICON, Size::new(width, width), &vec![0; 4 * 1024 * 1024])
        .unwrap();
    let mut edits = Vec::new();
    for y in 0..16 {
        for x in 0..16 {
            for origin in [0, 1008] {
                edits.push((Point::new(origin + x, origin + y), [0, 123, 80, 255]));
            }
        }
    }
    assert_eq!(images.patch_pixels_rgba8(ICON, &edits), Ok(512));
    for _ in 0..32 {
        assert_eq!(images.patch_pixels_rgba8(ICON, &edits), Ok(0));
    }
    let catalog = images.sources.borrow();
    let history = &catalog.entries[&ICON].history;
    assert_eq!(history.revision, 1);
    let plan = history.since(0).unwrap();
    assert_eq!(plan.regions().len(), 2);
    assert_eq!(plan.bytes(), 512 * 4);
    assert!(history.since(1).is_none());
    assert!(history.since(2).is_none());
}
