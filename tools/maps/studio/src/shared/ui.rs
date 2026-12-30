use eframe::egui::*;
use std::path::PathBuf;

pub const HEADER: Color32 = Color32::from_rgb(27, 31, 37);
pub const BAR: Color32 = Color32::from_rgb(31, 36, 43);
pub const PANEL: Color32 = Color32::from_rgb(35, 40, 47);
pub const CANVAS: Color32 = Color32::from_rgb(18, 22, 28);
pub const INPUT: Color32 = Color32::from_rgb(24, 28, 34);
pub const LINE: Color32 = Color32::from_rgb(52, 59, 68);
pub const HOVER: Color32 = Color32::from_rgb(54, 62, 72);
pub const SOFT: Color32 = Color32::from_rgb(43, 50, 59);
pub const TEXT: Color32 = Color32::from_rgb(236, 240, 244);
pub const MUTED: Color32 = Color32::from_rgb(165, 175, 186);
pub const DIM: Color32 = Color32::from_rgb(134, 147, 161);
pub const GOLD: Color32 = Color32::from_rgb(255, 195, 86);
pub const TINT: Color32 = Color32::from_rgb(74, 61, 42);
pub const GREEN: Color32 = Color32::from_rgb(105, 219, 182);
pub const BAD: Color32 = Color32::from_rgb(255, 132, 120);

pub fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heading".into()))
}
pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn set_style(ctx: &Context) {
    let mut defs = FontDefinitions::default();
    let mut strong = defs.families[&FontFamily::Proportional].clone();
    if let Some(folder) = std::env::var_os("SystemRoot").map(|p| PathBuf::from(p).join("Fonts")) {
        for (face, file) in [
            ("text", "segoeui.ttf"),
            ("heading", "seguisb.ttf"),
            ("mono", "consola.ttf"),
        ] {
            if let Ok(bytes) = std::fs::read(folder.join(file)) {
                defs.font_data
                    .insert(face.to_owned(), FontData::from_owned(bytes).into());
                match face {
                    "heading" => strong.insert(0, face.into()),
                    "text" => defs
                        .families
                        .get_mut(&FontFamily::Proportional)
                        .unwrap()
                        .insert(0, face.into()),
                    _ => defs
                        .families
                        .get_mut(&FontFamily::Monospace)
                        .unwrap()
                        .insert(0, face.into()),
                }
            }
        }
    }
    defs.families
        .insert(FontFamily::Name("heading".into()), strong);
    ctx.set_fonts(defs);
    ctx.set_theme(Theme::Dark);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(6.0, 5.0);
        s.spacing.button_padding = vec2(9.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.spacing.text_edit_width = 190.0;
        s.text_styles.insert(TextStyle::Body, body(14.0));
        s.text_styles.insert(TextStyle::Small, body(12.0));
        s.text_styles.insert(TextStyle::Button, title(14.0));
        s.text_styles.insert(TextStyle::Monospace, mono(14.0));
        s.text_styles.insert(TextStyle::Heading, title(18.0));
        s.animation_time = 0.07;
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.window_corner_radius = CornerRadius::same(9);
        v.window_stroke = Stroke::new(1.0, HOVER);
        v.extreme_bg_color = INPUT;
        v.text_edit_bg_color = Some(INPUT);
        v.faint_bg_color = SOFT;
        v.warn_fg_color = GOLD;
        v.error_fg_color = BAD;
        v.selection.bg_fill = Color32::from_rgb(104, 79, 43);
        v.selection.stroke = Stroke::new(1.0, GOLD);
        let w = &mut v.widgets;
        for (state, bg, fg, stroke) in [
            (&mut w.noninteractive, PANEL, TEXT, LINE),
            (&mut w.inactive, SOFT, TEXT, LINE),
            (&mut w.hovered, HOVER, TEXT, DIM),
            (&mut w.active, TINT, GOLD, GOLD),
            (&mut w.open, HOVER, TEXT, MUTED),
        ] {
            state.expansion = 0.0;
            state.corner_radius = CornerRadius::same(5);
            state.weak_bg_fill = bg;
            state.bg_fill = bg;
            state.fg_stroke = Stroke::new(1.5, fg);
            state.bg_stroke = Stroke::new(1.0, stroke);
        }
    });
}

pub fn caption(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(title(12.)).color(MUTED));
}
pub fn small(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).font(body(13.)).color(MUTED));
}
pub fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.center().y, Stroke::new(1., LINE));
}
pub fn bar_divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(8., 22.), Sense::hover());
    ui.painter()
        .vline(r.center().x, r.y_range(), Stroke::new(1., LINE));
}
pub fn framed(color: Color32, x: i8, y: i8) -> Frame {
    Frame::new()
        .fill(color)
        .inner_margin(Margin::symmetric(x, y))
}
pub fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    } else {
        s.into()
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icon {
    Plus,
    Open,
    Save,
    Export,
    Undo,
    Redo,
    Fit,
    Minus,
    Brush,
    Erase,
    Select,
    Rect,
    Fill,
    Hand,
    Eye,
    Region,
    Route,
    Link,
    Forward,
    Up,
    Down,
    Refresh,
    Stairs,
    History,
    Play,
    EyeOff,
    Target,
    Grid,
    Trash,
    Close,
    Check,
    Help,
    Chevron,
    Copy,
    Folder,
    Warn,
}

pub fn glyph(p: &Painter, at: Pos2, i: Icon, c: Color32) {
    let coord = |x: f32, y: f32| at + vec2(x, y);
    let st = Stroke::new(1.55, c);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(
            pts.iter().map(|(x, y)| coord(*x, *y)).collect(),
            st,
        ));
    };
    let square = |w: f32, h: f32| {
        p.rect_stroke(
            Rect::from_center_size(at, vec2(w, h)),
            2,
            st,
            StrokeKind::Inside,
        );
    };
    match i {
        Icon::History => {
            let points = (0..=24)
                .map(|k| {
                    let angle = -2.56 + 5.23 * (k as f32 / 24.);
                    coord(8. * angle.cos(), 8. * angle.sin())
                })
                .collect();
            p.add(Shape::line(points, st));
            line(&[(-7., -9.), (-7., -4.), (-2., -4.)]);
            line(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        Icon::Plus | Icon::Minus => {
            line(&[(-6., 0.), (6., 0.)]);
            if i == Icon::Plus {
                line(&[(0., -6.), (0., 6.)])
            }
        }
        Icon::Close => {
            line(&[(-5., -5.), (5., 5.)]);
            line(&[(5., -5.), (-5., 5.)]);
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![coord(-5., -7.), coord(7., 0.), coord(-5., 7.)],
                c,
                Stroke::NONE,
            ));
        }
        Icon::Check => line(&[(-6., 0.), (-2., 4.), (6., -5.)]),
        Icon::Route => {
            line(&[(-5., 4.), (-5., -1.), (5., -1.), (5., -4.)]);
            p.circle_stroke(coord(-5., 6.), 2., st);
            p.circle_filled(coord(5., -6.), 2.4, c);
        }
        Icon::Chevron => line(&[(-5., -2.), (0., 3.), (5., -2.)]),
        Icon::Stairs => {
            line(&[
                (-7., 6.),
                (-3., 6.),
                (-3., 2.),
                (1., 2.),
                (1., -2.),
                (5., -2.),
                (5., -6.),
                (8., -6.),
            ]);
            line(&[(-7., 0.), (-7., -6.), (-1., -6.)]);
            line(&[(-7., -6.), (-3., -2.)]);
        }
        Icon::Link => {
            line(&[(-6., -3.), (6., -3.), (2., -7.)]);
            line(&[(6., 3.), (-6., 3.), (-2., 7.)]);
        }
        Icon::Forward => {
            line(&[(-7., 0.), (7., 0.)]);
            line(&[(2., -5.), (7., 0.), (2., 5.)]);
        }
        Icon::Up | Icon::Down => {
            let sign = if i == Icon::Up { 1. } else { -1. };
            line(&[(0., 6. * sign), (0., -6. * sign)]);
            line(&[(-5., -sign), (0., -6. * sign), (5., -sign)]);
        }
        Icon::Refresh => {
            line(&[
                (6., -1.),
                (4., -5.),
                (0., -6.),
                (-4., -5.),
                (-6., -2.),
                (-6., 2.),
                (-4., 5.),
                (0., 6.),
                (4., 5.),
                (6., 3.),
            ]);
            line(&[(1., -1.), (6., -1.), (6., -6.)]);
        }
        Icon::Copy => {
            p.rect_stroke(
                Rect::from_min_max(coord(-3., -3.), coord(7., 7.)),
                2,
                st,
                StrokeKind::Inside,
            );
            line(&[(-5., 3.), (-7., 3.), (-7., -7.), (3., -7.), (3., -5.)]);
        }
        Icon::Undo | Icon::Redo => {
            let d = if i == Icon::Undo { 1. } else { -1. };
            line(&[(-3. * d, -7.), (-7. * d, -3.), (-3. * d, 1.)]);
            line(&[
                (-7. * d, -3.),
                (2. * d, -3.),
                (5. * d, -2.),
                (6.5 * d, 0.),
                (6.5 * d, 3.),
                (5. * d, 5.),
                (2. * d, 6.),
                (-3. * d, 6.),
            ]);
        }
        Icon::Open | Icon::Folder => {
            line(&[
                (-8., 5.),
                (-8., -6.),
                (-2., -6.),
                (0., -4.),
                (6., -4.),
                (6., -1.),
            ]);
            line(&[(-8., 5.), (-5., -1.), (8., -1.), (5., 5.), (-8., 5.)]);
        }
        Icon::Save => {
            line(&[
                (-7., -7.),
                (3., -7.),
                (7., -3.),
                (7., 7.),
                (-7., 7.),
                (-7., -7.),
            ]);
            line(&[(-4., -7.), (-4., -2.), (2., -2.), (2., -7.)]);
            line(&[(-4., 7.), (-4., 2.), (4., 2.), (4., 7.)]);
        }
        Icon::Export => {
            line(&[(-7., 1.), (-7., 6.), (7., 6.), (7., 1.)]);
            line(&[(0., 2.), (0., -7.)]);
            line(&[(-4., -3.), (0., -7.), (4., -3.)]);
        }
        Icon::Fit => {
            for (x, y) in [(-1., -1.), (-1., 1.), (1., 1.), (1., -1.)] {
                line(&[(x * 3., y * 7.), (x * 7., y * 7.), (x * 7., y * 3.)]);
            }
        }
        Icon::Brush => {
            line(&[
                (-7., 7.),
                (-6., 2.),
                (4., -8.),
                (8., -4.),
                (-2., 6.),
                (-7., 7.),
            ]);
            line(&[(1., -5.), (5., -1.)]);
            line(&[(-6., 2.), (-2., 6.)]);
        }
        Icon::Rect => square(16., 13.),
        Icon::Region => {
            for dx in [-1., 1.] {
                for dy in [-1., 1.] {
                    line(&[(dx * 3.5, dy * 7.), (dx * 8., dy * 7.), (dx * 8., dy * 3.)]);
                }
            }
        }
        Icon::Grid => {
            square(16., 16.);
            line(&[(0., -7.), (0., 7.)]);
            line(&[(-7., 0.), (7., 0.)]);
        }
        Icon::Select => line(&[
            (-6., -7.),
            (7., 0.),
            (1., 1.),
            (4., 6.),
            (1., 8.),
            (-2., 2.),
            (-6., 6.),
            (-6., -7.),
        ]),
        Icon::Erase => {
            line(&[
                (-8., 2.),
                (1., -7.),
                (7., -1.),
                (0., 6.),
                (-4., 6.),
                (-8., 2.),
            ]);
            line(&[(-4., -2.), (2., 4.)]);
            line(&[(0., 6.), (8., 6.)]);
        }
        Icon::Fill => {
            line(&[(-8., 0.), (-1., -7.), (5., -1.), (-2., 6.), (-8., 0.)]);
            line(&[(-6., -8.), (-1., -3.)]);
            line(&[(-7., 1.), (3., 1.)]);
            p.circle_filled(coord(6., 5.), 2., c);
        }
        Icon::Hand => line(&[
            (-6., 0.),
            (-6., -4.),
            (-4., -5.),
            (-3., -4.),
            (-3., 0.),
            (-3., -7.),
            (-1., -8.),
            (0., -7.),
            (0., -1.),
            (0., -6.),
            (2., -7.),
            (3., -6.),
            (3., 0.),
            (3., -4.),
            (5., -5.),
            (6., -4.),
            (6., 3.),
            (3., 7.),
            (-3., 7.),
            (-8., 2.),
            (-8., 0.),
            (-6., 0.),
            (-4., 2.),
        ]),
        Icon::Eye | Icon::EyeOff => {
            line(&[
                (-8., 0.),
                (-5., -3.5),
                (0., -5.),
                (5., -3.5),
                (8., 0.),
                (5., 3.5),
                (0., 5.),
                (-5., 3.5),
                (-8., 0.),
            ]);
            p.circle_stroke(at, 2., st);
            if i == Icon::EyeOff {
                line(&[(-7., -7.), (7., 7.)])
            }
        }
        Icon::Target => {
            line(&[(-7., 0.), (0., -7.), (7., 0.), (0., 7.), (-7., 0.)]);
            p.circle_filled(at, 2., c);
        }
        Icon::Trash => {
            line(&[(-7., -4.), (7., -4.)]);
            line(&[(-2., -7.), (2., -7.)]);
            line(&[(-5., -4.), (-4., 7.), (4., 7.), (5., -4.)]);
        }
        Icon::Help => {
            p.circle_stroke(at, 8., st);
            p.text(at, Align2::CENTER_CENTER, "?", title(14.), c);
        }
        Icon::Warn => {
            line(&[(-8., 6.), (0., -7.), (8., 6.), (-8., 6.)]);
            p.text(coord(0., 1.), Align2::CENTER_CENTER, "!", title(11.), c);
        }
    }
}

pub fn button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    width: f32,
    primary: bool,
    enabled: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, 32.),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = response.hovered() && enabled;
    let bg = if primary && enabled {
        if hover {
            Color32::from_rgb(255, 211, 129)
        } else {
            GOLD
        }
    } else if hover {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    let fg = if !enabled {
        Color32::from_rgb(108, 119, 132)
    } else if primary {
        CANVAS
    } else if label.is_empty() && !hover {
        MUTED
    } else {
        TEXT
    };
    let p = ui.painter();
    p.rect_filled(rect, 5, bg);
    let pos = if label.is_empty() {
        rect.center()
    } else {
        pos2(rect.left() + 18., rect.center().y)
    };
    glyph(p, pos, icon, fg);
    if !label.is_empty() {
        p.text(
            pos + vec2(15., 0.),
            Align2::LEFT_CENTER,
            label,
            title(14.),
            fg,
        );
    }
    if !label.is_empty() {
        describe(ui, &response, label, None);
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}
pub fn icon_button(ui: &mut Ui, icon: Icon, hint: &str, enabled: bool) -> Response {
    let response = button(ui, icon, "", 30., false, enabled);
    describe(ui, &response, hint, None);
    response.on_hover_text(hint)
}
pub fn describe(ui: &Ui, r: &Response, label: &str, selected: Option<bool>) {
    r.widget_info(|| match selected {
        Some(value) => WidgetInfo::selected(Role::Button, r.enabled(), value, label),
        None => WidgetInfo::labeled(Role::Button, r.enabled(), label),
    });
    if r.has_focus() {
        ui.painter().rect_stroke(
            r.rect.shrink(0.5),
            4,
            Stroke::new(1.5, GREEN),
            StrokeKind::Inside,
        );
        if r.gained_focus() {
            r.scroll_to_me(None);
        }
    }
}

pub fn mark(p: &Painter, at: Pos2) {
    let rect = Rect::from_center_size(at, vec2(32., 32.));
    p.rect_filled(rect, 7, GOLD);
    for j in [5., 0., -5.] {
        let points = [(-10., j), (0., j - 5.), (10., j), (0., j + 5.)]
            .into_iter()
            .map(|(x, y)| at + vec2(x, y))
            .collect();
        p.add(Shape::convex_polygon(
            points,
            CANVAS,
            Stroke::new(1.6, GOLD),
        ));
    }
}
