//! Find and replace over UTF-8 text. Match ranges are byte offsets.

use regex::RegexBuilder;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Matches {
    pub ranges: Vec<(usize, usize)>,
    pub truncated: bool,
    pub error: Option<String>,
}

pub const LIMIT: usize = 10_000;

fn build(pattern: &str, options: &Options) -> Result<regex::Regex, String> {
    let mut expression = if options.regex { pattern.to_string() } else { regex::escape(pattern) };
    if options.whole_word {
        // `regex` has no look-around; \b with Unicode word characters matches the
        // same boundaries as the old (?<![\p{L}\p{N}_]) … (?![\p{L}\p{N}_]) guards.
        expression = format!(r"\b(?:{expression})\b");
    }
    RegexBuilder::new(&expression).case_insensitive(!options.case_sensitive).multi_line(true).build().map_err(|e| {
        match e {
            regex::Error::Syntax(message) => message.lines().last().unwrap_or("Invalid pattern").trim().to_string(),
            other => other.to_string(),
        }
    })
}

pub fn find(source: &str, pattern: &str, options: &Options, scope: Option<(usize, usize)>) -> Matches {
    let mut output = Matches::default();
    if pattern.is_empty() {
        return output;
    }
    let (start, end) = scope.unwrap_or((0, source.len()));
    let start = floor_boundary(source, start.min(source.len()));
    let end = floor_boundary(source, end.clamp(start, source.len()));
    let compiled = match build(pattern, options) {
        Ok(r) => r,
        Err(e) => {
            output.error = Some(e);
            return output;
        }
    };
    for m in compiled.find_iter(&source[start..end]) {
        if m.start() == m.end() {
            continue;
        }
        if output.ranges.len() >= LIMIT {
            output.truncated = true;
            break;
        }
        output.ranges.push((start + m.start(), start + m.end()));
    }
    output
}

/// The replacement text for one match, expanding `$1`-style groups in regex mode.
pub fn replacement_for(
    source: &str,
    range: (usize, usize),
    pattern: &str,
    replacement: &str,
    options: &Options,
) -> String {
    if !options.regex {
        return replacement.to_string();
    }
    match build(pattern, options) {
        Ok(compiled) => {
            let text = &source[range.0..range.1];
            match compiled.captures(text) {
                Some(caps) => {
                    let mut out = String::new();
                    caps.expand(replacement, &mut out);
                    out
                }
                None => replacement.to_string(),
            }
        }
        Err(_) => replacement.to_string(),
    }
}

/// Replaces every match, returning the new text and the number of replacements.
pub fn replace_all(
    source: &str,
    pattern: &str,
    replacement: &str,
    options: &Options,
    scope: Option<(usize, usize)>,
) -> (String, usize) {
    let found = find(source, pattern, options, scope);
    let mut out = String::with_capacity(source.len());
    let mut last = 0;
    for &range in &found.ranges {
        out.push_str(&source[last..range.0]);
        out.push_str(&replacement_for(source, range, pattern, replacement, options));
        last = range.1;
    }
    out.push_str(&source[last..]);
    (out, found.ranges.len())
}

pub fn floor_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_case_insensitive_byte_ranges() {
        let text = "Café cafe CAFE";
        let m = find(text, "cafe", &Options::default(), None);
        assert_eq!(m.ranges, vec![(6, 10), (11, 15)]);
        let m = find(text, "café", &Options::default(), None);
        assert_eq!(m.ranges, vec![(0, 5)]);
    }

    #[test]
    fn whole_word_and_regex() {
        let text = "cat concat cat_ cat";
        let opts = Options { whole_word: true, ..Default::default() };
        assert_eq!(find(text, "cat", &opts, None).ranges, vec![(0, 3), (16, 19)]);
        let opts = Options { regex: true, case_sensitive: true, ..Default::default() };
        assert_eq!(find("a1 b22", r"\d+", &opts, None).ranges, vec![(1, 2), (4, 6)]);
        assert!(find("x", "(", &opts, None).error.is_some());
    }

    #[test]
    fn scoped_and_replace_all() {
        let text = "one two one two";
        let m = find(text, "one", &Options::default(), Some((4, 15)));
        assert_eq!(m.ranges, vec![(8, 11)]);
        let opts = Options { regex: true, ..Default::default() };
        let (out, count) = replace_all("a-1 b-2", r"(\w)-(\d)", "$2$1", &opts, None);
        assert_eq!((out.as_str(), count), ("1a 2b", 2));
    }
}
