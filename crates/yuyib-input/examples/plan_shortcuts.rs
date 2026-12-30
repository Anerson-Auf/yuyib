//! A headless replay of the retained layers panel and its Winit keyboard route.
//! Pass `--bench` to time complete shortcut and model transitions.

use std::{
    error::Error,
    hint::black_box,
    num::NonZeroU32,
    rc::Rc,
    time::{Duration, Instant},
};

use winit::{
    event::{ElementState, WindowEvent},
    keyboard::{
        KeyCode::{self, *},
        ModifiersState,
    },
};
use yuyib_gameplay::ActionPhase;
use yuyib_input::{
    InputControl, InputProfile, KeyChord, KeyStroke, KeyboardRoute, MAX_SHORTCUTS, ShortcutMap,
    ShortcutScope::{Window, Within},
    WinitProfileAdapter,
};
use yuyib_ui::{
    Size, UiError, UiInputState, WidgetId,
    components::{Element, UniformList, View, ViewState, button, column},
};

const COUNT: usize = 100_000;
const LAYERS: WidgetId = WidgetId::new(1);
const FIND: WidgetId = WidgetId::new(2);
const SIZE: Size = Size::new(360, 268);

#[derive(Clone, Debug, PartialEq)]
enum Snapshot {
    Plan {
        selected: Option<usize>,
        panel: bool,
    },
    Layer(String),
}

#[derive(Clone, PartialEq)]
struct Plan {
    names: Rc<[String]>,
    query: String,
    panel: bool,
    selected: Option<usize>,
    found: Option<usize>,
    searches: u64,
    saved: Option<Snapshot>,
}

#[derive(Clone)]
enum Command {
    Select(usize),
    SavePlan,
    SaveLayer,
    TogglePanel,
    Find,
}

fn list(size: Size) -> Result<UniformList, UiError> {
    UniformList::new(
        LAYERS,
        COUNT,
        NonZeroU32::new(32).unwrap(),
        size.height.saturating_sub(88),
    )
}

impl View for Plan {
    type Action = Command;

    fn update(&mut self, command: Command) {
        match command {
            Command::Select(index) => self.selected = Some(index),
            Command::SavePlan => {
                self.saved = Some(Snapshot::Plan {
                    selected: self.selected,
                    panel: self.panel,
                })
            }
            Command::SaveLayer => {
                if let Some(index) = self.selected {
                    self.saved = Some(Snapshot::Layer(self.names[index].clone()));
                }
            }
            Command::TogglePanel => self.panel = !self.panel,
            Command::Find => {
                self.found = self.names.iter().position(|name| name == &self.query);
                self.searches += 1;
                self.panel = true;
            }
        }
    }

    fn render(&self, size: Size, state: &mut UiInputState) -> Result<Element<Command>, UiError> {
        let root = column(WidgetId::new(0))
            .child(button(FIND, "Найти слой", Command::Find))
            .child(button(
                WidgetId::new(3),
                "Сохранить план",
                Command::SavePlan,
            ));
        if !self.panel {
            return Ok(root);
        }
        let rows = list(size)?;
        Ok(root.child(rows.rows(state, |index| {
            button(
                rows.row_id(&index.to_string()),
                self.names[index].clone(),
                Command::Select(index),
            )
        })))
    }
}

fn ctrl(key: KeyCode) -> KeyChord {
    KeyChord::new(key, ModifiersState::CONTROL)
}

struct Host {
    view: ViewState<Plan>,
    input: WinitProfileAdapter,
    shortcuts: ShortcutMap<Command>,
    now: Duration,
}

impl Host {
    fn new() -> Result<Self, Box<dyn Error>> {
        let view = ViewState::new(
            Plan {
                names: (0..COUNT).map(|i| format!("Слой {i}")).collect(),
                query: "Слой 99999".into(),
                selected: None,
                found: None,
                searches: 0,
                saved: None,
                panel: true,
            },
            SIZE,
        )?;
        let mut shortcuts = ShortcutMap::new(Duration::from_millis(750))?;
        shortcuts.bind(Window, ctrl(KeyS), Command::SavePlan)?;
        shortcuts.bind(Within(LAYERS), ctrl(KeyS), Command::SaveLayer)?;
        shortcuts.bind_sequence(Window, [ctrl(KeyK), ctrl(KeyP)], Command::TogglePanel)?;
        shortcuts.bind_sequence(Window, [ctrl(KeyK), ctrl(KeyF)], Command::Find)?;
        let mut profile = InputProfile::default();
        profile.bind(InputControl::Key(KeyS), "plan.snap")?;
        shortcuts.check_profile(&profile)?;
        Ok(Self {
            view,
            input: WinitProfileAdapter::new(profile),
            shortcuts,
            now: Duration::ZERO,
        })
    }

    fn modifiers(&mut self, modifiers: ModifiersState) -> Result<(), UiError> {
        let event = WindowEvent::ModifiersChanged(modifiers.into());
        let reply = self.input.route_shortcut_event(
            &event,
            &mut self.view,
            &mut (),
            &self.shortcuts,
            self.now,
        )?;
        assert_eq!(reply, KeyboardRoute::State(()));
        Ok(())
    }

    fn stroke(&mut self, key: KeyCode, state: ElementState) -> Result<KeyboardRoute<()>, UiError> {
        self.now += Duration::from_millis(1);
        let event = KeyStroke {
            key: key.into(),
            state,
            text: None,
            repeat: false,
            synthetic: false,
        };
        let searches = self.view.model().searches;
        let result = self.input.route_shortcut_key(
            event,
            &mut self.view,
            &mut (),
            &self.shortcuts,
            self.now,
        )?;
        // Reveal once per search. A later scroll must not snap back to the hit.
        if searches != self.view.model().searches
            && let Some(index) = self.view.model().found
        {
            let rows = list(self.view.size())?;
            self.view.route::<UiError>(|_, _, state| {
                rows.reveal(state, index);
                Ok(Vec::new())
            })?;
            self.view.focus(rows.row_id(&index.to_string()));
            self.input.sync_keyboard_focus(&self.view, &mut ());
        }
        Ok(result)
    }

    fn tap(&mut self, key: KeyCode) -> Result<KeyboardRoute<()>, UiError> {
        let reply = self.stroke(key, ElementState::Pressed)?;
        self.stroke(key, ElementState::Released)?;
        Ok(reply)
    }

    fn pair(&mut self, end: KeyCode) -> Result<(), UiError> {
        assert_eq!(self.tap(KeyK)?, KeyboardRoute::Consumed);
        assert!(self.input.shortcut_deadline().is_some());
        assert_eq!(self.tap(end)?, KeyboardRoute::Ui);
        assert!(self.input.shortcut_deadline().is_none());
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut host = Host::new()?;
    let mounted = host.view.active().layout().paint_order().len();
    assert!(mounted < 16);
    host.modifiers(ModifiersState::CONTROL)?;
    host.pair(KeyF)?;
    assert_eq!(host.view.model().found, Some(COUNT - 1));
    let last = list(SIZE)?.row_id(&(COUNT - 1).to_string());
    assert_eq!(host.view.active().input().focused(), Some(last));
    host.modifiers(ModifiersState::empty())?;
    // The row button resolves its action through the ordinary ActionMap.
    assert_eq!(host.tap(Enter)?, KeyboardRoute::Ui);
    assert_eq!(host.view.model().selected, Some(COUNT - 1));
    host.modifiers(ModifiersState::CONTROL)?;
    assert_eq!(host.tap(KeyS)?, KeyboardRoute::Ui);
    assert_eq!(
        host.view.model().saved,
        Some(Snapshot::Layer("Слой 99999".into()))
    );
    assert_eq!(host.tap(KeyK)?, KeyboardRoute::Consumed);
    host.view.route::<UiError>(|_, _, state| {
        list(SIZE)?.reveal(state, 0);
        Ok(Vec::new())
    })?;
    host.input.sync_keyboard_focus(&host.view, &mut ());
    assert_eq!(host.input.shortcut_deadline(), None);
    assert_eq!(host.tap(KeyP)?, KeyboardRoute::Consumed);
    assert!(host.view.active().visible_bounds(last).is_none());
    assert_eq!(host.view.active().input().focused(), Some(last));
    assert_eq!(host.tap(KeyS)?, KeyboardRoute::Ui);
    assert!(matches!(
        host.view.model().saved,
        Some(Snapshot::Plan { panel: true, .. })
    ));
    host.pair(KeyF)?;
    assert_eq!(host.view.active().input().focused(), Some(last));
    host.pair(KeyP)?;
    assert!(host.view.active().input().focused().is_none());
    assert_eq!(host.tap(KeyS)?, KeyboardRoute::Ui);
    assert_eq!(
        host.view.model().saved,
        Some(Snapshot::Plan {
            selected: Some(COUNT - 1),
            panel: false
        })
    );
    let mut states = Default::default();
    assert!(host.input.emit_frame(&mut states, 1).is_empty());
    host.modifiers(ModifiersState::empty())?;
    assert_eq!(
        host.stroke(KeyS, ElementState::Pressed)?,
        KeyboardRoute::Profile
    );
    assert_eq!(
        host.input.emit_frame(&mut states, 2)[0].phase,
        ActionPhase::Started
    );
    host.stroke(KeyS, ElementState::Released)?;
    assert_eq!(
        host.input.emit_frame(&mut states, 3)[0].phase,
        ActionPhase::Canceled
    );
    println!(
        "{COUNT} слоёв, {mounted} виджетов. Найден слой 99999. Ctrl+S сохранил слой, затем план. S вернулась профилю."
    );
    if std::env::args().skip(1).any(|s| s == "--bench") {
        benchmark(host)?;
    }
    Ok(())
}

fn benchmark(mut host: Host) -> Result<(), Box<dyn Error>> {
    for id in 4..MAX_SHORTCUTS {
        host.shortcuts
            .bind(Within(WidgetId::new(id as u64)), ctrl(KeyS), Command::Find)?;
    }
    host.modifiers(ModifiersState::CONTROL)?;
    host.pair(KeyP)?;
    assert!(host.view.focus(list(SIZE)?.row_id("99999")));
    let n = 100_000;
    let start = Instant::now();
    for _ in 0..n {
        black_box(host.tap(black_box(KeyS))?);
    }
    let scoped = start.elapsed() / n;
    assert!(matches!(host.view.model().saved, Some(Snapshot::Layer(_))));
    let n = 2_000;
    let start = Instant::now();
    for _ in 0..n {
        host.pair(black_box(KeyP))?;
    }
    let toggle = start.elapsed() / n;
    assert!(host.view.model().panel);
    println!(
        "{MAX_SHORTCUTS} сочетаний. Ctrl+S с отпусканием в списке {scoped:?}, Ctrl+K Ctrl+P с перестройкой панели {toggle:?}."
    );
    Ok(())
}
