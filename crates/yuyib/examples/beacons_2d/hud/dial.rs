//! Draw the clock and handle from the live model. A drag needs neither
//! text shaping nor remounting the component that owns pointer capture.
use super::*;
use yuyib::{
    prelude::{Slider, SliderProjection, UiSliderStyle},
    ui::{UiCustomEvent, UiCustomPointerEventKind, components::toggle},
};

pub(super) const HEIGHT: u32 = 52;

pub(super) fn clock(game: &Game) -> String {
    let step = game.daylight.value();
    format!("{:02}:{:02}", step / 4, step % 4 * 15)
}

pub(super) fn automatic(game: &Game, area: Rect) -> Element<Command> {
    let checked = game.automatic();
    let mode = if checked { "вкл" } else { "выкл" };
    let title = if area.size.width >= 134 {
        "Авто в пути"
    } else {
        "Авто"
    };
    let (bg, fg) = if checked {
        (TARGET, MINT)
    } else {
        (BUTTON, TEXT)
    };
    toggle(
        WidgetId::new(AUTO),
        format!("{title}  ·  {mode}"),
        checked,
        Command::Automatic,
    )
    .with_constraints(at(area))
    .with_accessible_label("Смена времени в пути. Клавиша C.")
    .with_caption(caption(13, CaptionAlign::Center))
    .with_style(
        WidgetStyle::default()
            .with_background(ColorToken::Custom(bg))
            .with_foreground(ColorToken::Custom(fg))
            .with_padding(Insets {
                top: 3,
                bottom: 3,
                ..Default::default()
            }),
    )
}

pub(super) fn control(game: &Game, area: Rect) -> Widget {
    game.daylight
        .widget()
        .with_constraints(at(area))
        .with_accessible_label(format!("Время суток, {}. Шаг 15 минут.", clock(game)))
}

pub(super) fn install(
    game: &Rc<RefCell<Game>>,
    painters: &mut UiCustomPaintRegistry,
    behavior: &mut UiBehaviorRegistry,
) {
    let model = game.clone();
    painters.on_paint(TIME, move |ctx, canvas| {
        let active = ctx.is_hovered() || ctx.is_focused();
        let game = model.borrow();
        let style = UiSliderStyle {
            handle: GOLD,
            active: MINT,
            focus: TEXT,
            ..Default::default()
        };
        style.paint_with_track(&game.daylight, ctx, canvas, |p, canvas| {
            paint_track(&game.daylight, p, active, canvas);
        });
    });
    let model = game.clone();
    behavior.on_event(TIME, move |event| {
        let mut game = model.borrow_mut();
        if matches!(event, UiCustomEvent::Pointer(p) if matches!(p.kind(), UiCustomPointerEventKind::Leave | UiCustomPointerEventKind::Press)) {
            game.wheel.clear();
        }
        if game.status.paused {
            if matches!(event, UiCustomEvent::Activated(_)) {
                game.cycle_daylight();
            } else {
                game.daylight.handle(event);
            }
        }
    });
    let model = game.clone();
    behavior.on_slider_value(TIME, move |step| {
        let mut game = model.borrow_mut();
        if game.status.paused {
            game.daylight.set_value(step);
        }
    });
}

// One swatch per hour, from indigo night through dawn to the evening watch.
const HOURS: [[u8; 3]; 24] = [
    [64, 82, 146],
    [68, 87, 155],
    [77, 97, 171],
    [100, 115, 193],
    [149, 135, 192],
    [217, 153, 162],
    [255, 182, 121],
    [255, 211, 131],
    [255, 229, 164],
    [244, 241, 194],
    [203, 242, 223],
    [160, 237, 236],
    [138, 225, 238],
    [145, 231, 234],
    [173, 235, 219],
    [207, 236, 194],
    [253, 223, 142],
    [255, 193, 110],
    [252, 144, 103],
    [209, 113, 141],
    [153, 106, 170],
    [109, 99, 173],
    [82, 89, 160],
    [66, 83, 150],
];

// 3 × 5 lighthouse digits. Merge adjacent lit pixels into a single run.
fn digits(canvas: &mut UiPaintCanvas, n: u32, x: u32, y: u32, color: Color) {
    const GLYPHS: [[u8; 5]; 10] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 1, 1, 1],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
    ];
    for (x, digit) in [(x, n / 10), (x + 8, n % 10)] {
        for (row, &bits) in GLYPHS[digit as usize].iter().enumerate() {
            let y = y + row as u32 * 2;
            if bits == 5 {
                canvas.rectangle(box_at(x, y, 2, 2), color);
                canvas.rectangle(box_at(x + 4, y, 2, 2), color);
            } else {
                let left = 2 - bits.ilog2();
                canvas.rectangle(box_at(x + left * 2, y, bits.count_ones() * 2, 2), color);
            }
        }
    }
}

fn paint_track(slider: &Slider, p: SliderProjection, active: bool, canvas: &mut UiPaintCanvas) {
    let bounds = p.bounds();
    if bounds.size.width < 160 || bounds.size.height < HEIGHT {
        return;
    }
    let track = p.track();
    let x = track.origin.x as u32;
    let y = track.origin.y as u32;
    let span = track.size.width;
    let marker = p.handle().x as u32;
    let ink = if active || slider.dragging() {
        MINT
    } else {
        GOLD
    };
    if slider.dragging() {
        canvas.fill(Color::rgba(88, 206, 207, 18));
    }
    for (i, [r, g, b]) in HOURS.into_iter().enumerate() {
        let start = span * i as u32 / 24;
        let end = span * (i as u32 + 1) / 24;
        canvas.rectangle(
            box_at(x + start, y - 3, end - start, 6),
            Color::rgb(r, g, b),
        );
    }
    for hour in [0, 6, 12, 18, 24] {
        let tick = x + (hour * (span - 1) + 12) / 24;
        canvas.rectangle(box_at(tick, y + 6, 1, 3), MUTED);
        digits(
            canvas,
            hour,
            tick.saturating_sub(7).clamp(x - 4, x + span - 10),
            y + 12,
            MUTED,
        );
    }

    let step = slider.value();
    let left = marker.clamp(x + 14, x + span - 14) - 17;
    digits(canvas, step / 4, left, y - 22, ink);
    digits(canvas, step % 4 * 15, left + 20, y - 22, ink);
    for offset in [20, 16] {
        canvas.rectangle(box_at(left + 16, y - offset, 2, 2), ink);
    }
}
