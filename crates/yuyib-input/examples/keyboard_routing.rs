//! Keyboard ownership across a virtual list, a modal menu and the application.
//! Run `cargo run -p yuyib-input --example keyboard_routing` without a window.
//! The companion Windows test in `yuyib-app` supplies a real `NativeTextInput`.

use std::{error::Error, hint::black_box, num::NonZeroU32, time::Instant};

use winit::{
    event::{ElementState, WindowEvent},
    keyboard::{KeyCode, ModifiersState},
};
use yuyib_gameplay::{ActionPhase, ActionStates};
use yuyib_input::{InputControl, InputProfile, KeyStroke, KeyboardRoute, WinitProfileAdapter};
use yuyib_ui::{
    Size, UiError, UiInputState, WidgetId,
    components::{Choice, Element, UniformList, View, ViewState, button, column, menu_button},
};

const MENU: WidgetId = WidgetId::new(2);
const LIST: WidgetId = WidgetId::new(3);
const ROWS: usize = 100_000;

#[derive(Clone, Default, PartialEq)]
struct Panel {
    closed: bool,
    selected: Option<usize>,
    saved: Option<WidgetId>,
}

#[derive(Clone)]
enum Command {
    Choose(usize),
    Save(WidgetId),
    Close,
}

fn rows(size: Size) -> Result<UniformList, UiError> {
    UniformList::new(
        LIST,
        ROWS,
        NonZeroU32::new(32).unwrap(),
        size.height.saturating_sub(44),
    )
}

impl View for Panel {
    type Action = Command;

    fn update(&mut self, action: Command) {
        match action {
            Command::Choose(index) => self.selected = Some(index),
            Command::Save(row) => self.saved = Some(row),
            Command::Close => self.closed = true,
        }
    }

    fn render(&self, size: Size, state: &mut UiInputState) -> Result<Element<Command>, UiError> {
        let root = column(WidgetId::new(1));
        if self.closed {
            return Ok(root);
        }
        let menu = menu_button(
            MENU,
            "Действия",
            [Choice::new(
                MENU.child("close"),
                "Закрыть список",
                Command::Close,
            )],
        );
        let list = rows(size)?;
        Ok(root.child(menu).child(list.rows(state, |i| {
            button(
                list.row_id(&i.to_string()),
                format!("Запись {}", i + 1),
                Command::Choose(i),
            )
        })))
    }
}

fn shortcut(view: &ViewState<Panel>, code: KeyCode, mods: ModifiersState) -> Option<Command> {
    let focused = view.active().input().focused()?;
    match code {
        KeyCode::KeyS if mods == ModifiersState::CONTROL && focused != MENU => {
            view.active().visible_bounds(focused)?;
            Some(Command::Save(focused))
        }
        KeyCode::Escape if mods.is_empty() => Some(Command::Close),
        _ => None,
    }
}

fn press(code: KeyCode) -> KeyStroke<'static> {
    KeyStroke {
        key: code.into(),
        state: ElementState::Pressed,
        text: None,
        repeat: false,
        synthetic: false,
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    use KeyCode::{Enter, Escape, KeyS, Space, Tab};
    let mut profile = InputProfile::default();
    for code in [Enter, Escape, KeyS, Space, Tab] {
        profile.bind(InputControl::Key(code), "canvas.activate")?;
    }
    let mut input = WinitProfileAdapter::new(profile);
    let mut states = ActionStates::default();
    let mut view = ViewState::new(Panel::default(), Size::new(360, 236))?;
    let widgets = view.active().layout().paint_order().len();
    assert!(widgets <= 12);

    input.route_key(press(Space), &mut view, &mut (), shortcut)?;
    assert_eq!(
        input.emit_frame(&mut states, 1)[0].phase,
        ActionPhase::Started
    );
    input.route_key(press(Tab), &mut view, &mut (), shortcut)?;
    assert_eq!(view.active().input().focused(), Some(MENU));
    assert_eq!(
        input.emit_frame(&mut states, 2)[0].phase,
        ActionPhase::Canceled
    );
    let release = KeyStroke {
        state: ElementState::Released,
        ..press(Space)
    };
    input.route_key(release, &mut view, &mut (), shortcut)?;
    input.route_key(press(Space), &mut view, &mut (), shortcut)?;
    assert_eq!(view.open_menu(), Some(MENU));
    input.route_key(press(Escape), &mut view, &mut (), shortcut)?;
    assert_eq!(view.open_menu(), None);
    assert!(!view.model().closed);

    input.route_key(press(Tab), &mut view, &mut (), shortcut)?;
    input.route_key(press(Enter), &mut view, &mut (), shortcut)?;
    assert_eq!(view.model().selected, Some(0));
    for mods in [ModifiersState::CONTROL, ModifiersState::empty()] {
        input.route_keyboard_event(
            &WindowEvent::ModifiersChanged(mods.into()),
            &mut view,
            &mut (),
            shortcut,
        )?;
        if mods.control_key() {
            input.route_key(press(KeyS), &mut view, &mut (), shortcut)?;
        }
    }
    assert_eq!(view.model().saved, view.active().input().focused());
    assert!(view.model().saved.is_some());
    assert!(input.emit_frame(&mut states, 3).is_empty());
    println!("{ROWS} записей, виджетов в дереве {widgets}. Ctrl+S сохранил выбранную строку.");

    if std::env::args_os().skip(1).any(|s| s == "--bench") {
        benchmark(&mut input, &mut view)?;
    }
    input.route_key(press(Escape), &mut view, &mut (), shortcut)?;
    assert!(view.model().closed);
    input.route_key(press(Space), &mut view, &mut (), shortcut)?;
    assert_eq!(
        input.emit_frame(&mut states, 4)[0].phase,
        ActionPhase::Started
    );
    input.route_key(release, &mut view, &mut (), shortcut)?;
    assert_eq!(
        input.emit_frame(&mut states, 5)[0].phase,
        ActionPhase::Canceled
    );
    println!("Первый Esc закрыл меню, второй закрыл панель. Пробел снова доступен приложению.");
    Ok(())
}

fn benchmark(input: &mut WinitProfileAdapter, view: &mut ViewState<Panel>) -> Result<(), UiError> {
    const RUNS: usize = 10_000;
    for (name, key, expected) in [
        (
            "Удержание Enter",
            KeyStroke {
                repeat: true,
                ..press(KeyCode::Enter)
            },
            KeyboardRoute::Consumed,
        ),
        ("Переход по Tab", press(KeyCode::Tab), KeyboardRoute::Ui),
    ] {
        let start = Instant::now();
        for _ in 0..RUNS {
            assert_eq!(
                input.route_key(black_box(key), view, &mut (), shortcut)?,
                expected
            );
        }
        let ns = start.elapsed().as_nanos() / RUNS as u128;
        println!("{name}, среднее за {RUNS} событий {ns} нс.");
    }
    let active = view.active();
    let expected = rows(view.size())?.row_id(&RUNS.to_string());
    assert_eq!(active.input().focused(), Some(expected));
    assert!(active.visible_bounds(expected).is_some());
    assert!(active.layout().paint_order().len() <= 12);
    Ok(())
}
