use super::*;
use std::{sync::Barrier, thread};

const SOURCE: &[u8] =
    br#"{"version":1,"id":"port","start":"intro","nodes":[{"id":"intro","text":"Hello!"}]}"#;

struct TestDir(PathBuf);

impl TestDir {
    fn new(name: &str) -> Self {
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("yuyib-dialogue-{pid}-{name}"));
        // Never reuse a directory or take ownership of someone else's files.
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn count(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn automatic_copies_preserve_source_stem_contents_and_occupied_names() {
    // Check the cwd default without writing there or changing the process cwd.
    assert_eq!(
        edited_path(None, 1).unwrap(),
        Path::new("dialogue-edited.ydialogue")
    );
    let dir = TestDir::new("copies");
    let input = dir.0.join("Маяк.глава.ydialogue");
    let occupied = dir.0.join("Маяк.глава-edited-2.ydialogue");
    let stale = dir
        .0
        .join(format!(".yuyib-dialogue-{}-0.tmp", std::process::id()));
    fs::write(&input, SOURCE).unwrap();
    fs::write(&occupied, b"unrelated").unwrap();
    fs::write(&stale, b"in use").unwrap();

    let mut file = read_dialogue(&input).unwrap();
    file.nodes[0].text = "Первая строка\nЕщё одна".into();
    let first = save_copy(&file, Some(&input), None).unwrap();
    assert_eq!(first, dir.0.join("Маяк.глава-edited.ydialogue"));
    assert_eq!(read_dialogue(&first).unwrap(), file);
    let before = fs::read(&first).unwrap();
    file.nodes[0].text.push('!');
    let third = save_copy(&file, Some(&input), None).unwrap();
    assert_eq!(third, dir.0.join("Маяк.глава-edited-3.ydialogue"));
    assert_eq!(read_dialogue(&third).unwrap(), file);
    assert_eq!(fs::read(&first).unwrap(), before);
    assert_eq!(fs::read(&input).unwrap(), SOURCE);
    assert_eq!(fs::read(occupied).unwrap(), b"unrelated");
    assert_eq!(fs::read(stale).unwrap(), b"in use");
    assert_eq!(dir.count(), 5);
}

#[test]
fn explicit_output_never_falls_back_to_another_name_or_replaces_a_link() {
    let dir = TestDir::new("exact");
    let input = dir.0.join("original.ydialogue");
    let alias = dir.0.join("alias.ydialogue");
    let occupied = dir.0.join("copy.ydialogue");
    fs::write(&input, SOURCE).unwrap();
    fs::hard_link(&input, &alias).unwrap();
    fs::write(&occupied, b"unrelated").unwrap();
    let mut file = read_dialogue(&input).unwrap();
    file.nodes[0].text = "Исправлено".into();
    for path in [
        &input,
        &alias,
        &occupied,
        &dir.0.join("copy.ydialogue.bak"),
        &dir.0.join("copy"),
    ] {
        assert!(save_copy(&file, Some(&input), Some(path)).is_err());
    }
    assert_eq!(fs::read(&input).unwrap(), SOURCE);
    assert_eq!(fs::read(alias).unwrap(), SOURCE);
    assert_eq!(fs::read(occupied).unwrap(), b"unrelated");
    assert_eq!(dir.count(), 3);

    // A vanished source must not be silently recreated as the export.
    fs::remove_file(&input).unwrap();
    assert!(save_copy(&file, Some(&input), Some(&input)).is_err());
    assert!(!input.exists());
    assert_eq!(dir.count(), 2);
}

#[test]
fn concurrent_writers_share_neither_temporary_files_nor_final_names() {
    let dir = TestDir::new("race");
    let input = dir.0.join("source.ydialogue");
    let exact = dir.0.join("export.ydialogue");
    fs::write(&input, SOURCE).unwrap();
    let left = read_dialogue(&input).unwrap();
    let mut right = left.clone();
    right.nodes[0].text = "Другая версия".into();
    let race = |out: Option<&Path>| {
        let start = Barrier::new(2);
        let save = |file: &DialogueFile| {
            start.wait();
            save_copy(file, Some(&input), out)
        };
        thread::scope(|scope| {
            let worker = scope.spawn(|| save(&left));
            let second = save(&right);
            (worker.join().unwrap(), second)
        })
    };

    let (a, b) = race(Some(&exact));
    let (path, winner) = match (a, b) {
        (Ok(path), Err(_)) => (path, &left),
        (Err(_), Ok(path)) => (path, &right),
        _ => panic!("exactly one writer must publish the requested name"),
    };
    assert_eq!(path, exact);
    assert_eq!(&read_dialogue(&exact).unwrap(), winner);
    assert_eq!(dir.count(), 2);

    let (a, b) = race(None);
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_ne!(a, b);
    for name in ["source-edited.ydialogue", "source-edited-2.ydialogue"] {
        let expected = dir.0.join(name);
        assert!(a == expected || b == expected);
    }
    assert_eq!(read_dialogue(&a).unwrap(), left);
    assert_eq!(read_dialogue(&b).unwrap(), right);
    assert_eq!(fs::read(input).unwrap(), SOURCE);
    assert_eq!(dir.count(), 4);
}

#[test]
fn read_limit_is_inclusive_and_invalid_exports_never_publish() {
    let dir = TestDir::new("limits");
    let input = dir.0.join("source.json");
    let output = dir.0.join("copy.ydialogue");
    assert!(read_dialogue(&dir.0).is_err());
    assert!(read_dialogue(&input).is_err());
    fs::write(&input, b"{").unwrap();
    assert!(read_dialogue(&input).is_err());
    let mut bytes = SOURCE.to_vec();
    bytes.resize(MAX_SOURCE_BYTES, b' ');
    fs::write(&input, &bytes).unwrap();
    let mut file = read_dialogue(&input).unwrap();
    assert_eq!(file, DialogueFile::decode(SOURCE).unwrap());
    bytes.push(b' ');
    fs::write(&input, &bytes).unwrap();
    assert!(read_dialogue(&input).is_err());

    file.nodes[0].text.clear();
    assert!(save_copy(&file, None, Some(&output)).is_err());
    // Escaping newlines exceeds the encoded byte limit even though the graph is valid.
    file.nodes[0].text = "x\n".repeat(4096);
    for i in 1..22 {
        let mut node = file.nodes[0].clone();
        node.id = format!("line_{i}");
        file.nodes.push(node);
    }
    assert!(file.build().is_ok());
    assert!(matches!(file.encode(), Err(DialogueFileError::TooLarge)));
    assert!(save_copy(&file, None, Some(&output)).is_err());
    assert_eq!(fs::read(input).unwrap(), bytes);
    assert_eq!(dir.count(), 1);
}

#[test]
fn exhausted_copy_names_leave_no_staging_file() {
    let dir = TestDir::new("full");
    let input = dir.0.join("busy.ydialogue");
    fs::write(&input, SOURCE).unwrap();
    for number in 1..=MAX_COPIES {
        fs::hard_link(&input, edited_path(Some(&input), number).unwrap()).unwrap();
    }
    let file = read_dialogue(&input).unwrap();
    assert!(save_copy(&file, Some(&input), None).is_err());
    assert_eq!(fs::read(input).unwrap(), SOURCE);
    assert_eq!(dir.count(), MAX_COPIES + 1);
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_rejected_on_input_and_preserved_on_output() {
    let dir = TestDir::new("symlink");
    let input = dir.0.join("source.ydialogue");
    let link = dir.0.join("link.ydialogue");
    fs::write(&input, SOURCE).unwrap();
    std::os::unix::fs::symlink(&input, &link).unwrap();
    assert!(read_dialogue(&link).is_err());
    let file = read_dialogue(&input).unwrap();
    fs::remove_file(&input).unwrap();
    assert!(save_copy(&file, None, Some(&link)).is_err());
    assert_eq!(fs::read_link(link).unwrap(), input);
    assert!(!input.exists());
    assert_eq!(dir.count(), 1);
}

#[test]
fn editor_exports_numbered_revisions_and_recovers_from_an_occupied_first_name() {
    use crate::model::{Action, Board, Confirm, Field};
    let dir = TestDir::new("series");
    let input = dir.0.join("original.ydialogue");
    let out = dir.0.join("Порт.ночь.ydialogue");
    fs::write(&input, SOURCE).unwrap();
    let mut b = Board::new(
        read_dialogue(&input).unwrap(),
        Some(input.clone()),
        Some(out.clone()),
    );
    let edit = |b: &mut Board, text: &str| {
        b.perform(Action::Write(Field::Text));
        b.submit(text.to_owned());
        assert!(b.history.dirty());
        b.perform(Action::Save);
    };
    edit(&mut b, "Первый");
    assert_eq!(b.last_copy.as_ref(), Some(&out));
    assert!(!b.history.dirty());
    let taken = dir.0.join("Порт.ночь-2.ydialogue");
    fs::write(&taken, b"unrelated").unwrap();
    edit(&mut b, "Второй");
    let next = dir.0.join("Порт.ночь-3.ydialogue");
    assert_eq!(b.last_copy.as_ref(), Some(&next));
    assert!(!b.history.dirty());
    assert_eq!(read_dialogue(&out).unwrap().nodes[0].text, "Первый");
    assert_eq!(read_dialogue(&next).unwrap().nodes[0].text, "Второй");
    let mut reopened = Board::new(
        read_dialogue(&input).unwrap(),
        Some(input.clone()),
        Some(out.clone()),
    );
    edit(&mut reopened, "Третий");
    assert_eq!(reopened.confirm, Some(Confirm::SaveNumbered));
    reopened.perform(Action::Cancel);
    assert!(reopened.history.dirty());
    reopened.perform(Action::Save);
    reopened.perform(Action::Accept);
    assert_eq!(
        reopened.last_copy,
        Some(dir.0.join("Порт.ночь-4.ydialogue"))
    );
    assert!(!reopened.history.dirty());
    assert_eq!(fs::read(taken).unwrap(), b"unrelated");
    assert_eq!(fs::read(input).unwrap(), SOURCE);
    assert_eq!(read_dialogue(&out).unwrap().nodes[0].text, "Первый");
    assert_eq!(dir.count(), 5);
}
