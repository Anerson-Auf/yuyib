//! Approximate line breaks for single-line captions. Native UI still shapes the text.

#[cfg(test)]
#[path = "lines/tests.rs"]
mod tests;

// Hundredths of an em. Leave some room for variation between UI fonts.
fn advance(c: char) -> u64 {
    match c {
        '\u{0300}'..='\u{036f}'
        | '\u{200d}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{1f3fb}'..='\u{1f3ff}' => 0,
        ' ' | '\u{a0}' | '\u{202f}' | 'i' | 'l' | 'I' | '.' | ',' | '!' | ':' | ';' => 31,
        'f' | 'j' | 'r' | 't' | '-' | '(' | ')' | '«' | '»' => 43,
        // Budget a full em for CJK and pictographs.
        _ if c >= '\u{2e80}' || matches!(c, '—' | '…' | 'W' | 'Ж' | 'Ш' | 'Щ' | 'Ю') => 100,
        'M' | 'm' | 'w' | 'ж' | 'м' | 'ф' | 'ш' | 'щ' | 'ы' | 'ю' | '%' | '@' => 85,
        _ if c.is_uppercase() => 73,
        _ if c.is_ascii() => 57,
        _ => 61,
    }
}

fn budget(width: u32, font: u16) -> u64 {
    u64::from(width) * 100 / u64::from(font.max(1))
}

// Remember the start of the current word. If it overflows, retry that word
// on a fresh line. A word wider than the whole line always advances.
fn take_line(rest: &mut &str, limit: u64, byte_cap: usize) -> String {
    let text = *rest;
    let mut line = String::new();
    let mut used = 0;
    let mut space = false;
    let mut boundary = None;
    for (i, c) in text.char_indices() {
        if matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
            let skip = if text[i..].starts_with("\r\n") {
                2
            } else {
                c.len_utf8()
            };
            *rest = &text[i + skip..];
            return line;
        }
        if c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{202f}' | '\u{2007}') {
            space = !line.is_empty();
            continue;
        }
        if space {
            boundary = Some((line.len(), i));
            used += advance(' ');
        }
        let step = advance(c);
        let over = used + step > limit && step > 0 && !line.ends_with('\u{200d}');
        let full = line.len() + usize::from(space) + c.len_utf8() > byte_cap;
        if !line.is_empty() && (over || full) {
            let (keep, next) = boundary.unwrap_or((line.len(), i));
            line.truncate(keep);
            *rest = &text[next..];
            return line;
        }
        if space {
            line.push(' ');
            space = false;
        }
        line.push(c);
        used += step;
    }
    *rest = "";
    line
}

pub(super) fn wrap(text: &str, width: u32, font: u16) -> Vec<String> {
    let limit = budget(width, font);
    let mut rest = text.trim();
    let mut lines = Vec::new();
    loop {
        lines.push(take_line(&mut rest, limit, usize::MAX));
        if rest.is_empty() {
            return lines;
        }
    }
}

pub(super) fn excerpt(text: &str, width: u32, font: u16) -> [String; 2] {
    // Bound even a single token of zero-width accents or a huge requested width.
    const LINE_BYTES: usize = 1024;
    let limit = budget(width, font);
    let mut rest = text.trim_start();
    let first = take_line(&mut rest, limit, LINE_BYTES);
    let mut second = take_line(&mut rest, limit, LINE_BYTES);
    if !rest.trim_start().is_empty() {
        let mut used = advance('…');
        if let Some((end, _)) = second.char_indices().find(|&(_, c)| {
            used += advance(c);
            used > limit
        }) {
            second.truncate(end);
        }
        second.truncate(
            second
                .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '…' | '\u{200d}'))
                .len(),
        );
        second.push('…');
    }
    [first, second]
}
