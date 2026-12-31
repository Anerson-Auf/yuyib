//! Public UI-only facade. Keep this usable without the desktop or 3D presets.
#![cfg(feature = "ui")]

use std::num::NonZeroU32;
use yuyib::{
    prelude::{ApplicationUi, UiDpiPolicy, WinitUiAdapter},
    ui::{
        Size, WidgetId,
        components::{ListKeys, Navigation, UniformList, button, column},
    },
};

#[test]
fn keyboard_chart_and_pixel_edits_need_only_the_ui_feature()
-> Result<(), Box<dyn std::error::Error>> {
    use yuyib::{
        prelude::{CaptionAlign, CaptionStyle, Minimap},
        ui::{Point, Rect, UiImageId, Widget},
        ui_render::UiImages,
    };

    let panel = WidgetId::from_key("overview");
    let mut map = Minimap::new(panel.child("grid"), [4, 2]).unwrap();
    assert!(map.navigate(Navigation::End));
    assert!(map.navigate(Navigation::PageDown));
    let view = map
        .projection(Rect {
            origin: Point::new(0, 0),
            size: Size::new(400, 190),
        })
        .unwrap();
    assert!(view.cell_at(Point::new(0, 0)).is_none());
    let marker = view.marker(map.cursor()).unwrap();
    let [x, y] = view.cell_at(marker).unwrap();
    assert_eq!([x, y], [3, 1]);

    let images = UiImages::default();
    let id = UiImageId::new(1);
    images.insert_rgba8(id, Size::new(4, 2), &[0; 32])?;
    let edits = [(Point::new(x as i32, y as i32), [111, 233, 201, 255])];
    assert_eq!(images.patch_pixels_rgba8(id, &edits)?, 1);
    assert_eq!(images.patch_pixels_rgba8(id, &edits)?, 0);

    let title = "Бухта на северном берегу";
    let style = CaptionStyle::new(15, 20)
        .unwrap()
        .with_alignment(CaptionAlign::Center)
        .ellipsized();
    let label = Widget::label(panel.child("title"), title).with_caption(style);
    let (tree, _) = column::<()>(panel)
        .child(label)
        .child(map.widget())
        .build()?;
    assert_eq!(tree.widget_count(), 3);
    assert_eq!(tree.root().children()[0].text(), Some(title));
    Ok(())
}

#[test]
fn keyed_controls_work_without_a_game_or_3d_profile() -> Result<(), Box<dyn std::error::Error>> {
    let list_id = WidgetId::from_key("layers");
    let keys = ListKeys::new((1..=240).map(WidgetId::new).collect())?;
    let size = Size::new(280, 96);
    let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
    let mut ui = ApplicationUi::from_components(adapter, size, move |_, state, size| {
        let list = UniformList::new(
            list_id,
            keys.len(),
            NonZeroU32::new(32).unwrap(),
            size.height,
        )?;
        let rows = list.keyed_rows(state, &keys, |_, id| button(id, "Слой", id))?;
        Ok(column(WidgetId::from_key("panel")).child(rows))
    })?;
    assert!(ui.navigate_list(list_id, Navigation::End, size)?);
    assert_eq!(
        ui.input_state().unwrap().focused(),
        Some(WidgetId::new(240))
    );
    assert!(ui.tree().widget_count() <= 7);
    #[cfg(all(windows, feature = "windows-accessibility"))]
    {
        use yuyib::prelude::{NativeTextGroup, WindowsTextAccess};
        let _access = WindowsTextAccess::new("Сцена").with_list_label(list_id, "Слои");
        assert!(NativeTextGroup::new().focused().is_none());
    }
    Ok(())
}

#[test]
fn one_shot_tooltip_for_a_visible_row_needs_no_runtime_features()
-> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};
    use yuyib::prelude::{NativeUiTooltip, RedrawTimer, Tooltip, TooltipPlacement};

    let id = WidgetId::new(4);
    let (tree, _) = column(WidgetId::new(0))
        .child(button(id, "Увеличить", ()))
        .build()?;
    let size = Size::new(216, 112);
    let mut ui = ApplicationUi::new(tree);
    let anchor = ui.layout_for(size)?.visible_bounds(id).unwrap();
    let mut state = Tooltip::new(Duration::from_millis(300));
    let timer = RedrawTimer::default();
    let now = Instant::now();
    state.hover(Some(id), now);
    timer.set_deadline(
        state
            .remaining(now)
            .and_then(|delay| now.checked_add(delay)),
    );
    assert_eq!(state.visible(), None);
    assert!(state.advance(timer.deadline().unwrap()));
    let tip = NativeUiTooltip::new(state.visible().unwrap(), anchor, "Увеличить масштаб");
    assert_eq!(tip.placement, TooltipPlacement::default());
    let bounds = tip
        .placement
        .place(anchor, Size::new(500, 32), size)
        .unwrap();
    assert_eq!(bounds.size.width, size.width - 16);
    assert_eq!(ui.tree().widget_count(), 2);
    assert!(state.dismiss());
    assert!(!state.focus(Some(id)));
    Ok(())
}
