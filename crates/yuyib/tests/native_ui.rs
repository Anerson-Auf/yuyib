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
