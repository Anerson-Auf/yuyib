//! Windowless round trip and playthrough of the bundled dialogue.

use super::play::Play;
use yuyib::gameplay::dialogue::json::DialogueFile;

pub(super) const STORY: &str = include_str!("story.ydialogue");

fn scene(play: &Play, node: usize, choices: &[usize]) -> Result<(), String> {
    if play.node() != Some(node) || play.visible() != choices {
        return Err(format!(
            "На шаге {} ожидался узел {node} с ответами {choices:?}, получены {:?} и {:?}.",
            play.steps(),
            play.node(),
            play.visible()
        ));
    }
    Ok(())
}

pub(super) fn check() -> Result<String, String> {
    let source = DialogueFile::decode(STORY.as_bytes()).map_err(|e| e.to_string())?;
    let bytes = source.encode().map_err(|e| e.to_string())?;
    let file = DialogueFile::decode(&bytes).map_err(|e| e.to_string())?;
    if file != source {
        return Err("После экспорта диалог изменился.".into());
    }
    let graph = file.build().map_err(|e| e.to_string())?;
    if graph.start().as_str() != "эфир" {
        return Err("Диалог должен начинаться с ночного эфира.".into());
    }

    let mut play = Play::start(&file)?;
    scene(&play, 0, &[0, 1])?;
    play.choose(0)?;
    scene(&play, 1, &[1, 2])?;
    if play.choose(0).is_ok() || play.steps() != 1 || play.used(1, 0) {
        return Err("Скрытый ответ сработал до передачи ритма.".into());
    }
    play.choose(1)?;
    scene(&play, 2, &[0, 1])?;
    play.choose(0)?;
    scene(&play, 1, &[0, 2])?;
    if play.visits(1) != 2 || !play.used(2, 0) {
        return Err("Второй визит после передачи ритма не отмечен.".into());
    }
    if !play.back() || play.visits(1) != 1 || play.used(2, 0) {
        return Err("Не удалось отменить передачу ритма.".into());
    }
    scene(&play, 2, &[0, 1])?;
    play.choose(0)?;
    scene(&play, 1, &[0, 2])?;
    play.choose(0)?;
    scene(&play, 3, &[0, 1])?;
    play.choose(0)?;
    scene(&play, 6, &[])?;
    if file.nodes.get(6).is_none_or(|node| node.id != "маяк") {
        return Err("Вместо четвёртого маяка открылась другая концовка.".into());
    }
    play.finish()?;
    if play.node().is_some() || play.steps() != 6 {
        return Err("Не удалось завершить сеанс связи за шесть шагов.".into());
    }

    let edges: usize = file.nodes.iter().map(|node| node.choices.len()).sum();
    Ok(format!(
        "Частота прилива · {} узлов · {edges} связей · {} шагов",
        file.nodes.len(),
        play.steps()
    ))
}

#[cfg(test)]
mod tests {
    use super::{DialogueFile, Play, STORY, check};

    #[test]
    fn fourth_beacon_survives_export_and_undo() {
        check().unwrap();
    }

    #[test]
    fn bay_and_rescue_boat_endings() {
        let file = DialogueFile::decode(STORY.as_bytes()).unwrap();
        let paths: [(&[usize], &str); 3] = [
            (&[1, 1], "бухта"),
            (&[0, 2], "катер"),
            (&[1, 0, 0, 1], "катер"),
        ];
        for (path, ending) in paths {
            let mut play = Play::start(&file).unwrap();
            for &choice in path {
                play.choose(choice).unwrap();
            }
            assert_eq!(file.nodes[play.node().unwrap()].id, ending);
            assert!(play.visible().is_empty());
            play.finish().unwrap();
            assert_eq!(play.node(), None);
            assert_eq!(play.steps(), path.len() + 1);
        }
    }
}
