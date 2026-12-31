//! Typography of one retained caption. No shaping or font dependency here.

/// Alignment inside the padded content box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptionAlign {
    /// Start at the left edge.
    #[default]
    Left,
    /// Centre the line.
    Center,
    /// Align to the right edge.
    Right,
    /// Use the paragraph direction to choose the trailing edge.
    End,
}

/// Local text options for a label, button, toggle or checkbox. Defaults
/// inherit the layer's font size and line height and use normal wrapping.
/// Applying a style never changes the semantic text of the widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptionStyle {
    metrics: Option<[u16; 2]>,
    alignment: CaptionAlign,
    ellipsis: bool,
}

impl CaptionStyle {
    /// Positive logical pixels. Returns `None` if either value is zero.
    #[must_use]
    pub const fn new(font_size: u16, line_height: u16) -> Option<Self> {
        if font_size == 0 || line_height == 0 {
            return None;
        }
        Some(Self {
            metrics: Some([font_size, line_height]),
            alignment: CaptionAlign::Left,
            ellipsis: false,
        })
    }

    /// Overrides horizontal alignment.
    #[must_use]
    pub const fn with_alignment(mut self, alignment: CaptionAlign) -> Self {
        self.alignment = alignment;
        self
    }

    /// Uses one clipped line, with a trailing ellipsis on overflow.
    #[must_use]
    pub const fn ellipsized(mut self) -> Self {
        self.ellipsis = true;
        self
    }

    /// Optional font size and line height in logical pixels.
    #[must_use]
    pub const fn metrics(self) -> Option<[u16; 2]> {
        self.metrics
    }

    /// Returns the horizontal alignment.
    #[must_use]
    pub const fn alignment(self) -> CaptionAlign {
        self.alignment
    }

    /// Returns whether to draw a single clipped line.
    #[must_use]
    pub const fn is_ellipsized(self) -> bool {
        self.ellipsis
    }
}
