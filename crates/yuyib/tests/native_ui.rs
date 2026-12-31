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
