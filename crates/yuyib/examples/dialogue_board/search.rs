//! Search the source graph, including choices hidden during a playthrough.

use yuyib::gameplay::dialogue::json::DialogueFile;

fn append_field(out: &mut String, field: &str) {
    // A word cannot span the end of one field and the start of the next.
    if !out.is_empty() {
        out.push(' ');
    }
    for ch in field.chars().flat_map(char::to_lowercase) {
        match ch {
            'ё' => out.push('е'),
            '\u{308}' if out.ends_with('е') => {} // Decomposed ё.
            _ => out.push(ch),
        }
    }
}

/// All whitespace-separated terms and filters must match the same node.
/// A full node ID takes priority after removing filters. Ties keep source order.
pub(super) fn find(file: &DialogueFile, query: &str, reachable: &[bool]) -> Vec<usize> {
    let mut folded = String::with_capacity(query.len());
    append_field(&mut folded, query);
    let mut words = Vec::new();
    let mut island = false;
    let mut ending = false;
    let mut condition = false;
    let mut effect = false;
    for word in folded.split_whitespace() {
        match word {
            "#остров" => island = true,
            "#финал" => ending = true,
            "#условие" => condition = true,
            "#эффект" => effect = true,
            _ => words.push(word),
        }
    }
    words.sort_unstable();
    words.dedup();

    let mut exact = Vec::new();
    let mut hits = Vec::with_capacity(file.nodes.len());
    let mut text = String::new();
    for (index, node) in file.nodes.iter().enumerate() {
        // A missing reachability entry is not evidence of an isolated node.
        if island && reachable.get(index) != Some(&false) {
            continue;
        }
        let choices = &node.choices;
        if ending && !choices.is_empty() && choices.iter().all(|c| c.next.is_some()) {
            continue;
        }
        if condition && choices.iter().all(|c| c.requires.is_empty()) {
            continue;
        }
        if effect && node.enter.is_empty() && choices.iter().all(|c| c.effects.is_empty()) {
            continue;
        }
        if words.is_empty() {
            hits.push(index);
            continue;
        }

        text.clear();
        append_field(&mut text, &node.id);
        if words == [text.as_str()] {
            exact.push(index);
            continue;
        }
        if let Some(speaker) = &node.speaker {
            append_field(&mut text, speaker);
        }
        append_field(&mut text, &node.text);
        for choice in choices {
            append_field(&mut text, &choice.id);
            append_field(&mut text, &choice.text);
        }
        if words.iter().all(|word| text.contains(*word)) {
            hits.push(index);
        }
    }
    if exact.is_empty() {
        return hits;
    }
    exact.extend(hits);
    exact
}

#[cfg(test)]
mod tests {
    use super::{DialogueFile, find};

    #[test]
    fn radio_search_combines_fields_and_includes_hidden_answers() {
        let file = DialogueFile::decode(include_bytes!("story.ydialogue")).unwrap();
        assert_eq!(find(&file, "  \t ", &[]), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(find(&file, "КаТЁр", &[]), [5, 1, 3]);
        assert_eq!(find(&file, "ПРИЕ\u{308}М #Финал", &[]), [6]);
        assert_eq!(find(&file, "#ЭФФЕКТ повтор", &[]), [2]);
        let query = "Яна #УСЛОВИЕ четвЕртый вспышки настучи Яна";
        assert_eq!(find(&file, query, &[]), [1]);
        assert!(find(&file, "ЯнаЧетвёртый", &[]).is_empty());
        assert!(find(&file, "слышно #условие", &[]).is_empty());
    }

    #[test]
    fn filters_intersect_and_folded_id_ties_stay_in_source_order() {
        let file = DialogueFile::decode(
            r#"{"version":1,"id":"forest","start":"a","nodes":[
              {"id":"a","text":"Ёлка","choices":[
                {"id":"go","text":"В лес","next":"Ёлка"},
                {"id":"exit","text":"Домой"}
              ]},
              {"id":"b","text":"ЕЛКА","enter":[{"op":"set_flag","id":"snow"}],
               "choices":[{"id":"loop","text":"Снова","next":"b",
                 "requires":[{"op":"flag_set","id":"snow"}]}]},
              {"id":"Ёлка","text":"Хвоя"},
              {"id":"елка","text":"Снег"}
            ]}"#
            .as_bytes(),
        )
        .unwrap();
        let mask = &[true, false, true, false];
        assert_eq!(find(&file, "елка", mask), [2, 3, 0, 1]);
        assert_eq!(find(&file, "ёлка #финал", mask), [2, 3, 0]);
        assert_eq!(find(&file, "#ОСТРОВ", mask), [1, 3]);
        assert_eq!(find(&file, "#остров #эффект #условие ёлка", mask), [1]);
        assert_eq!(find(&file, "#остров #финал", mask), [3]);
        assert!(find(&file, "#остров", &[true]).is_empty());
    }
}
