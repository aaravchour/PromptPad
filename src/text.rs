//! Small text utilities: byte/char index conversion, titles and statistics.
//!
//! egui's text cursor counts Unicode scalar values (chars) while Markdown
//! parsing, find and storage work in UTF-8 byte offsets.

pub fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices().nth(char_index).map_or(text.len(), |(b, _)| b)
}

pub fn byte_to_char(text: &str, byte_index: usize) -> usize {
    let byte_index = crate::find::floor_boundary(text, byte_index);
    text[..byte_index].chars().count()
}

/// 1-based line and column of a char index.
pub fn line_col(text: &str, char_index: usize) -> (usize, usize) {
    let mut line = 1;
    let mut col = 1;
    for c in text.chars().take(char_index) {
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

pub fn word_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// A readable title for an unsaved draft: its first non-empty line without Markdown markers.
pub fn derive_title(text: &str) -> String {
    let line = text
        .lines()
        .map(|l| l.trim().trim_start_matches(['#', '>', '-', '*', '+', ' ']).trim())
        .find(|l| !l.is_empty() && !l.starts_with("```"));
    match line {
        Some(l) => {
            let mut title: String = l.chars().take(60).collect();
            if l.chars().count() > 60 {
                title.push('…');
            }
            title
        }
        None => "Untitled prompt".into(),
    }
}

/// Whether CRLF text can be edited as LF and converted back without changing any byte.
pub fn is_pure_crlf(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut saw_crlf = false;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'\r' if bytes.get(i + 1) != Some(&b'\n') => return false,
            b'\n' if i == 0 || bytes[i - 1] != b'\r' => return false,
            b'\n' => saw_crlf = true,
            _ => {}
        }
    }
    saw_crlf
}

pub fn relative_time(timestamp: i64, now: i64) -> String {
    let delta = (now - timestamp).max(0);
    match delta {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", delta / 60),
        3600..=86_399 => format!("{} h ago", delta / 3600),
        86_400..=604_799 => format!("{} d ago", delta / 86_400),
        _ => format!("{} wk ago", delta / 604_800),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_conversion_round_trips_multibyte() {
        let text = "a☕é\nb";
        assert_eq!(char_to_byte(text, 2), 4);
        assert_eq!(byte_to_char(text, 4), 2);
        assert_eq!(byte_to_char(text, 3), 1, "inside a char rounds down");
        assert_eq!(char_to_byte(text, 99), text.len());
        assert_eq!(line_col(text, 4), (2, 1));
        assert_eq!(line_col(text, 5), (2, 2));
    }

    #[test]
    fn titles_and_eol() {
        assert_eq!(derive_title("\n\n## Fix the login bug\nbody"), "Fix the login bug");
        assert_eq!(derive_title("   "), "Untitled prompt");
        assert!(is_pure_crlf("a\r\nb\r\n"));
        assert!(!is_pure_crlf("a\r\nb\n"));
        assert!(!is_pure_crlf("a\nb"));
        assert_eq!(word_count("Hello, world — 42 !"), 3);
    }
}
