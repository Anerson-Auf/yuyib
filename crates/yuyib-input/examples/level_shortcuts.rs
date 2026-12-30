//! Two separate editor sessions using the same shortcut file. The first
//! exits before the second builds a new view. Add `--bench` for import timings.

use std::{
    error::Error,
    fs,
    hint::black_box,
    path::{Path, PathBuf},
    process::{self, Command},
    time::{Duration, Instant},
};

use winit::{
    event::{ElementState, WindowEvent},
    keyboard::{
        KeyCode::{self, *},
        ModifiersState,
    },
};
use yuyib_input::{
    InputControl, InputProfile, KeyChord, KeyStroke, KeyboardRoute, MAX_SHORTCUTS, ShortcutProfile,
    ShortcutRegistry, WinitProfileAdapter,
};
use yuyib_ui::{
    Size, UiError, UiInputState, WidgetId,
    components::{Element, View, ViewState, button, column},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const CTRL: ModifiersState = ModifiersState::CONTROL;
const LEVELS: [(&str, &str); 3] = [
    ("lower", "Этаж 1"),
    ("middle", "Этаж 2"),
    ("upper", "Этаж 3"),
];

#[derive(Clone, PartialEq)]
struct Levels {
    root: WidgetId,
    open: bool,
    selection: Option<&'static str>,
    saved: Option<&'static str>,
    saved_project: bool,
}

#[derive(Clone)]
enum Edit {
    Toggle,
    Select(&'static str),
    SaveLevel,
    SaveProject,
}

impl Levels {
    fn panel(&self) -> WidgetId {
        self.root.child("levels")
    }
}

impl View for Levels {
    type Action = Edit;

    fn update(&mut self, action: Edit) {
        match action {
            Edit::Toggle => self.open = !self.open,
            Edit::Select(key) => self.selection = Some(key),
            Edit::SaveLevel => self.saved = self.selection,
            Edit::SaveProject => self.saved_project = true,
        }
    }

    fn render(&self, _: Size, _: &mut UiInputState) -> std::result::Result<Element<Edit>, UiError> {
        let header = if self.open {
            "Скрыть уровни"
        } else {
            "Открыть уровни"
        };
        let view = column(self.root).child(button(self.root.child("toggle"), header, Edit::Toggle));
        if !self.open {
            return Ok(view);
        }
        let mut panel = column(self.panel());
        for (key, label) in LEVELS {
            panel = panel.child(button(self.panel().child(key), label, Edit::Select(key)));
        }
        Ok(view.child(panel))
    }
}

fn ctrl(key: KeyCode) -> KeyChord {
    KeyChord::new(key, CTRL)
}

struct Session {
    view: ViewState<Levels>,
    input: WinitProfileAdapter,
    commands: ShortcutRegistry<Edit>,
    now: Duration,
}

impl Session {
    fn new(root: u64, open: bool) -> Result<Self> {
        let model = Levels {
            root: WidgetId::new(root),
            open,
            selection: None,
            saved: None,
            saved_project: false,
        };
        let panel = model.panel();
        let mut devices = InputProfile::default();
        devices.bind(InputControl::Key(KeyS), "canvas.snap")?;
        let mut input = WinitProfileAdapter::new(devices);
        let mut commands = ShortcutRegistry::new(Duration::from_millis(750))?;
        commands.register("project.save", Edit::SaveProject)?;
        commands.register("panel.toggle", Edit::Toggle)?;
        commands.register_in("levels", "level.save", Edit::SaveLevel)?;
        let mut defaults = ShortcutProfile::default();
        defaults.set("project.save", ctrl(KeyS))?;
        defaults.set("panel.toggle", [ctrl(KeyK), ctrl(KeyP)])?;
        defaults.set("level.save", ctrl(KeyS))?;
        commands.apply(&mut input, defaults, |_| open.then_some(panel))?;
        Ok(Self {
            view: ViewState::new(model, Size::new(360, 240))?,
            input,
            commands,
            now: Duration::ZERO,
        })
    }

    fn modifiers(&mut self, state: ModifiersState) -> Result<()> {
        self.input.route_shortcut_event(
            &WindowEvent::ModifiersChanged(state.into()),
            &mut self.view,
            &mut (),
            self.commands.map(),
            self.now,
        )?;
        Ok(())
    }

    fn tap(&mut self, code: KeyCode, text: Option<&str>) -> Result<KeyboardRoute<()>> {
        let open = self.view.model().open;
        let mut pressed = KeyboardRoute::Consumed;
        for state in [ElementState::Pressed, ElementState::Released] {
            self.now += Duration::from_millis(1);
            let key = KeyStroke {
                key: code.into(),
                state,
                text: text.filter(|_| state.is_pressed()),
                repeat: false,
                synthetic: false,
            };
            let route = self.input.route_shortcut_key(
                key,
                &mut self.view,
                &mut (),
                self.commands.map(),
                self.now,
            )?;
            if state.is_pressed() {
                pressed = route;
                let model = self.view.model();
                if model.open != open {
                    self.commands.remount(&mut self.input, |name| {
                        (name == "levels" && model.open).then(|| model.panel())
                    })?;
                }
            }
        }
        Ok(pressed)
    }
}

fn edit(file: &Path) -> Result<()> {
    let mut session = Session::new(42, true)?;
    let panel = session.view.model().panel();
    let mut custom = session.commands.profile().clone();
    assert!(custom.unbind("project.save"));
    custom.set("panel.toggle", [ctrl(KeyK), ctrl(KeyL)])?;
    custom.set(
        "level.save",
        KeyChord::new(KeyS, CTRL | ModifiersState::SHIFT),
    )?;
    session
        .commands
        .apply_and_save(&mut session.input, custom, file, |_| Some(panel))?;
    session.modifiers(CTRL)?;
    assert_eq!(session.tap(KeyS, None)?, KeyboardRoute::Consumed);
    assert!(!session.view.model().saved_project);
    println!(
        "Сеанс {}. Панель {panel:?}. Изменены две команды, снята привязка проекта.",
        process::id()
    );
    Ok(())
}

fn restore(file: &Path) -> Result<()> {
    use KeyboardRoute::{Consumed, Ui};

    let mut session = Session::new(703, false)?;
    let panel = session.view.model().panel();
    assert_ne!(panel, WidgetId::new(42).child("levels"));
    let devices = session.input.profile().to_bytes();
    session.modifiers(CTRL)?;
    assert_eq!(session.tap(KeyK, None)?, Consumed);
    assert!(session.input.shortcut_deadline().is_some());
    session.commands.load(&mut session.input, file, |_| None)?;
    assert_eq!(session.input.shortcut_deadline(), None);
    assert_eq!(session.input.profile().to_bytes(), devices);
    assert_eq!(session.tap(KeyL, None)?, Consumed);
    assert_eq!(session.tap(KeyS, None)?, Consumed);
    assert!(!session.view.model().saved_project);
    assert_eq!(session.tap(KeyK, Some("л"))?, Consumed);
    assert_eq!(session.tap(KeyP, Some("з"))?, Consumed);
    assert!(!session.view.model().open);
    assert_eq!(session.tap(KeyK, Some("л"))?, Consumed);
    assert_eq!(session.tap(KeyL, Some("д"))?, Ui);
    let (key, label) = LEVELS[2];
    assert!(session.view.focus(panel.child(key)));
    session.modifiers(ModifiersState::empty())?;
    assert_eq!(session.tap(Enter, None)?, Ui);
    assert_eq!(session.view.model().selection, Some(key));
    session.modifiers(CTRL)?;
    assert_eq!(session.tap(KeyS, Some("ы"))?, Consumed);
    session.modifiers(CTRL | ModifiersState::SHIFT)?;
    assert_eq!(session.tap(KeyS, Some("Ы"))?, Ui);
    assert_eq!(session.view.model().saved, Some(key));
    session.modifiers(CTRL)?;
    assert_eq!(session.tap(KeyK, None)?, Consumed);
    assert_eq!(session.tap(KeyL, None)?, Ui);
    assert!(!session.view.model().open);
    session.modifiers(CTRL | ModifiersState::SHIFT)?;
    assert_eq!(session.tap(KeyS, None)?, Consumed);
    assert!(
        session
            .input
            .emit_frame(&mut Default::default(), 1)
            .is_empty()
    );
    println!(
        "Сеанс {}. Панель {panel:?} открыта через Ctrl+K, Ctrl+L. Выбор «{label}» сохранён через Ctrl+Shift+S.",
        process::id()
    );
    Ok(())
}

fn benchmark(maximal: bool) -> Result<()> {
    let mut input = WinitProfileAdapter::new(InputProfile::default());
    let mut commands = ShortcutRegistry::new(Duration::from_millis(750))?;
    let mut bindings = ShortcutProfile::default();
    let strokes = if maximal {
        [KeyChord::new(
            NumpadMemorySubtract,
            CTRL | ModifiersState::SHIFT | ModifiersState::SUPER,
        ); 2]
    } else {
        [ctrl(KeyK), ctrl(KeyS)]
    };
    for i in 0..MAX_SHORTCUTS {
        let name = if maximal {
            format!("level.{i:053}.save")
        } else {
            format!("level.{i}.save")
        };
        let panel = format!("panel.{i}");
        commands.register_in(&panel, &name, Edit::SaveLevel)?;
        bindings.set(&name, strokes)?;
    }
    let bytes = bindings.to_bytes();
    let start = Instant::now();
    for _ in 0..1000 {
        let candidate = ShortcutProfile::from_bytes(black_box(&bytes))?;
        commands.apply(&mut input, candidate, |name| {
            Some(WidgetId::new(703).child(name))
        })?;
        black_box(commands.map());
    }
    let elapsed = start.elapsed() / 1000;
    assert_eq!(commands.profile(), &bindings);
    println!(
        "{MAX_SHORTCUTS} команд, {} байт. Разбор, проверка и установка в памяти за {elapsed:?} в среднем.",
        bytes.len()
    );
    Ok(())
}

// The demo never accepts a writable path from the command line.
fn session_dir(id: u32) -> PathBuf {
    std::env::temp_dir().join(format!("yuyib-level-shortcuts-{id}"))
}

fn run(stage: &str) -> Result<()> {
    let mut child = Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = child.arg(stage).arg(process::id().to_string()).output()?;
    if !output.status.success() {
        return Err(format!(
            "{stage} failed ({}) {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    print!("{}", String::from_utf8(output.stdout)?);
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let flag = args.next();
    if let Some(stage @ ("--edit-session" | "--restore-session")) = flag.as_deref() {
        let id = args.next().ok_or("missing session id")?.parse::<u32>()?;
        let dir = session_dir(id);
        if !fs::symlink_metadata(&dir)?.is_dir() || args.next().is_some() {
            return Err("invalid session directory or arguments".into());
        }
        let file = dir.join("levels.shortcuts");
        if stage == "--restore-session" {
            return restore(&file);
        }
        if file.try_exists()? {
            return Err("expected a fresh session".into());
        }
        return edit(&file);
    }
    if !matches!(flag.as_deref(), None | Some("--bench")) || args.next().is_some() {
        return Err("expected --bench or no arguments".into());
    }
    let dir = session_dir(process::id());
    fs::create_dir(&dir)?;
    let result = run("--edit-session").and_then(|()| run("--restore-session"));
    let file = dir.join("levels.shortcuts");
    let removed = fs::remove_file(file);
    let cleaned = fs::remove_dir(dir);
    result?;
    removed?;
    cleaned?;
    if flag.is_some() {
        benchmark(false)?;
        benchmark(true)?;
    }
    Ok(())
}
