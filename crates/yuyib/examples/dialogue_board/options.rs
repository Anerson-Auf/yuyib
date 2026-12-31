use std::{ffi::OsString, path::PathBuf};

pub(super) const HELP: &str = "\
dialogue_board [файл.ydialogue] [--out копия.ydialogue] [--check | --probe | --help]

Без файла редактор открывает «Частоту прилива».
--out    Имя первой копии. Следующие получают суффикс -2, -3 и т. д. без перезаписи.
--check  Проверяет файл без окна или проходит встроенную историю, если файл не указан.
--probe  Проверяет встроенную историю в скрытом окне. Запускается без путей.
--help   Показывает эту справку.

Параметр --out несовместим с --check и --probe.
Если имя начинается с дефиса, поставьте перед ним --.
Пример запуска с таким именем
  dialogue_board --check -- -ночь.ydialogue";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Run,
    Check,
    Probe,
    Help,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Options {
    pub(super) input: Option<PathBuf>,
    pub(super) out: Option<PathBuf>,
    pub(super) mode: Mode,
}

/// Parse arguments after the executable name without opening either path.
pub(super) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut args = args.into_iter();
    let mut input = None;
    let mut out = None;
    let mut mode = Mode::Run;
    let mut positional = false;
    while let Some(arg) = args.next() {
        if positional || !arg.as_encoded_bytes().starts_with(b"-") {
            if arg.is_empty() {
                return Err("Укажите непустое имя файла диалога.".into());
            }
            if input.is_some() {
                return Err("Можно открыть только один диалог.".into());
            }
            input = Some(arg.into());
            continue;
        }
        let selected = match arg.to_str() {
            Some("--") => {
                positional = true;
                continue;
            }
            Some("--out") => {
                if out.is_some() {
                    return Err("Укажите --out только один раз.".into());
                }
                let path = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.as_encoded_bytes().starts_with(b"-"))
                    .ok_or("После --out укажите путь к новой копии.")?;
                out = Some(path.into());
                continue;
            }
            Some("--check") => Mode::Check,
            Some("--probe") => Mode::Probe,
            Some("--help") => Mode::Help,
            _ => {
                return Err(format!(
                    "Неизвестный параметр «{}». См. --help.",
                    arg.to_string_lossy()
                ));
            }
        };
        if mode != Mode::Run {
            return Err("Выберите один режим без повторов — --check, --probe или --help.".into());
        }
        mode = selected;
    }
    match mode {
        Mode::Probe if input.is_some() || out.is_some() => {
            Err("Запускайте --probe без файла и без --out.".into())
        }
        Mode::Check if out.is_some() => Err("Для --check уберите параметр --out.".into()),
        _ => Ok(Options { input, out, mode }),
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, Options, OsString, PathBuf, parse};

    fn options(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn editor_keeps_input_and_copy_paths_separate() {
        let bundled = options(&[]).unwrap();
        assert_eq!(bundled.mode, Mode::Run);
        assert!(bundled.input.is_none() && bundled.out.is_none());
        let input = "Ночной эфир.ydialogue";
        let copy = "Ещё одна копия.ydialogue";
        for args in [[input, "--out", copy], ["--out", copy, input]] {
            let editor = options(&args).unwrap();
            assert_eq!(editor.mode, Mode::Run);
            assert_eq!(editor.input, Some(PathBuf::from(input)));
            assert_eq!(editor.out, Some(PathBuf::from(copy)));
        }
        let bundled_copy = options(&["--out", copy]).unwrap();
        assert!(bundled_copy.input.is_none());
        assert_eq!(bundled_copy.out, Some(PathBuf::from(copy)));
    }

    #[test]
    fn modes_and_literal_filenames() {
        assert_eq!(options(&["--help"]).unwrap().mode, Mode::Help);
        assert_eq!(options(&["--probe"]).unwrap().mode, Mode::Probe);
        assert_eq!(options(&["--check"]).unwrap().mode, Mode::Check);
        assert_eq!(
            options(&["мыс.ydialogue", "--check"]).unwrap().mode,
            Mode::Check
        );
        let check = options(&["--check", "--", "-ночь.ydialogue"]).unwrap();
        assert_eq!(check.mode, Mode::Check);
        assert_eq!(check.input, Some(PathBuf::from("-ночь.ydialogue")));
        let literal = options(&["--", "--probe"]).unwrap();
        assert_eq!(literal.mode, Mode::Run);
        assert_eq!(literal.input, Some(PathBuf::from("--probe")));
    }

    #[test]
    fn invalid_arguments_never_fall_back_to_the_editor() {
        for args in [
            &[""][..],
            &["a", "b"],
            &["--", "a", "b"],
            &["--unknown"],
            &["-ночь.ydialogue"],
            &["--out"],
            &["--out", ""],
            &["--out", "--check"],
            &["--out", "a", "--out", "b"],
            &["--check", "--check"],
            &["--help", "--probe"],
            &["--probe", "--check"],
            &["a", "--probe"],
            &["--probe", "--out", "a"],
            &["--out", "a", "--check"],
        ] {
            assert!(options(args).is_err(), "{args:?}");
        }
    }
}
