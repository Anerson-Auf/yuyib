//! Renderer-independent native UI documents. All file access belongs to the host.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use yuyib_ui::{
    Color, ColorToken, Dimension, Insets, LayoutConstraints, LayoutKind, Point, Size, UiBuilder,
    UiTree, Widget, WidgetId, WidgetStyle,
};

/// Maximum document size, including whitespace.
pub const BYTE_LIMIT: usize = 512 * 1024;
/// Maximum number of widgets excluding the root.
pub const NODE_LIMIT: usize = 256;

/// Placement rule on one axis when the host changes the viewport size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// Keep the leading margin.
    #[default]
    Start,
    /// Keep the offset from the middle.
    Center,
    /// Keep the trailing margin.
    End,
    /// Preserve both margins where possible.
    Stretch,
}

impl Anchor {
    fn place(self, at: u32, length: u32, base: u32, target: u32) -> (u32, u32) {
        let delta = i64::from(target) - i64::from(base);
        let (shift, grow) = match self {
            Self::Start => (0, 0),
            Self::Center => (delta / 2, 0),
            Self::End => (delta, 0),
            Self::Stretch => (0, delta),
        };
        let size = (i64::from(length) + grow).clamp(1, i64::from(target)) as u32;
        let start = (i64::from(at) + shift).clamp(0, i64::from(target - size)) as u32;
        (start, size)
    }
}

/// Native widget corresponding to an authored item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Panel,
    Label,
    Button,
    Checkbox,
    Toggle,
}

/// One element in paint order. Geometry is expressed in design pixels.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// Stable application key. Independent of layer order and localisation.
    pub key: String,
    pub kind: Kind,
    pub text: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub horizontal: Anchor,
    pub vertical: Anchor,
    pub enabled: bool,
    pub checked: bool,
    /// Foreground and optional background in sRGB.
    pub ink: [u8; 3],
    pub fill: Option<[u8; 3]>,
}

fn color([r, g, b]: [u8; 3]) -> ColorToken {
    ColorToken::Custom(Color::rgb(r, g, b))
}
impl Item {
    /// ID used by the engine's layout, input and renderer.
    pub fn id(&self) -> WidgetId {
        WidgetId::from_key(&self.key)
    }

    /// The same caption is used by the text pass and in the editing canvas.
    pub fn caption(&self) -> String {
        match self.kind {
            Kind::Panel => String::new(),
            Kind::Checkbox => format!(
                "{}  {}",
                if self.checked { "[x]" } else { "[ ]" },
                self.text
            ),
            Kind::Toggle => format!(
                "{}   {}",
                self.text,
                if self.checked { "Вкл" } else { "Выкл" }
            ),
            _ => self.text.clone(),
        }
    }

    /// Reflow the stored rectangle to a new reference canvas.
    pub fn reflow(&mut self, design: Size, target: Size) -> Result<(), String> {
        if target.width == 0 || target.height == 0 || target.width > 32768 || target.height > 32768
        {
            return Err("Недопустимый размер области интерфейса".into());
        }
        (self.x, self.width) =
            self.horizontal
                .place(self.x, self.width, design.width, target.width);
        (self.y, self.height) =
            self.vertical
                .place(self.y, self.height, design.height, target.height);
        Ok(())
    }

    fn widget(&self, design: Size, target: Size) -> Widget {
        let (x, width) = self
            .horizontal
            .place(self.x, self.width, design.width, target.width);
        let (y, height) = self
            .vertical
            .place(self.y, self.height, design.height, target.height);
        let id = self.id();
        let widget = match self.kind {
            Kind::Panel => Widget::container(id, LayoutKind::Absolute),
            Kind::Label => Widget::label(id, &self.text),
            Kind::Button => Widget::button(id, &self.text),
            Kind::Checkbox => Widget::checkbox(id, self.caption(), self.checked),
            Kind::Toggle => Widget::toggle(id, self.caption(), self.checked),
        };
        let inset = if self.kind == Kind::Button || self.fill.is_some() && self.kind != Kind::Panel
        {
            8.min(width / 2).min(height / 2)
        } else {
            0
        };
        let mut style = WidgetStyle::default()
            .with_foreground(color(self.ink))
            .with_padding(Insets::all(inset));
        style.background = self.fill.map(color);
        widget
            .with_enabled(self.enabled)
            .with_style(style)
            .with_constraints(
                LayoutConstraints::auto()
                    .with_absolute_position(Point::new(x as i32, y as i32))
                    .with_width(Dimension::Points(width))
                    .with_height(Dimension::Points(height)),
            )
    }
}

/// Editable flat overlay. The host owns focus and changing values.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    format: String,
    version: u32,
    pub width: u32,
    pub height: u32,
    pub background: [u8; 3],
    pub items: Vec<Item>,
}

const FORMAT: &str = "yuyib.ui_layout";
impl Layout {
    /// Start with an empty 640 by 360 native canvas.
    pub fn blank() -> Self {
        Self {
            format: FORMAT.into(),
            version: 1,
            width: 640,
            height: 360,
            background: [26, 34, 41],
            items: vec![],
        }
    }

    /// Parse a UTF-8 document without accessing the filesystem.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > BYTE_LIMIT {
            return Err("Макет превышает 512 КиБ".into());
        }
        let doc: Self =
            serde_json::from_slice(bytes).map_err(|e| format!("Ошибка формата YUI. {e}"))?;
        doc.validate()?;
        Ok(doc)
    }

    /// Validate before producing a document suitable for later editing.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        if bytes.len() > BYTE_LIMIT {
            return Err("Макет превышает 512 КиБ".into());
        }
        Ok(bytes)
    }

    /// Validate authored geometry and keys before constructing any native widgets.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT || self.version != 1 {
            return Err("Ожидается yuyib.ui_layout версии 1".into());
        }
        if !(64..=8192).contains(&self.width) || !(64..=8192).contains(&self.height) {
            return Err("Размер холста должен быть от 64 до 8192 точек по каждой оси".into());
        }
        if self.items.len() > NODE_LIMIT {
            return Err("Допускается до 256 элементов".into());
        }
        let mut ids = BTreeSet::from([WidgetId::from_key(FORMAT)]);
        for item in &self.items {
            if item.key.is_empty()
                || item.key.len() > 64
                || !item
                    .key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
            {
                return Err(
                    "Ключ должен содержать от 1 до 64 латинских букв, цифр или знаков . - _".into(),
                );
            }
            if !ids.insert(item.id()) {
                return Err(format!("Повторяется ключ {}", item.key));
            }
            if item.text.len() > 512 || item.text.chars().any(char::is_control) {
                return Err(format!(
                    "{} требует однострочную подпись до 512 байт",
                    item.key
                ));
            }
            if item.width == 0
                || item.height == 0
                || item.x >= self.width
                || item.y >= self.height
                || item.width > self.width - item.x
                || item.height > self.height - item.y
            {
                return Err(format!("Элемент {} выходит за холст", item.key));
            }
            if item.checked && !matches!(item.kind, Kind::Checkbox | Kind::Toggle) {
                return Err(format!("У {} нет состояния выбора", item.key));
            }
        }
        Ok(())
    }

    /// Resolve a native widget from the ID returned by a Yuyib input event.
    pub fn item(&self, id: WidgetId) -> Option<&Item> {
        self.items.iter().find(|it| it.id() == id)
    }

    /// Produce the engine tree for a viewport. Rebuild on resize or state change.
    pub fn tree(&self, target: Size) -> Result<UiTree, String> {
        self.validate()?;
        if !(1..=32768).contains(&target.width) || !(1..=32768).contains(&target.height) {
            return Err("Недопустимый размер области интерфейса".into());
        }
        let base = Size::new(self.width, self.height);
        let mut root = UiBuilder::new(WidgetId::from_key(FORMAT), LayoutKind::Absolute)
            .with_style(WidgetStyle::default().with_background(color(self.background)));
        for it in &self.items {
            root = root.child(it.widget(base, target));
        }
        root.build().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib_ui::{
        KeyboardInput, PointerInput, UiAction, UiInputState, handle_input, handle_keyboard_input,
        layout,
    };
    fn panel() -> Layout {
        let mut doc = Layout::blank();
        doc.items.push(Item {
            key: "grid".into(),
            kind: Kind::Toggle,
            text: "Сетка".into(),
            x: 490,
            y: 304,
            width: 130,
            height: 36,
            horizontal: Anchor::End,
            vertical: Anchor::End,
            enabled: true,
            checked: false,
            ink: [255; 3],
            fill: None,
        });
        doc
    }

    #[test]
    fn layout_roundtrip_preserves_native_input_at_different_scales() {
        let src = panel();
        let doc = Layout::decode(&src.encode().unwrap()).unwrap();
        assert_eq!(doc, src);
        for size in [Size::new(360, 200), Size::new(1024, 768)] {
            let tree = doc.tree(size).unwrap();
            let pos = layout(&tree, size).unwrap();
            let id = doc.items[0].id();
            let bounds = pos.bounds(id).unwrap();
            assert_eq!(
                bounds.origin,
                Point::new(size.width as i32 - 150, size.height as i32 - 56)
            );
            let mut input = UiInputState::default();
            let p = Point::new(bounds.origin.x + 10, bounds.origin.y + 10);
            handle_input(&tree, &pos, &mut input, PointerInput::PrimaryDown(p)).unwrap();
            let response =
                handle_input(&tree, &pos, &mut input, PointerInput::PrimaryUp(p)).unwrap();
            assert!(response.actions().contains(&UiAction::Toggled(id, true)));
            let tab = handle_keyboard_input(&tree, &pos, &mut input, KeyboardInput::Tab).unwrap();
            assert_eq!(doc.item(tab.target().unwrap()).unwrap().key, "grid");
            let space =
                handle_keyboard_input(&tree, &pos, &mut input, KeyboardInput::Space).unwrap();
            assert!(space.actions().contains(&UiAction::Toggled(id, true)));
        }
    }

    #[test]
    fn anchors_preserve_margins_and_never_wrap() {
        assert_eq!(Anchor::Center.place(60, 40, 160, 320), (140, 40));
        assert_eq!(Anchor::Stretch.place(8, 144, 160, 320), (8, 304));
        assert_eq!(Anchor::End.place(100, 30, 160, 10), (0, 10));
        assert_eq!(Anchor::Stretch.place(100, 30, 160, 10), (9, 1));
        assert!(panel().tree(Size::new(0, 20)).is_err());
    }

    #[test]
    fn invalid_documents_are_rejected_before_render() {
        let mut doc = panel();
        doc.items.push(doc.items[0].clone());
        assert!(doc.encode().is_err());
        doc.items.pop();
        doc.items[0].width = u32::MAX;
        assert!(doc.encode().is_err());
        doc.items[0].width = 1;
        doc.items[0].x = u32::MAX;
        assert!(doc.tree(Size::new(640, 360)).is_err());
        let mut doc = panel();
        doc.version = 2;
        assert!(Layout::decode(&serde_json::to_vec(&doc).unwrap()).is_err());
        assert!(Layout::decode(&vec![0; BYTE_LIMIT + 1]).is_err());
        let mut doc = panel();
        doc.items[0].key = "yuyib.ui_layout".into();
        assert!(doc.encode().is_err());
        doc.items = vec![doc.items[0].clone(); NODE_LIMIT + 1];
        assert!(doc.validate().unwrap_err().contains("256"));
    }
}
