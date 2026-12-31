//! Test a dialogue with real Native UI button presses and no window.
//!
//! ```text
//! cargo run -p yuyib --no-default-features --features dialogue-json,ui --example dialogue_asset
//! ```

use std::{error::Error, fs::File, io::Read, path::Path};
use yuyib::{
    app::{
        ApplicationUi, DIALOGUE_CONTINUE_WIDGET_KEY, DialogueOverlayContent, dialogue_overlay_tree,
    },
    assets::{ImportSource, ImporterRegistry},
    gameplay::{
        DialogueChoiceId, DialoguePresentation, DialogueSession, StoryFlags,
        dialogue::json::{DialogueJsonImporter, MAX_SOURCE_BYTES},
    },
    ui::{Point, PointerInput, Size, UiAction, UiInputState, UiTree, WidgetId, handle_input},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const PAGE: usize = 6;
const PREV: &str = "dlg-previous";
const NEXT: &str = "dlg-next";

fn panel(p: &DialoguePresentation, start: usize) -> Result<(UiTree, usize)> {
    let mut content = DialogueOverlayContent::line(&p.text);
    content.speaker.clone_from(&p.speaker);
    let mut buttons: Vec<_> = p
        .choices
        .iter()
        .skip(start)
        .take(PAGE)
        .map(|choice| (choice.id.widget_key(), choice.text.clone()))
        .collect();
    if start > 0 {
        buttons.push((PREV.into(), "Назад".into()));
    }
    if start + PAGE < p.choices.len() {
        buttons.push((NEXT.into(), "Ещё".into()));
    }
    let count = buttons.len().max(1);
    Ok((
        dialogue_overlay_tree(&content.with_choices(buttons))?,
        count,
    ))
}

fn press(ui: &mut ApplicationUi, id: WidgetId, size: Size) -> Result<()> {
    let layout = ui.layout_for(size)?.clone();
    let bounds = layout.bounds(id).ok_or("Button is not visible")?;
    let pos = Point::new(
        bounds.origin.x + i32::try_from(bounds.size.width / 2)?,
        bounds.origin.y + i32::try_from(bounds.size.height / 2)?,
    );
    let mut state = UiInputState::default();
    handle_input(
        ui.tree(),
        &layout,
        &mut state,
        PointerInput::PrimaryDown(pos),
    )?;
    let response = handle_input(ui.tree(), &layout, &mut state, PointerInput::PrimaryUp(pos))?;
    if !response.actions().contains(&UiAction::Clicked(id)) {
        return Err("button was not activated".into());
    }
    Ok(())
}

fn run(bytes: &[u8], actions: &[String]) -> Result<bool> {
    let mut registry = ImporterRegistry::default();
    registry.register(DialogueJsonImporter)?;
    let output = registry.import(ImportSource::new("panel.ydialogue", bytes))?;
    for note in output.diagnostics {
        eprintln!("{}  {}", note.code, note.message);
    }
    let mut flags = StoryFlags::new();
    let (mut session, _, _) = DialogueSession::start(output.asset, &mut flags, None);
    let mut view = None::<ApplicationUi>;
    let mut actions = actions.iter();
    let size = Size::new(1080, 768);
    let mut start = 0;
    while let Some(presentation) = session.presentation(&flags) {
        let (tree, count) = panel(&presentation, start)?;
        let ui = if let Some(ui) = &mut view {
            ui.replace_tree(tree);
            ui
        } else {
            view.insert(ApplicationUi::new(tree))
        };
        if ui.layout_for(size)?.focus_order().count() != count {
            return Err("Unexpected button count".into());
        }
        println!("{}  {}", presentation.node, presentation.text);
        for choice in presentation.choices.iter().skip(start).take(PAGE) {
            println!("  {}  {}", choice.id, choice.text);
        }
        if start > 0 {
            println!("  @prev  Назад");
        }
        if start + PAGE < presentation.choices.len() {
            println!("  @next  Ещё");
        }
        if presentation.choices.is_empty() {
            println!("  @  Продолжить");
        }
        let Some(next) = actions.next() else {
            return Ok(false);
        };
        match next.as_str() {
            "@prev" => {
                press(ui, WidgetId::from_key(PREV), size)?;
                start = start.checked_sub(PAGE).ok_or("Already on the first page")?;
                continue;
            }
            "@next" => {
                press(ui, WidgetId::from_key(NEXT), size)?;
                start += PAGE;
                continue;
            }
            "@" => {
                press(ui, WidgetId::from_key(DIALOGUE_CONTINUE_WIDGET_KEY), size)?;
                session.acknowledge(&flags)?;
            }
            choice => {
                let id = DialogueChoiceId::from(choice);
                press(ui, WidgetId::from_key(&id.widget_key()), size)?;
                session.choose(&id, &mut flags, None)?;
            }
        }
        start = 0;
    }
    if actions.next().is_some() {
        return Err("Unexpected choice after end".into());
    }
    println!("Диалог завершён");
    Ok(true)
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(path) = args.next() {
        if !Path::new(&path).symlink_metadata()?.is_file() {
            return Err("Expected a regular file".into());
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(u64::try_from(MAX_SOURCE_BYTES)? + 1)
            .read_to_end(&mut bytes)?;
        let actions = args
            .map(|s| s.into_string().map_err(|_| "Choice ID must be UTF-8"))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        run(&bytes, &actions)?;
    } else {
        let bytes = include_bytes!("../../yuyib-gameplay/examples/panel.ydialogue");
        let done = run(bytes, &["test".into(), "result".into(), "@".into()])?;
        if !done {
            return Err("Demo did not finish".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &[u8] = include_bytes!("../../yuyib-gameplay/examples/panel.ydialogue");

    #[test]
    fn large_nodes_keep_every_choice_inside_the_panel_and_keyboard_order() {
        use yuyib::gameplay::dialogue::json::{DialogueFile, MAX_OPTIONS};
        use yuyib::ui::{KeyboardInput, handle_keyboard_input};
        let mut file = DialogueFile::decode(FILE).unwrap();
        let choice = file.nodes[0].choices[2].clone();
        file.nodes[0].choices = (0..MAX_OPTIONS)
            .map(|i| {
                let mut item = choice.clone();
                item.id = format!("item{i}");
                item.text = format!("Option {i}");
                item
            })
            .collect();
        let bytes = file.encode().unwrap();
        let mut flags = StoryFlags::new();
        let (session, _, _) = DialogueSession::start(file.build().unwrap(), &mut flags, None);
        let p = session.presentation(&flags).unwrap();
        for start in (0..MAX_OPTIONS).step_by(PAGE) {
            let (tree, count) = panel(&p, start).unwrap();
            let mut ui = ApplicationUi::new(tree);
            let layout = ui.layout_for(Size::new(1080, 768)).unwrap().clone();
            let bounds = layout.bounds(WidgetId::from_key("dlg-panel")).unwrap();
            let mut state = UiInputState::default();
            assert!(count <= PAGE + 2);
            for id in layout.focus_order() {
                let b = layout.bounds(id).unwrap();
                assert!(bounds.contains(b.origin));
                assert!(bounds.contains(Point::new(
                    b.origin.x + i32::try_from(b.size.width).unwrap() - 1,
                    b.origin.y + i32::try_from(b.size.height).unwrap() - 1
                )));
                handle_keyboard_input(ui.tree(), &layout, &mut state, KeyboardInput::Tab).unwrap();
                let activated =
                    handle_keyboard_input(ui.tree(), &layout, &mut state, KeyboardInput::Enter)
                        .unwrap();
                assert!(activated.actions().contains(&UiAction::Activated(id)));
            }
        }
        let mut path = vec!["@next".to_owned(); (MAX_OPTIONS - 1) / PAGE];
        assert!(!run(&bytes, &path).unwrap());
        for hidden in ["@next", "item0"] {
            path.push(hidden.into());
            assert!(run(&bytes, &path).is_err());
            path.pop();
        }
        path.push(format!("item{}", MAX_OPTIONS - 1));
        assert!(run(&bytes, &path).unwrap());
        assert!(run(&bytes, &["@next".into(), "@prev".into(), "item0".into()]).unwrap());
        assert!(run(&bytes, &["@prev".into()]).is_err());
    }

    #[test]
    fn native_buttons_follow_visible_choices() {
        assert!(!run(FILE, &[]).unwrap());
        assert!(run(FILE, &["test".into(), "result".into(), "@".into()]).unwrap());
        assert!(run(FILE, &["cancel".into()]).unwrap());
        for hidden in ["result", "@", "missing"] {
            assert!(run(FILE, &[hidden.into()]).is_err());
        }
        assert!(run(FILE, &["cancel".into(), "test".into()]).is_err());
    }
}
