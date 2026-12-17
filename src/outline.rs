//! Markdown heading outline with UTF-8 byte ranges for sections.
//!
//! Recognises ATX headings (`# Title`) and setext headings (underlined with
//! `===` or `---`), ignoring anything inside fenced code blocks.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: usize,
    /// Byte offset of the heading line.
    pub start: usize,
    /// Byte offset just after the heading (including the underline for setext).
    pub end: usize,
    /// Byte offset where this heading's section ends.
    pub section_end: usize,
    pub line: usize,
    pub parent: Option<usize>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub caret: usize,
}

fn trim(text: &str) -> &str {
    text.trim_matches(|c| c == ' ' || c == '\t')
}

fn run(text: &str, marker: u8) -> usize {
    text.bytes().take_while(|&b| b == marker).count()
}

fn title_from(raw: &str) -> String {
    let text = trim(raw);
    // Optional ATX closing markers require a separating space.
    let stripped = text.trim_end_matches('#');
    if stripped.len() < text.len() && stripped.ends_with(' ') {
        return trim(stripped).to_string();
    }
    if stripped.is_empty() {
        return String::new();
    }
    text.to_string()
}

pub fn parse(source: &str) -> Vec<Heading> {
    let bytes = source.as_bytes();
    let mut result: Vec<Heading> = Vec::new();
    let mut start = 0usize;
    let mut line = 0usize;
    let mut fence: Option<(u8, usize)> = None;
    let mut previous: Option<(usize, usize, &str)> = None;
    while start < bytes.len() {
        let mut end = start;
        while end < bytes.len() && bytes[end] != b'\n' && bytes[end] != b'\r' {
            end += 1;
        }
        let mut next = end;
        if next < bytes.len() && bytes[next] == b'\r' {
            next += 1;
        }
        if next < bytes.len() && bytes[next] == b'\n' {
            next += 1;
        }
        let raw = &source[start..end];
        let spaces = run(raw, b' ');
        let body = if spaces <= 3 { &raw[spaces..] } else { "" };
        let mut fence_line = false;
        if let Some(first) = body.bytes().next().filter(|b| *b == b'`' || *b == b'~') {
            let count = run(body, first);
            match fence {
                None if count >= 3 => {
                    fence = Some((first, count));
                    fence_line = true;
                }
                Some((marker, length)) if marker == first && count >= length && trim(&body[count..]).is_empty() => {
                    fence = None;
                    fence_line = true;
                }
                _ => {}
            }
        }
        if fence_line || fence.is_some() {
            previous = None;
        } else {
            let hashes = run(body, b'#');
            let after = body.as_bytes().get(hashes);
            if (1..=6).contains(&hashes) && matches!(after, None | Some(b' ') | Some(b'\t')) {
                result.push(Heading {
                    level: hashes,
                    start,
                    end: next,
                    section_end: 0,
                    line,
                    parent: None,
                    title: title_from(&body[hashes..]),
                });
                previous = None;
            } else {
                let stripped = trim(body);
                let underline = stripped
                    .bytes()
                    .next()
                    .filter(|b| *b == b'=' || *b == b'-')
                    .map(|b| run(stripped, b))
                    .filter(|count| *count == stripped.len())
                    .unwrap_or(0);
                if let (Some((prev_start, prev_line, prev_text)), true) = (previous, underline > 0) {
                    result.push(Heading {
                        level: if stripped.starts_with('=') { 1 } else { 2 },
                        start: prev_start,
                        end: next,
                        section_end: 0,
                        line: prev_line,
                        parent: None,
                        title: prev_text.to_string(),
                    });
                    previous = None;
                } else if !stripped.is_empty() && spaces <= 3 {
                    previous = Some((start, line, stripped));
                } else {
                    previous = None;
                }
            }
        }
        start = next;
        line += 1;
    }
    let mut stack: Vec<usize> = Vec::new();
    for i in 0..result.len() {
        while let Some(&top) = stack.last() {
            if result[top].level >= result[i].level {
                result[top].section_end = result[i].start;
                stack.pop();
            } else {
                break;
            }
        }
        result[i].parent = stack.last().copied();
        stack.push(i);
    }
    for i in stack {
        result[i].section_end = bytes.len();
    }
    result
}

/// The innermost section containing `byte_position`.
pub fn section_at(headings: &[Heading], byte_position: usize) -> Option<usize> {
    let mut selected = None;
    for (i, heading) in headings.iter().enumerate() {
        if heading.start > byte_position {
            break;
        }
        if byte_position < heading.section_end {
            selected = Some(i);
        }
    }
    selected
}

/// Swaps a section with its previous or next sibling.
pub fn move_section(source: &str, headings: &[Heading], index: usize, down: bool) -> Option<Edit> {
    let current = headings.get(index)?;
    let sibling = if down {
        headings[index + 1..]
            .iter()
            .position(|h| h.level <= current.level)
            .map(|p| p + index + 1)
            .filter(|&i| headings[i].level == current.level)
    } else {
        headings[..index].iter().rposition(|h| h.level <= current.level).filter(|&i| headings[i].level == current.level)
    }?;
    let other = &headings[sibling];
    if other.parent != current.parent {
        return None;
    }
    let (first, second) = if down { (current, other) } else { (other, current) };
    if first.section_end != second.start || second.section_end > source.len() {
        return None;
    }
    let first_text = &source[first.start..first.section_end];
    let second_text = &source[second.start..second.section_end];
    Some(Edit {
        start: first.start,
        end: second.section_end,
        replacement: format!("{second_text}{first_text}"),
        caret: if down { first.start + second_text.len() } else { first.start },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_atx_setext_and_skips_fences() {
        let source = "# One\nText\n## Two ##\n```\n# not a heading\n```\nThree\n=====\n";
        let headings = parse(source);
        let titles: Vec<_> = headings.iter().map(|h| (h.level, h.title.as_str())).collect();
        assert_eq!(titles, vec![(1, "One"), (2, "Two"), (1, "Three")]);
        assert_eq!(headings[0].section_end, headings[2].start);
        assert_eq!(headings[1].parent, Some(0));
        assert_eq!(headings[2].section_end, source.len());
    }

    #[test]
    fn byte_offsets_survive_multibyte_text() {
        let source = "# Café ☕\nbody\n# Next\n";
        let headings = parse(source);
        assert_eq!(headings[0].title, "Café ☕");
        assert_eq!(&source[headings[1].start..headings[1].end], "# Next\n");
        assert_eq!(section_at(&headings, source.find("body").unwrap()), Some(0));
    }

    #[test]
    fn moves_sections() {
        let source = "# A\na\n# B\nb\n";
        let headings = parse(source);
        let edit = move_section(source, &headings, 0, true).unwrap();
        let mut result = source.to_string();
        result.replace_range(edit.start..edit.end, &edit.replacement);
        assert_eq!(result, "# B\nb\n# A\na\n");
        assert!(move_section(source, &headings, 1, true).is_none());
    }

    #[test]
    fn hash_without_space_is_not_heading() {
        assert!(parse("#tag\n").is_empty());
        assert_eq!(parse("#\n").len(), 1);
    }
}
