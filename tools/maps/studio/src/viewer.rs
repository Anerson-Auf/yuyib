//! Windowed entry point for the packaged scene inspector.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

#[path = "shared/viewer.rs"]
mod viewer;

use mapkit::Result;
use rfd::{MessageDialog, MessageLevel};
use std::{env, ffi::OsString, path::PathBuf, process::ExitCode};
use viewer::{Snapshot, viewer};

fn input(mut args: impl Iterator<Item = OsString>) -> Result<Option<PathBuf>> {
    let path = args.next().map(PathBuf::from);
    if args.next().is_some() {
        return Err("Для просмотра перетащите на программу один файл".into());
    }
    Ok(path)
}

fn run() -> Result<()> {
    let path = input(env::args_os().skip(1))?;
    let program = viewer(&env::current_exe().map_err(|e| e.to_string())?)?;
    let session = Snapshot::empty()?;
    let status = session
        .command(&program, path.as_deref())?
        .status()
        .map_err(|e| format!("Не удалось открыть просмотр. {e}"))?;
    if !status.success() {
        return Err(session.failure());
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(message) = run() {
        MessageDialog::new()
            .set_title("Yuyib. Просмотр карты")
            .set_description(message)
            .set_level(MessageLevel::Error)
            .show();
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn double_click_or_one_drop_only() {
        assert_eq!(input(std::iter::empty()).unwrap(), None);
        let path = PathBuf::from("План 01.YWORLD");
        assert_eq!(
            input([path.clone().into_os_string()].into_iter()).unwrap(),
            Some(path)
        );
        assert!(input(["a.tmx".into(), "b.tmx".into()].into_iter()).is_err());
    }

    #[test]
    fn the_viewer_only_receives_one_absolute_map_path() {
        let session = Snapshot::empty().unwrap();
        let executable = env::current_exe().unwrap();
        for bad in ["--headless", "--pack", "test.exe", "wrong.ypack.lnk"] {
            assert!(session.command(&executable, Some(Path::new(bad))).is_err());
        }
        let name = Path::new("--route with spaces.ypack");
        let command = session.command(&executable, Some(name)).unwrap();
        let args = command.get_args().collect::<Vec<_>>();
        assert_eq!(args, [std::path::absolute(name).unwrap().as_os_str()]);
        assert_eq!(command.get_current_dir(), executable.parent());
        assert_eq!(command.get_program(), executable.as_os_str());
    }

    #[test]
    fn launcher_reports_a_bounded_failure_and_cleans_up() {
        let session = Snapshot::empty().unwrap();
        let dir = session.0.path().to_path_buf();
        let cmd = session.command(&env::current_exe().unwrap(), None).unwrap();
        assert_eq!(cmd.get_args().len(), 0);
        drop(cmd);
        std::fs::write(
            dir.join("preview.log"),
            format!("context\nmap failed {}", "я".repeat(4096)),
        )
        .unwrap();
        let cause = session.failure();
        assert!(cause.contains("map failed"));
        assert!(cause.chars().count() < 430);
        drop(session);
        assert!(!dir.exists());
    }
}
