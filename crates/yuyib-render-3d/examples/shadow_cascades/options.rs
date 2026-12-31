use std::ffi::OsString;
use yuyib_render::wgpu::Backend;

pub(super) const USAGE: &str = "shadow_cascades [--bench] [--expect-vulkan | --expect-dx12]";

pub(super) const HELP: &str =
    "Без флагов выполняется проверка каскадов на автоматически выбранном GPU.
  --bench           Добавить замер времени кадра для одного и двух каскадов.
  --expect-vulkan   Проверить, что выбран Vulkan.
  --expect-dx12     Проверить, что выбран DX12.
  -h, --help        Показать справку без запуска GPU.
Флаги проверки не переключают графический API.";

#[derive(Debug, Default, PartialEq)]
pub(super) struct Options {
    pub(super) bench: bool,
    expected: Option<Backend>,
}

impl Options {
    pub(super) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Option<Self>, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("-h" | "--help") => {
                    if options != Self::default() || args.next().is_some() {
                        return Err("Для справки укажите только --help.".into());
                    }
                    return Ok(None);
                }
                Some("--bench") if !options.bench => options.bench = true,
                Some("--bench") => return Err("Флаг --bench указан повторно.".into()),
                Some(flag @ ("--expect-vulkan" | "--expect-dx12")) => {
                    if options.expected.is_some() {
                        return Err(
                            "Укажите один флаг проверки API, --expect-vulkan или --expect-dx12."
                                .into(),
                        );
                    }
                    options.expected = Some(if flag == "--expect-vulkan" {
                        Backend::Vulkan
                    } else {
                        Backend::Dx12
                    });
                }
                Some(flag @ ("--vulkan" | "--dx12")) => {
                    let api = &flag[2..];
                    return Err(format!(
                        "Вместо {flag} укажите --expect-{api} для проверки автоматически выбранного API."
                    ));
                }
                _ => return Err(format!("Неизвестный параметр {arg:?}.")),
            }
        }
        Ok(Some(options))
    }

    pub(super) fn check(&self, actual: Backend) -> Result<(), String> {
        if let Some(expected) = self.expected
            && expected != actual
        {
            return Err(format!(
                "Ожидался {expected:?}, автоматически выбран {actual:?}. Для запуска на доступном API уберите флаг проверки."
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(flags: &[&str]) -> Result<Option<Options>, String> {
        Options::parse(flags.iter().map(OsString::from))
    }

    #[test]
    fn default_accepts_both_backends_and_help_needs_no_device() {
        let options = parse(&[]).unwrap().unwrap();
        assert!(!options.bench);
        assert!(options.check(Backend::Vulkan).is_ok());
        assert!(options.check(Backend::Dx12).is_ok());
        for help in ["--help", "-h"] {
            assert_eq!(parse(&[help]), Ok(None));
        }
    }

    #[test]
    fn expectation_only_checks_the_selected_backend() {
        for (flag, expected, other) in [
            ("--expect-vulkan", Backend::Vulkan, Backend::Dx12),
            ("--expect-dx12", Backend::Dx12, Backend::Vulkan),
        ] {
            let options = parse(&[flag, "--bench"]).unwrap().unwrap();
            assert_eq!(
                parse(&["--bench", flag]),
                Ok(Some(Options {
                    bench: true,
                    expected: Some(expected)
                }))
            );
            assert!(options.bench);
            assert!(options.check(expected).is_ok());
            let message = options.check(other).unwrap_err();
            assert!(message.contains(&format!("{expected:?}")));
            assert!(message.contains(&format!("{other:?}")));
        }
    }

    #[test]
    fn rejects_conflicts_repetition_and_invalid_input() {
        for flags in [
            ["--expect-vulkan", "--expect-dx12"],
            ["--expect-dx12", "--expect-vulkan"],
            ["--expect-dx12", "--expect-dx12"],
            ["--expect-vulkan", "--expect-vulkan"],
            ["--bench", "--bench"],
            ["--help", "--bench"],
            ["--bench", "--help"],
        ] {
            assert!(parse(&flags).is_err(), "{flags:?}");
        }
        for flag in ["--other", "dx12", "--expect-dx12=1", ""] {
            assert!(parse(&[flag]).is_err());
        }
        for api in ["vulkan", "dx12"] {
            let message = parse(&[&format!("--{api}"), "--bench"]).unwrap_err();
            assert!(message.contains(&format!("--expect-{api}")));
        }
    }
}
