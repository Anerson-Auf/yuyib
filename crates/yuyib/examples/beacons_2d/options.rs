//! Devices are opened only by explicit opt-in, never by a check or probe.
use super::Result;
use std::{ffi::OsString, path::PathBuf};

const USAGE: &str =
    "beacons_2d [--slot <файл>] [--time HH:MM] [--cycle] [--gamepad] [--sound] | --check | --probe";
const TIME_FORMAT: &str =
    "Для --time укажите ЧЧ:ММ от 00:00 до 24:00 с шагом 15 минут, например 18:45";

#[derive(Default)]
pub struct Play {
    pub slot: Option<PathBuf>,
    /// Quarter-hours since midnight, including 96 for 24:00.
    pub time_step: Option<u32>,
    /// Advance the clock while moving.
    pub cycle: bool,
    pub gamepad: bool,
    pub sound: bool,
}

pub enum Launch {
    Play(Play),
    Check,
    #[cfg(all(windows, feature = "windows-accessibility"))]
    Probe,
}

fn parse_time(value: &str) -> Option<u32> {
    let (hour, minute) = value.split_once(':')?;
    if hour.len() != 2 || !hour.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let quarter = match minute {
        "00" => 0,
        "15" => 1,
        "30" => 2,
        "45" => 3,
        _ => return None,
    };
    let step = hour.parse::<u32>().ok()? * 4 + quarter;
    (step <= 96).then_some(step)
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
            Some("--time") if options.time_step.is_none() => {
                let step = args
                    .next()
                    .and_then(|value| parse_time(value.to_str()?))
                    .ok_or(TIME_FORMAT)?;
                options.time_step = Some(step);
            }
            Some("--cycle") if !options.cycle => options.cycle = true,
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
        assert!(!game.gamepad && !game.sound && !game.cycle && game.slot.is_none());
        assert_eq!(game.time_step, None);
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

    #[test]
    fn cycle_is_an_independent_play_flag() {
        let Launch::Play(game) = mode(&["--cycle"]).unwrap() else {
            panic!("play")
        };
        assert!(game.cycle);
        assert_eq!(game.time_step, None);
        let Launch::Play(game) = mode(&["--time", "24:00", "--cycle", "--slot", "a"]).unwrap()
        else {
            panic!("play")
        };
        assert!(game.cycle);
        assert_eq!(game.time_step, Some(96));
        assert_eq!(game.slot, Some(PathBuf::from("a")));
        assert!(mode(&["--cycle", "true"]).is_err());
        assert!(mode(&["--cycle", "--time", "12:00", "--cycle"]).is_err());
        for flag in ["--check", "--probe"] {
            assert!(mode(&["--cycle", flag]).is_err());
            assert!(mode(&[flag, "--cycle"]).is_err());
        }
    }

    #[test]
    fn time_accepts_every_quarter_and_combines_with_slots_in_either_order() {
        for step in 0..=96 {
            let value = format!("{:02}:{:02}", step / 4, step % 4 * 15);
            let Launch::Play(game) = mode(&["--time", &value]).unwrap() else {
                panic!("play")
            };
            assert_eq!(game.time_step, Some(step));
        }
        let slot = "Моя бухта.ybcn";
        for args in [
            ["--slot", slot, "--time", "23:45"],
            ["--time", "23:45", "--slot", slot],
        ] {
            let Launch::Play(game) = mode(&args).unwrap() else {
                panic!("play")
            };
            assert_eq!(game.slot, Some(PathBuf::from(slot)));
            assert_eq!(game.time_step, Some(95));
        }
    }

    #[test]
    fn time_rejects_invalid_values_and_non_play_modes() {
        for value in [
            "",
            "0:00",
            "12:0",
            "+1:00",
            "-1:00",
            "12:01",
            "12:60",
            "24:15",
            "25:00",
            " 12:00",
            "12:00 ",
            "12:00:00",
            "１２:００",
            "é:15",
            "12：30",
            "--slot",
        ] {
            let Err(error) = mode(&["--time", value]) else {
                panic!("accepted {value:?}")
            };
            assert_eq!(error.to_string(), TIME_FORMAT);
        }
        assert!(mode(&["--time"]).is_err());
        assert!(mode(&["--time", "00:00", "--time", "24:00"]).is_err());
        for flag in ["--check", "--probe"] {
            assert!(mode(&[flag, "--time", "12:00"]).is_err());
            assert!(mode(&["--time", "12:00", flag]).is_err());
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn time_rejects_non_unicode_os_arguments() {
        #[cfg(unix)]
        let value: OsString = std::os::unix::ffi::OsStringExt::from_vec(vec![0xff]);
        #[cfg(windows)]
        let value: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[0xd800]);
        assert!(parse([OsString::from("--time"), value]).is_err());
    }

    #[cfg(all(feature = "gamepad-2d", feature = "audio"))]
    #[test]
    fn devices_combine_with_unicode_slots() {
        let Launch::Play(game) = mode(&[
            "--sound",
            "--cycle",
            "--time",
            "18:45",
            "--slot",
            "Моя бухта.ybcn",
            "--gamepad",
        ])
        .unwrap() else {
            panic!("play")
        };
        assert!(game.gamepad && game.sound && game.cycle);
        assert_eq!(game.time_step, Some(75));
        assert_eq!(game.slot, Some(PathBuf::from("Моя бухта.ybcn")));
    }
}
