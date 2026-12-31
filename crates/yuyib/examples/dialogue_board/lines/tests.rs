use super::*;

#[test]
fn russian_paragraphs_and_nonbreaking_units() {
    let text = "  Лес  и\tморе\r\n\r\n  Маяк!\rПуть  ";
    assert_eq!(wrap(text, 80, 16), ["Лес и", "море", "", "Маяк!", "Путь"]);
    assert_eq!(excerpt(text, 80, 16), ["Лес и", "море…"]);
    assert_eq!(wrap("До 10\u{a0}км", 64, 16), ["До", "10\u{a0}км"]);
    assert_eq!(wrap("До 10\u{202f}км", 64, 16), ["До", "10\u{202f}км"]);
}

#[test]
fn narrow_lines_split_long_tokens_without_losing_unicode() {
    assert_eq!(wrap("東風よ、海🌊", 32, 16), ["東風", "よ、", "海🌊"]);
    assert_eq!(
        wrap("е\u{301}ж👩🏽‍🚀!", 0, u16::MAX),
        ["е\u{301}", "ж", "👩🏽‍🚀", "!"]
    );
    let token = "Маяк_東京_42".repeat(80);
    let lines = wrap(&token, 147, 14);
    assert!(lines.len() > 2 && lines.iter().all(|line| !line.is_empty()));
    assert_eq!(lines.concat(), token);
    assert_eq!(wrap(&token, u32::MAX, 0), [token]);
}

#[test]
fn excerpt_only_reserves_the_ellipsis_when_content_is_hidden() {
    assert_eq!(excerpt(" \t", 40, 16), ["", ""]);
    assert_eq!(excerpt("я\nабвг\n  ", 40, 16), ["я", "абвг"]);
    assert_eq!(excerpt("я\nабвг\nконец", 40, 16), ["я", "аб…"]);
    assert_eq!(excerpt("текст", 0, 16), ["т", "…"]);
    assert_eq!(excerpt("Один\n\nДва", 160, 14), ["Один", "…"]);
}

#[test]
fn even_a_wide_card_copies_only_a_prefix() {
    let text = "界".repeat(4096);
    let [first, second] = excerpt(&text, u32::MAX, 14);
    assert!(first.len() <= 1024 && second.len() <= 1024 + '…'.len_utf8());
    assert!(second.ends_with('…'));
    assert!(text.starts_with(&first));
}
