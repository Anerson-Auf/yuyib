use std::{ffi::OsString, path::PathBuf, time::Duration};

use serde::Serialize;

use super::{OffscreenBackend, Result, measure::TIMEOUT};

const MAX_RUNS: u8 = 10;
const USAGE: &str = "[--dx12 | --vulkan] [--require-timestamps] [--output-dir PATH] [--runs N] [--cpu-p95-ms MS] [--gpu-p95-ms MS] [--json]";

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub(super) struct Budgets {
    pub cpu_p95_ns: Option<u64>,
    pub gpu_p95_ns: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Options {
    pub backend: OffscreenBackend,
    pub output: Option<PathBuf>,
    pub require_timestamps: bool,
    pub json: bool,
    pub budgets: Budgets,
    runs: Option<u8>,
}

impl Options {
    pub fn runs(&self) -> u8 {
        self.runs.unwrap_or(1)
    }

    pub fn needs_gpu(&self) -> bool {
        self.require_timestamps || self.budgets.gpu_p95_ns.is_some()
    }
}

// Parse decimal milliseconds exactly. The comparison and JSON both use nanoseconds.
fn nanoseconds(text: &str) -> Option<u64> {
    let (whole, fraction) = match text.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (text, ""),
    };
    if fraction.len() > 6
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let base = whole.parse::<u64>().ok()?.checked_mul(1_000_000)?;
    let mut digits = fraction.bytes().map(|b| u64::from(b - b'0'));
    let sub = (0..6).fold(0, |n, _| n * 10 + digits.next().unwrap_or(0));
    let ns = base.checked_add(sub)?;
    (ns > 0 && Duration::from_nanos(ns) <= TIMEOUT).then_some(ns)
}

fn budget(flag: &str, arg: Option<&std::ffi::OsStr>) -> Result<u64> {
    arg.and_then(std::ffi::OsStr::to_str)
        .and_then(nanoseconds)
        .ok_or_else(|| {
            format!(
                "После {flag} нужны миллисекунды от 0.000001 до {}, не более шести знаков после точки",
                TIMEOUT.as_millis()
            )
            .into()
        })
}

pub(super) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Options> {
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--dx12" | "--vulkan") if opts.backend == OffscreenBackend::Automatic => {
                opts.backend = if arg == "--dx12" {
                    OffscreenBackend::Dx12
                } else {
                    OffscreenBackend::Vulkan
                };
            }
            Some("--output-dir") if opts.output.is_none() => {
                let path = args
                    .next()
                    .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
                    .ok_or("Укажите новый каталог после --output-dir")?;
                opts.output = Some(path.into());
            }
            Some("--require-timestamps") if !opts.require_timestamps => {
                opts.require_timestamps = true;
            }
            Some("--json") if !opts.json => opts.json = true,
            Some("--runs") if opts.runs.is_none() => {
                let count = args
                    .next()
                    .and_then(|v| v.to_str()?.parse::<u8>().ok())
                    .filter(|v| (1..=MAX_RUNS).contains(v))
                    .ok_or_else(|| format!("После --runs нужно целое число от 1 до {MAX_RUNS}"))?;
                opts.runs = Some(count);
            }
            Some(flag @ "--cpu-p95-ms") if opts.budgets.cpu_p95_ns.is_none() => {
                opts.budgets.cpu_p95_ns = Some(budget(flag, args.next().as_deref())?);
            }
            Some(flag @ "--gpu-p95-ms") if opts.budgets.gpu_p95_ns.is_none() => {
                opts.budgets.gpu_p95_ns = Some(budget(flag, args.next().as_deref())?);
            }
            _ => {
                let value = arg.to_string_lossy();
                return Err(format!(
                    "Недопустимый или повторный аргумент \"{}\". Формат {USAGE}",
                    value.escape_debug()
                )
                .into());
            }
        }
    }
    Ok(opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(input: &str) -> Result<Options> {
        parse(input.split_whitespace().map(OsString::from))
    }

    #[test]
    fn backend_and_output_are_unambiguous() {
        let default = options("").unwrap();
        assert!(default.output.is_none());
        assert_eq!(default.backend, OffscreenBackend::Automatic);
        assert_eq!(default.runs(), 1);
        assert!(!default.needs_gpu());
        assert_eq!(default.budgets.cpu_p95_ns, None);
        let explicit = options("--require-timestamps --output-dir снимки --vulkan").unwrap();
        assert_eq!(explicit.backend, OffscreenBackend::Vulkan);
        assert!(explicit.require_timestamps);
        assert_eq!(explicit.output, Some("снимки".into()));
        for invalid in [
            "--vulkan --dx12",
            "--dx12 --dx12",
            "--invalid",
            "--output-dir",
            "--output-dir --dx12",
            "--output-dir a --output-dir b",
            "--require-timestamps --require-timestamps",
            "--json --json",
            "--runs 0",
            "--runs 11",
            "--runs 1 --runs 2",
            "--runs --json",
            "--gpu-p95-ms 1 --gpu-p95-ms 2",
            "--cpu-p95-ms 1 --cpu-p95-ms 1",
            "--gpu-p95-ms --cpu-p95-ms 1",
            "--cpu-p95-ms",
        ] {
            assert!(options(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn budgets_are_optional_and_exact_to_one_nanosecond() {
        let cpu = options("--json --runs 10 --cpu-p95-ms 0.000001").unwrap();
        assert!(cpu.json);
        assert_eq!(cpu.runs(), 10);
        assert_eq!(cpu.budgets.cpu_p95_ns, Some(1));
        assert!(!cpu.needs_gpu());
        let gpu = options("--gpu-p95-ms 12.345678 --cpu-p95-ms 30000").unwrap();
        assert!(gpu.needs_gpu());
        assert_eq!(gpu.budgets.gpu_p95_ns, Some(12_345_678));
        assert_eq!(gpu.budgets.cpu_p95_ns, Some(30_000_000_000));
        assert_eq!(nanoseconds("1.2"), Some(1_200_000));
        for text in [
            "",
            "0",
            "0.000000",
            "-1",
            "+1",
            ".3",
            "1.",
            "1.1.1",
            "1,5",
            "0.0000001",
            "30000.000001",
            "18446744073709551615",
            "NaN",
            "inf",
            "1e9",
        ] {
            assert_eq!(nanoseconds(text), None, "{text}");
        }
    }
}
