//! Devices are opened only by explicit opt-in, never by a check or probe.
use super::Result;
use std::{ffi::OsString, path::PathBuf};

const USAGE: &str = "beacons_2d [--slot <файл>] [--gamepad] [--sound] | --check | --probe";

#[derive(Default)]
pub struct Play {
    pub slot: Option<PathBuf>,
    pub gamepad: bool,
    pub sound: bool,
}

pub enum Launch {
    Play(Play),
    Check,
    #[cfg(all(windows, feature = "windows-accessibility"))]
    Probe,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Launch> {
    let mut args = args.into_iter();
    let mut options = Play::default();
    let mut empty = true;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--check") if empty && args.next().is_none() => return Ok(Launch::Check),
            Some("--probe") if empty && args.next().is_none() => {
                #[cfg(all(windows, feature = "windows-accessibility"))]
                return Ok(Launch::Probe);
                #[cfg(not(all(windows, feature = "windows-accessibility")))]
                return Err("--probe requires Windows and windows-accessibility".into());
            }
            Some("--slot") if options.slot.is_none() => {
                let file = args
                    .next()
                    .filter(|s| !s.is_empty() && !s.to_string_lossy().starts_with("--"))
                    .ok_or(USAGE)?;
                options.slot = Some(file.into());
            }
            Some("--gamepad") if !options.gamepad => {
                if !cfg!(feature = "gamepad-2d") {
                    return Err("Для --gamepad включите feature gamepad-2d".into());
                }
                options.gamepad = true;
            }
            Some("--sound") if !options.sound => {
                if !cfg!(feature = "audio") {
                    return Err("Для --sound включите feature audio".into());
                }
                options.sound = true;
            }
            _ => return Err(USAGE.into()),
        }
        empty = false;
    }
    Ok(Launch::Play(options))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mode(args: &[&str]) -> Result<Launch> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn checks_and_probes_cannot_open_an_unrequested_slot_or_device() {
        let Launch::Play(game) = mode(&[]).unwrap() else {
            panic!("play")
        };
        assert!(!game.gamepad && !game.sound && game.slot.is_none());
        assert!(matches!(mode(&["--check"]), Ok(Launch::Check)));
        assert_eq!(
            mode(&["--probe"]).is_ok(),
            cfg!(all(windows, feature = "windows-accessibility"))
        );
        for args in [
            &["--probe", "--sound"][..],
            &["--slot", "a", "--probe"],
            &["--check", "--gamepad"],
            &["--sound", "--check"],
            &["--slot"],
            &["--slot", ""],
            &["--slot", "--sound"],
            &["--slot", "a", "--slot", "b"],
            &["--gamepad", "--gamepad"],
            &["--sound", "--sound"],
        ] {
            assert!(mode(args).is_err(), "{args:?}");
        }
        assert_eq!(mode(&["--gamepad"]).is_ok(), cfg!(feature = "gamepad-2d"));
        assert_eq!(mode(&["--sound"]).is_ok(), cfg!(feature = "audio"));
    }

    #[cfg(all(feature = "gamepad-2d", feature = "audio"))]
    #[test]
    fn devices_combine_with_unicode_slots() {
        let Launch::Play(game) =
            mode(&["--sound", "--slot", "Моя бухта.ybcn", "--gamepad"]).unwrap()
        else {
            panic!("play")
        };
        assert!(game.gamepad && game.sound);
        assert_eq!(game.slot, Some(PathBuf::from("Моя бухта.ybcn")));
    }
}
