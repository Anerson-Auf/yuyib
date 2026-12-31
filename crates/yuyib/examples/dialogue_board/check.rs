//! Edit, export and play a new ending entirely in memory.

use super::{
    history::{Edit, History},
    play::Play,
    walk::STORY,
};
use yuyib::gameplay::dialogue::json::DialogueFile;

const QUESTION: usize = 1;
const LINE: &str = "Четвёртый мигает в тумане. Что делать?";
const CAPTION: &str = "Включи прожектор на мысе.";
const ENDING: &str = "Луч поймал лодку! Мыс, встречай нас у пирса.";

fn play_branch(file: &DialogueFile, choice: usize, end: usize) -> Result<usize, String> {
    let question = file.nodes.get(QUESTION).ok_or("Missing edited line")?;
    let reply = question.choices.get(choice).ok_or("Missing new reply")?;
    let ending = file.nodes.get(end).ok_or("Missing new ending")?;
    if file.nodes.len() != end + 1
        || question.text != LINE
        || reply.text != CAPTION
        || reply.next.as_ref() != Some(&ending.id)
        || ending.text != ENDING
        || !ending.choices.is_empty()
    {
        return Err("Edited text, reply or link did not survive export".into());
    }

    let mut play = Play::start(file)?;
    play.choose(0)?;
    // The first reply here is hidden until the player has heard the rhythm.
    // Choosing by source index must still reach the newly appended reply.
    if play.node() != Some(QUESTION)
        || play.visible().contains(&0)
        || !play.visible().contains(&choice)
    {
        return Err("Unexpected visible replies at the edited question".into());
    }
    play.choose(choice)?;
    if play.node() != Some(end) || !play.visible().is_empty() || !play.used(QUESTION, choice) {
        return Err("New reply did not reach its ending".into());
    }
    play.finish()?;
    if play.node().is_some() {
        return Err("Playthrough did not finish".into());
    }
    Ok(play.steps())
}

fn verify_undo_redo(
    history: &mut History,
    original: &DialogueFile,
    exported: &DialogueFile,
    edits: usize,
) -> Result<(), String> {
    for remaining in (0..edits).rev() {
        if !history.undo() || history.dirty() != (remaining > 0) || !history.can_redo() {
            return Err(format!("Undo failed with {remaining} edits remaining"));
        }
    }
    if history.can_undo() || history.file() != original {
        return Err("Undo did not restore the original dialogue".into());
    }
    for step in 1..=edits {
        if !history.redo() || !history.dirty() || !history.can_undo() {
            return Err(format!("Redo failed at edit {step}"));
        }
    }
    if history.can_redo() || history.file() != exported {
        return Err("Redo did not restore the exported dialogue".into());
    }
    Ok(())
}

pub(super) fn exercise() -> Result<String, String> {
    let original = DialogueFile::decode(STORY.as_bytes()).map_err(|e| e.to_string())?;
    let initial_bytes = original.encode().map_err(|e| e.to_string())?.len();
    let choice = original
        .nodes
        .get(QUESTION)
        .ok_or("Missing question")?
        .choices
        .len();
    let end = original.nodes.len();
    let mut history = History::new(original.clone());
    if history.dirty() || history.can_undo() || history.can_redo() {
        return Err("Expected a clean document with empty history".into());
    }
    let edits = [
        Edit::Text {
            node: QUESTION,
            text: LINE.into(),
        },
        Edit::AddChoice {
            node: QUESTION,
            text: "Дать свет.".into(),
        },
        Edit::Caption {
            node: QUESTION,
            choice,
            text: CAPTION.into(),
        },
        Edit::AddNode {
            from: Some((QUESTION, choice)),
            text: ENDING.into(),
        },
    ];
    let count = edits.len();
    for edit in edits {
        if !history.apply(edit)? || !history.dirty() || !history.can_undo() || history.can_redo() {
            return Err("Expected one unsaved change per edit".into());
        }
    }

    let bytes = history.file().encode().map_err(|e| e.to_string())?;
    let exported = DialogueFile::decode(&bytes).map_err(|e| e.to_string())?;
    if &exported != history.file() {
        return Err("Export changed the dialogue".into());
    }
    let steps = play_branch(&exported, choice, end)?;
    verify_undo_redo(&mut history, &original, &exported, count)?;

    // Simulate a successful save, then submit a stale link to the undone node.
    history.mark_saved();
    if history.dirty() {
        return Err("Saved revision is still marked dirty".into());
    }
    if !history.undo() || !history.dirty() {
        return Err("Undo across the saved revision did not mark the document dirty".into());
    }
    let before = history.file().clone();
    let reply = before
        .nodes
        .get(QUESTION)
        .and_then(|node| node.choices.get(choice));
    if before.nodes.len() != end || reply.is_none_or(|c| c.text != CAPTION || c.next.is_some()) {
        return Err("Undo should leave the edited reply without its destination".into());
    }
    let stale = Edit::Link {
        node: QUESTION,
        choice,
        to: Some(end),
    };
    if history.apply(stale).is_ok()
        || history.file() != &before
        || !history.dirty()
        || !history.can_undo()
        || !history.can_redo()
    {
        return Err("Invalid link was accepted or changed history".into());
    }
    if !history.redo() || history.dirty() || history.can_redo() || history.file() != &exported {
        return Err("Could not recover the saved revision after rejecting a link".into());
    }

    Ok(format!(
        "Branch OK ({count} edits, {end} -> {} nodes, {steps} play steps, {initial_bytes} -> {} JSON bytes, undo/redo)",
        exported.nodes.len(),
        bytes.len()
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn edited_branch_plays_and_survives_undo_redo() {
        super::exercise().unwrap();
    }
}
