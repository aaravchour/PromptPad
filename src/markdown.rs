//! Markdown source highlighting for the editor, and a safe native preview.
//!
//! The preview never loads images or remote resources, never follows links and
//! runs no scripts: it only lays out text.

use crate::theme::{Palette, weight};
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Stroke};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Copy, PartialEq)]
pub struct EditorStyle {
    pub font_size: f32,
    pub line_spacing: f32,
    pub monospace: bool,
}

impl EditorStyle {
    pub fn line_height(&self) -> f32 {
        self.font_size + self.line_spacing * 2.0
    }
    fn body_font(&self) -> FontId {
        FontId::new(self.font_size, if self.monospace { FontFamily::Monospace } else { FontFamily::Proportional })
    }
    fn code_font(&self) -> FontId {
        FontId::new(self.font_size * 0.93, FontFamily::Monospace)
    }
}

/// Byte ranges to tint: find matches, with the current one emphasised.
#[derive(Clone, Default, PartialEq)]
pub struct Highlights {
    pub matches: Vec<(usize, usize)>,
    pub current: Option<usize>,
}

struct Builder<'a> {
    job: LayoutJob,
    palette: &'a Palette,
    style: EditorStyle,
    highlights: &'a Highlights,
    /// Index of the first highlight that may still apply.
    next_highlight: usize,
}

impl Builder<'_> {
    fn base(&self) -> TextFormat {
        TextFormat {
            font_id: self.style.body_font(),
            color: self.palette.text,
            line_height: Some(self.style.line_height()),
            ..Default::default()
        }
    }

    /// Appends `text` (which starts at byte `offset` of the source), splitting it
    /// wherever a find highlight begins or ends.
    fn push(&mut self, text: &str, offset: usize, format: TextFormat) {
        if text.is_empty() {
            return;
        }
        let end = offset + text.len();
        let mut cursor = offset;
        let matches = &self.highlights.matches;
        while self.next_highlight < matches.len() && matches[self.next_highlight].1 <= cursor {
            self.next_highlight += 1;
        }
        let mut i = self.next_highlight;
        while cursor < end {
            let Some(&(m_start, m_end)) = matches.get(i).filter(|m| m.0 < end) else {
                self.job.append(&text[cursor - offset..], 0.0, format.clone());
                return;
            };
            if m_start > cursor {
                self.job.append(&text[cursor - offset..m_start - offset], 0.0, format.clone());
                cursor = m_start;
            }
            let stop = m_end.min(end);
            let mut tinted = format.clone();
            tinted.background = if self.highlights.current == Some(i) {
                self.palette.accent.gamma_multiply(0.45)
            } else {
                self.palette.match_bg
            };
            self.job.append(&text[cursor - offset..stop - offset], 0.0, tinted);
            cursor = stop;
            if m_end <= end {
                i += 1;
            }
        }
    }

    fn inline(&mut self, text: &str, offset: usize, base: TextFormat) {
        let bytes = text.as_bytes();
        let mut plain_start = 0;
        let mut i = 0;
        while i < bytes.len() {
            let c = bytes[i];
            let found: Option<(usize, TextFormat)> = match c {
                b'`' => text[i + 1..].find('`').map(|close| {
                    let mut f = base.clone();
                    f.font_id = self.style.code_font();
                    f.background = self.palette.code_bg;
                    f.color = if self.palette.dark { self.palette.text } else { Color32::from_rgb(0x8A, 0x3F, 0x6B) };
                    (i + 1 + close + 1, f)
                }),
                b'*' | b'_' if bytes.get(i + 1) == Some(&c) => {
                    let marker = if c == b'*' { "**" } else { "__" };
                    text[i + 2..].find(marker).filter(|&n| n > 0).map(|close| {
                        let mut f = base.clone();
                        f.coords = weight(680.0);
                        (i + 2 + close + 2, f)
                    })
                }
                b'*' | b'_'
                    if bytes.get(i + 1).is_some_and(|n| !n.is_ascii_whitespace())
                        && (c == b'*' || i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) =>
                {
                    let marker = c as char;
                    text[i + 1..].find(marker).filter(|&n| n > 0).map(|close| {
                        let mut f = base.clone();
                        f.italics = true;
                        (i + 1 + close + 1, f)
                    })
                }
                b'~' if bytes.get(i + 1) == Some(&b'~') => text[i + 2..].find("~~").map(|close| {
                    let mut f = base.clone();
                    f.strikethrough = Stroke::new(1.0, self.palette.secondary);
                    f.color = self.palette.secondary;
                    (i + 2 + close + 2, f)
                }),
                b'[' => text[i..].find("](").and_then(|mid| {
                    let after = i + mid + 2;
                    text[after..].find(')').map(|close| {
                        let mut f = base.clone();
                        f.color = self.palette.accent;
                        (after + close + 1, f)
                    })
                }),
                _ => None,
            };
            if let Some((end, format)) = found {
                self.push(&text[plain_start..i], offset + plain_start, base.clone());
                self.push(&text[i..end], offset + i, format);
                i = end;
                plain_start = end;
            } else {
                i += text[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
        self.push(&text[plain_start..], offset + plain_start, base);
    }
}

fn list_marker_len(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    let bytes = rest.as_bytes();
    if matches!(bytes.first(), Some(b'-' | b'*' | b'+')) && matches!(bytes.get(1), Some(b' ' | b'\t')) {
        let mut len = indent + 2;
        let after = &rest[2..];
        if after.starts_with("[ ] ") || after.starts_with("[x] ") || after.starts_with("[X] ") {
            len += 4;
        }
        return Some(len);
    }
    let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits)
        && matches!(bytes.get(digits), Some(b'.' | b')'))
        && matches!(bytes.get(digits + 1), Some(b' ' | b'\t'))
    {
        return Some(indent + digits + 2);
    }
    None
}

/// Builds the highlighted layout for the editor. Byte offsets in `highlights`
/// refer to `source`.
pub fn highlight(source: &str, palette: &Palette, style: EditorStyle, highlights: &Highlights) -> LayoutJob {
    let mut b = Builder { job: LayoutJob::default(), palette, style, highlights, next_highlight: 0 };
    let mut fence: Option<(u8, usize)> = None;
    let mut offset = 0;
    for line in source.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let newline = &line[content.len()..];
        let trimmed = content.trim_start_matches(' ');
        let indent = content.len() - trimmed.len();
        let fence_marker = trimmed.bytes().next().filter(|c| *c == b'`' || *c == b'~');
        let fence_run = fence_marker.map(|m| trimmed.bytes().take_while(|c| *c == m).count()).unwrap_or(0);

        // Fenced code is coloured monospace without a per-line background:
        // a background sized to each line's text reads as ragged patches.
        let mut code = b.base();
        code.font_id = style.code_font();
        code.color = palette.accent.gamma_multiply(0.85);

        if let Some((marker, length)) = fence {
            if indent <= 3
                && fence_marker == Some(marker)
                && fence_run >= length
                && trimmed[fence_run..].trim().is_empty()
            {
                fence = None;
                let mut f = code.clone();
                f.color = palette.faint;
                b.push(content, offset, f);
            } else {
                b.push(content, offset, code);
            }
        } else if indent <= 3 && fence_run >= 3 {
            fence = Some((fence_marker.unwrap_or(b'`'), fence_run));
            let mut f = code.clone();
            f.color = palette.faint;
            b.push(content, offset, f);
        } else {
            let hashes = trimmed.bytes().take_while(|c| *c == b'#').count();
            let is_heading = indent <= 3
                && (1..=6).contains(&hashes)
                && matches!(trimmed.as_bytes().get(hashes), None | Some(b' ' | b'\t'));
            if is_heading {
                let marker_end = indent + hashes;
                let mut marker = b.base();
                marker.color = palette.accent;
                b.push(&content[..marker_end], offset, marker);
                let mut title = b.base();
                title.coords = weight(match hashes {
                    1 => 720.0,
                    2 => 680.0,
                    _ => 640.0,
                });
                b.inline(&content[marker_end..], offset + marker_end, title);
            } else if trimmed.starts_with('>') {
                let marker_len = indent + 1 + usize::from(trimmed.as_bytes().get(1) == Some(&b' '));
                let mut marker = b.base();
                marker.color = palette.accent;
                b.push(&content[..marker_len], offset, marker);
                let mut quote = b.base();
                quote.color = palette.secondary;
                quote.italics = true;
                b.inline(&content[marker_len..], offset + marker_len, quote);
            } else if let Some(len) = list_marker_len(content) {
                let mut marker = b.base();
                marker.color = palette.accent;
                b.push(&content[..len], offset, marker);
                b.inline(&content[len..], offset + len, b.base());
            } else if indent <= 3
                && !trimmed.is_empty()
                && trimmed.bytes().all(|c| matches!(c, b'-' | b'*' | b'_' | b'=' | b' '))
                && trimmed.trim().len() >= 3
            {
                let mut rule = b.base();
                rule.color = palette.faint;
                b.push(content, offset, rule);
            } else {
                b.inline(content, offset, b.base());
            }
        }
        b.push(newline, offset + content.len(), b.base());
        offset += line.len();
    }
    if source.is_empty() {
        // An empty job still needs the right line height for the caret.
        b.job.append("", 0.0, b.base());
    }
    b.job
}

// ---------------------------------------------------------------------------
// Preview

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: bool,
    pub strike: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Paragraph { spans: Vec<Span>, quote: usize },
    Item { depth: usize, marker: String, spans: Vec<Span>, quote: usize },
    Code(String),
    Rule,
}

/// Parses Markdown into a flat list of blocks for the preview.
pub fn parse_blocks(source: &str) -> Vec<Block> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut blocks = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut style = Span::default();
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quote = 0usize;
    let mut heading: Option<u8> = None;
    let mut in_item: Option<String> = None;
    let mut code: Option<String> = None;
    let mut image_depth = 0usize;

    fn flush(
        blocks: &mut Vec<Block>,
        spans: &mut Vec<Span>,
        heading: Option<u8>,
        item: &mut Option<String>,
        depth: usize,
        quote: usize,
    ) {
        if spans.iter().all(|s| s.text.trim().is_empty()) && item.is_none() {
            spans.clear();
            return;
        }
        let taken = std::mem::take(spans);
        if let Some(level) = heading {
            blocks.push(Block::Heading(level, taken));
        } else if let Some(marker) = item.take() {
            blocks.push(Block::Item { depth: depth.saturating_sub(1), marker, spans: taken, quote });
        } else {
            blocks.push(Block::Paragraph { spans: taken, quote });
        }
    }

    let push_text = |spans: &mut Vec<Span>, style: &Span, text: &str| {
        if let Some(last) = spans.last_mut()
            && last.bold == style.bold
            && last.italic == style.italic
            && last.code == style.code
            && last.link == style.link
            && last.strike == style.strike
        {
            last.text.push_str(text);
            return;
        }
        spans.push(Span { text: text.to_string(), ..style.clone() });
    };

    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    heading = Some(match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    })
                }
                Tag::BlockQuote(_) => quote += 1,
                Tag::CodeBlock(kind) => {
                    code = Some(String::new());
                    let _ = matches!(kind, CodeBlockKind::Fenced(_));
                }
                Tag::List(start) => {
                    if in_item.is_some() {
                        flush(&mut blocks, &mut spans, None, &mut in_item, lists.len(), quote);
                    }
                    lists.push(start);
                }
                Tag::Item => {
                    let marker = match lists.last_mut() {
                        Some(Some(n)) => {
                            let m = format!("{n}.");
                            *n += 1;
                            m
                        }
                        _ => if lists.len() > 1 { "◦" } else { "•" }.to_string(),
                    };
                    in_item = Some(marker);
                }
                Tag::Emphasis => style.italic = true,
                Tag::Strong => style.bold = true,
                Tag::Strikethrough => style.strike = true,
                Tag::Link { .. } => style.link = true,
                Tag::Image { .. } => {
                    image_depth += 1;
                    push_text(&mut spans, &style, "[image: ");
                }
                Tag::TableCell if !spans.is_empty() => {
                    push_text(&mut spans, &style, "   │   ");
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Heading(_) => {
                    flush(&mut blocks, &mut spans, heading, &mut in_item, lists.len(), quote);
                    heading = None;
                }
                TagEnd::Paragraph | TagEnd::TableRow | TagEnd::TableHead => {
                    if in_item.is_none() {
                        flush(&mut blocks, &mut spans, None, &mut in_item, lists.len(), quote);
                    } else if !spans.is_empty() {
                        push_text(&mut spans, &style, " ");
                    }
                }
                TagEnd::Item => {
                    if let Some(last) = spans.last_mut() {
                        let trimmed = last.text.trim_end().len();
                        last.text.truncate(trimmed);
                    }
                    if in_item.is_some() {
                        flush(&mut blocks, &mut spans, None, &mut in_item, lists.len(), quote);
                    }
                }
                TagEnd::List(_) => {
                    lists.pop();
                }
                TagEnd::BlockQuote(_) => quote = quote.saturating_sub(1),
                TagEnd::CodeBlock => {
                    if let Some(text) = code.take() {
                        blocks.push(Block::Code(text.trim_end_matches('\n').to_string()));
                    }
                }
                TagEnd::Emphasis => style.italic = false,
                TagEnd::Strong => style.bold = false,
                TagEnd::Strikethrough => style.strike = false,
                TagEnd::Link => style.link = false,
                TagEnd::Image => {
                    image_depth = image_depth.saturating_sub(1);
                    push_text(&mut spans, &style, "]");
                }
                _ => {}
            },
            Event::Text(text) => {
                if let Some(buffer) = code.as_mut() {
                    buffer.push_str(&text);
                } else {
                    push_text(&mut spans, &style, &text);
                }
            }
            Event::Code(text) => {
                let mut s = style.clone();
                s.code = true;
                spans.push(Span { text: text.to_string(), ..s });
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                if let Some(buffer) = code.as_mut() {
                    buffer.push_str(&html);
                } else if html.trim() != "<u>" && html.trim() != "</u>" {
                    push_text(&mut spans, &style, &html);
                }
            }
            Event::SoftBreak => push_text(&mut spans, &style, " "),
            Event::HardBreak => push_text(&mut spans, &style, "\n"),
            Event::Rule => blocks.push(Block::Rule),
            Event::TaskListMarker(done) => push_text(&mut spans, &style, if done { "☑ " } else { "☐ " }),
            Event::FootnoteReference(name) => push_text(&mut spans, &style, &format!("[{name}]")),
            _ => {}
        }
    }
    flush(&mut blocks, &mut spans, heading, &mut in_item, lists.len(), quote);
    let _ = image_depth;
    blocks
}

fn spans_job(spans: &[Span], palette: &Palette, size: f32, base_weight: f32, color: Color32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for span in spans {
        let mut f = TextFormat {
            font_id: FontId::new(
                if span.code { size * 0.9 } else { size },
                if span.code { FontFamily::Monospace } else { FontFamily::Proportional },
            ),
            color,
            line_height: Some(size * 1.55),
            italics: span.italic,
            ..Default::default()
        };
        f.coords = weight(if span.bold { base_weight.max(650.0) + 60.0 } else { base_weight });
        if span.code {
            f.background = palette.code_bg;
        }
        if span.link {
            f.color = palette.accent;
            f.underline = Stroke::new(1.0, palette.accent.gamma_multiply(0.5));
        }
        if span.strike {
            f.strikethrough = Stroke::new(1.0, palette.secondary);
        }
        job.append(&span.text, 0.0, f);
    }
    job
}

/// Draws the preview blocks into `ui`, which should already be width-limited.
pub fn show_preview(ui: &mut egui::Ui, blocks: &[Block], palette: &Palette, base: f32) {
    let width = ui.available_width();
    if blocks.is_empty() {
        ui.add_space(8.0);
        ui.label(egui::RichText::new("Nothing to preview yet.").color(palette.faint).size(base));
        return;
    }
    let mut previous_was_item = false;
    for (index, block) in blocks.iter().enumerate() {
        let is_item = matches!(block, Block::Item { .. });
        if index > 0 {
            let gap = match block {
                Block::Heading(1, _) => base * 1.4,
                Block::Heading(..) => base * 1.1,
                Block::Item { .. } if previous_was_item => base * 0.25,
                _ => base * 0.75,
            };
            ui.add_space(gap);
        }
        previous_was_item = is_item;
        match block {
            Block::Heading(level, spans) => {
                let (size, w) = match level {
                    1 => (base * 1.75, 720.0),
                    2 => (base * 1.4, 690.0),
                    3 => (base * 1.18, 660.0),
                    _ => (base * 1.05, 640.0),
                };
                let job = spans_job(spans, palette, size, w, palette.text, width);
                ui.label(job);
            }
            Block::Paragraph { spans, quote } => {
                if *quote > 0 {
                    quoted(ui, palette, *quote, |ui| {
                        let job = spans_job(spans, palette, base, 420.0, palette.secondary, ui.available_width());
                        ui.label(job);
                    });
                } else {
                    ui.label(spans_job(spans, palette, base, 420.0, palette.text, width));
                }
            }
            Block::Item { depth, marker, spans, quote } => {
                let draw = |ui: &mut egui::Ui| {
                    ui.horizontal_top(|ui| {
                        ui.add_space(*depth as f32 * base * 1.4);
                        let marker_width = base * 1.4;
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(marker_width, base * 1.55), egui::Sense::hover());
                        ui.painter().text(
                            rect.left_center(),
                            egui::Align2::LEFT_CENTER,
                            marker,
                            FontId::proportional(base),
                            palette.accent,
                        );
                        let job = spans_job(spans, palette, base, 420.0, palette.text, ui.available_width());
                        ui.label(job);
                    });
                };
                if *quote > 0 {
                    quoted(ui, palette, *quote, draw);
                } else {
                    draw(ui);
                }
            }
            Block::Code(text) => {
                egui::Frame::new()
                    .fill(palette.code_bg)
                    .corner_radius(8)
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let mut job = LayoutJob::default();
                        job.wrap.max_width = ui.available_width();
                        job.append(
                            text,
                            0.0,
                            TextFormat {
                                font_id: FontId::monospace(base * 0.88),
                                color: palette.text,
                                line_height: Some(base * 1.4),
                                ..Default::default()
                            },
                        );
                        ui.label(job);
                    });
            }
            Block::Rule => {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(width, base), egui::Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, palette.border));
            }
        }
    }
}

fn quoted(ui: &mut egui::Ui, palette: &Palette, depth: usize, add: impl FnOnce(&mut egui::Ui)) {
    let response = ui.horizontal_top(|ui| {
        ui.add_space(depth as f32 * 16.0);
        ui.vertical(add);
    });
    let rect = response.response.rect;
    for d in 0..depth {
        let x = rect.left() + d as f32 * 16.0 + 3.0;
        ui.painter().vline(x, rect.y_range(), Stroke::new(3.0, palette.accent.gamma_multiply(0.35)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_cover_common_markdown() {
        let source = "# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n  1. nested\n\n> quoted\n\n```\nlet x = 1;\n```\n\n---\n![alt](http://example.com/x.png)\n";
        let blocks = parse_blocks(source);
        assert!(matches!(&blocks[0], Block::Heading(1, s) if s[0].text == "Title"));
        assert!(
            matches!(&blocks[1], Block::Paragraph { spans, quote: 0 } if spans.iter().any(|s| s.bold && s.text == "bold") && spans.iter().any(|s| s.code))
        );
        let items: Vec<_> = blocks
            .iter()
            .filter_map(
                |b| if let Block::Item { depth, marker, .. } = b { Some((*depth, marker.clone())) } else { None },
            )
            .collect();
        assert_eq!(items, vec![(0, "•".into()), (0, "•".into()), (1, "1.".into())]);
        assert!(blocks.iter().any(|b| matches!(b, Block::Paragraph { quote: 1, .. })));
        assert!(blocks.contains(&Block::Code("let x = 1;".into())));
        assert!(blocks.contains(&Block::Rule));
        assert!(blocks.iter().any(
            |b| matches!(b, Block::Paragraph { spans, .. } if spans.iter().any(|s| s.text.contains("[image: alt]")))
        ));
    }

    #[test]
    fn highlight_preserves_every_byte() {
        let palette = Palette::new(false);
        let style = EditorStyle { font_size: 14.0, line_spacing: 3.0, monospace: false };
        let source = "# Head ☕\n- item **b** `c` [l](u)\n```\ncode\n```\n> q\r\nplain *i*";
        let hl = Highlights { matches: vec![(2, 6), (20, 30)], current: Some(1) };
        let job = highlight(source, &palette, style, &hl);
        assert_eq!(job.text, source);
    }
}
