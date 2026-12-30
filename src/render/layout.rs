use termcolor::{Color, ColorSpec};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Style {
    pub fg: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
}

impl Style {
    pub fn spec(self, theme: super::Theme) -> ColorSpec {
        let dark = theme == super::Theme::Dark;
        let fg = self.fg.map(|color| match (color, dark) {
            (Color::Cyan, true) => Color::Rgb(103, 209, 223),
            (Color::Cyan, false) => Color::Rgb(0, 91, 117),
            (Color::Green, true) => Color::Rgb(145, 201, 133),
            (Color::Green, false) => Color::Rgb(26, 112, 50),
            (Color::Yellow, true) => Color::Rgb(229, 185, 92),
            (Color::Yellow, false) => Color::Rgb(130, 86, 0),
            (Color::Ansi256(8), true) => Color::Rgb(105, 123, 145),
            (Color::Ansi256(8), false) => Color::Rgb(104, 115, 126),
            (color, _) => color,
        });
        let mut spec = ColorSpec::new();
        spec.set_fg(fg)
            .set_bold(self.bold)
            .set_italic(self.italic)
            .set_strikethrough(self.strike)
            .set_underline(self.underline);
        spec
    }
    pub fn muted() -> Self {
        Self {
            fg: Some(Color::Ansi256(8)),
            ..Self::default()
        }
    }
    pub fn accent() -> Self {
        Self {
            fg: Some(Color::Cyan),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Span {
    pub text: String,
    pub style: Style,
    pub link: Option<std::sync::Arc<str>>,
}
impl Span {
    fn can_merge(&self, other: &Self) -> bool {
        self.style == other.style && self.link == other.link
    }
}
pub(crate) type Line = Vec<Span>;
pub(crate) type Lines = Vec<Line>;

pub(crate) fn span(text: impl Into<String>, style: Style) -> Span {
    // Parsers may decode numeric HTML entities into controls after input sanitation.
    let mut text = text.into();
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        text = crate::markdown::sanitize(&text);
    }
    Span {
        text,
        style,
        link: None,
    }
}
pub(crate) fn plain(text: impl Into<String>) -> Span {
    span(text, Style::default())
}
pub(crate) fn width(line: &[Span]) -> usize {
    line.iter().map(|s| s.text.width()).sum()
}
pub(crate) fn text(line: &[Span]) -> String {
    line.iter().map(|s| s.text.as_str()).collect()
}
pub(crate) fn push(line: &mut Line, value: Span) {
    if value.text.is_empty() {
        return;
    }
    if let Some(last) = line.last_mut()
        && last.can_merge(&value)
    {
        last.text.push_str(&value.text);
    } else {
        line.push(value);
    }
}

struct WrappedLines {
    columns: usize,
    lines: Lines,
    line: Line,
    used: usize,
}

impl WrappedLines {
    fn new(columns: usize) -> Self {
        Self {
            columns: columns.max(1),
            lines: Vec::new(),
            line: Vec::new(),
            used: 0,
        }
    }

    fn newline(&mut self) {
        self.lines.push(std::mem::take(&mut self.line));
        self.used = 0;
    }

    fn finish(mut self) -> Lines {
        if !self.line.is_empty() || self.lines.is_empty() {
            self.newline();
        }
        self.lines
    }

    fn break_if_needed(&mut self, extra: usize) {
        if self.used + extra > self.columns && !self.line.is_empty() {
            // Some ligatures (e.g. Arabic lam-alef) span multiple graphemes.
            // Check the exact width only when the running sum suggests a break.
            self.used = width(&self.line);
            if self.used + extra > self.columns {
                self.newline();
            }
        }
    }

    // Text is a slice of a sanitized span or a generated space/Unicode escape.
    fn append(&mut self, source: &Span, text: &str, columns: usize) {
        self.used += columns;
        if let Some(last) = self.line.last_mut()
            && last.can_merge(source)
        {
            last.text.push_str(text);
        } else {
            self.line.push(Span {
                text: text.to_owned(),
                style: source.style,
                link: source.link.clone(),
            });
        }
    }

    // Return the logical width before wrapping, for tab stops in code.
    fn write_text(&mut self, source: &Span, text: &str) -> usize {
        if text.is_ascii() {
            self.ascii(source, text);
            return text.len();
        }
        let mut logical = 0;
        for g in text.graphemes(true) {
            let size = g.width();
            if size > self.columns {
                let escaped = g.escape_unicode().to_string();
                self.ascii(source, &escaped);
                logical += escaped.len();
            } else {
                self.break_if_needed(size);
                self.append(source, g, size);
                logical += size;
            }
        }
        logical
    }

    fn ascii(&mut self, source: &Span, mut text: &str) {
        while !text.is_empty() {
            self.break_if_needed(1);
            let len = text.len().min(self.columns - self.used);
            self.append(source, &text[..len], len);
            text = &text[len..];
        }
    }

    fn flush_word(&mut self, word: &mut Vec<(&Span, &str)>, spaces: &mut Vec<(&Span, &str)>) {
        if word.is_empty() {
            return;
        }
        if !self.line.is_empty() {
            let extra = spaces
                .iter()
                .chain(word.iter())
                .map(|(_, s)| s.width())
                .sum();
            self.break_if_needed(extra);
        }
        if self.line.is_empty() {
            spaces.clear();
        } else {
            for (source, text) in spaces.drain(..) {
                self.append(source, text, text.width());
            }
        }
        for (source, text) in word.drain(..) {
            self.write_text(source, text);
        }
    }
}

/// Keep words as borrowed slices until we know whether their leading spaces fit.
/// A word can cross several styles or links.
pub(crate) fn wrap(spans: &[Span], columns: usize) -> Lines {
    let mut out = WrappedLines::new(columns);
    let mut word = Vec::new();
    let mut spaces = Vec::new();
    for s in spans {
        let mut start = 0;
        let mut separator = |i, space: &str| {
            if start < i {
                word.push((s, &s.text[start..i]));
            }
            out.flush_word(&mut word, &mut spaces);
            start = i + space.len();
            if space == "\n" {
                spaces.clear();
                out.newline();
            } else if !out.line.is_empty() && spaces.len() <= out.columns {
                // Once the spaces alone exceed the width, the whole run will be dropped.
                let text = if space == "\t" {
                    " "
                } else {
                    &s.text[i..start]
                };
                spaces.push((s, text));
            }
        };
        if s.text.is_ascii() {
            for (i, space) in s.text.match_indices([' ', '\t', '\n']) {
                separator(i, space);
            }
        } else {
            for (i, g) in s.text.grapheme_indices(true) {
                if g != "\u{00a0}" && g.chars().all(char::is_whitespace) {
                    separator(i, g);
                }
            }
        }
        if start < s.text.len() {
            word.push((s, &s.text[start..]));
        }
    }
    out.flush_word(&mut word, &mut spaces);
    out.finish()
}

pub(crate) fn join(into: &mut Lines, mut block: Lines, blank: bool) {
    if block.is_empty() {
        return;
    }
    if blank && !into.is_empty() {
        into.push(Vec::new());
    }
    into.append(&mut block);
}

pub(crate) fn prefix(lines: Lines, first: Span, rest: Span) -> Lines {
    lines
        .into_iter()
        .enumerate()
        .map(|(i, mut line)| {
            line.insert(0, if i == 0 { first.clone() } else { rest.clone() });
            line
        })
        .collect()
}

/// Wrap a code line without collapsing whitespace. Tabs use four-column stops.
pub(crate) fn wrap_code(line: &[Span], columns: usize) -> Lines {
    let mut out = WrappedLines::new(columns);
    let mut logical_column = 0;
    for s in line {
        for (i, text) in s.text.split('\t').enumerate() {
            if i > 0 {
                let count = 4 - logical_column % 4;
                out.ascii(s, &"    "[..count]);
                logical_column += count;
            }
            logical_column += out.write_text(s, text);
        }
    }
    out.finish()
}

/// Keep long labels readable without consuming all of the body width.
pub(crate) fn labeled(label: Span, body: impl FnOnce(usize) -> Lines, columns: usize) -> Lines {
    let indent = label.text.width();
    // A label that technically fits can still leave an unreadably thin body.
    let minimum_body = (columns / 2).clamp(2, 16);
    if columns >= indent.saturating_add(minimum_body) {
        let mut lines = body(columns - indent);
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        prefix(lines, label, plain(" ".repeat(indent)))
    } else {
        let mut lines = wrap(&[span(label.text.trim_end(), label.style)], columns);
        lines.extend(body(columns));
        lines
    }
}
