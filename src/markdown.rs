//! Turns Markdown into styled rows. Parsing happens once per load, wrapping once per width.
use crate::viewer::{self, Line, Marks, TEXT};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

const DIM: Color = Color::Rgb(0xa3, 0xa9, 0xb5);
const RULE: Color = Color::Rgb(0x5b, 0x62, 0x70);
const WHITE: Color = Color::Rgb(0xff, 0xff, 0xff);
const BLUE: Color = Color::Rgb(0x8a, 0xb8, 0xff);
const TEAL: Color = Color::Rgb(0x7f, 0xd1, 0xc1);
const YELLOW: Color = Color::Rgb(0xe5, 0xc0, 0x7b);
const GREEN: Color = Color::Rgb(0x8f, 0xd1, 0x9e);
const CODE_BG: Color = Color::Rgb(0x25, 0x29, 0x32);

/// Longer lines of prose are hard to read. Tables and code may be wider.
const PROSE_WIDTH: usize = 100;

/// One character, its look, the source line it came from, and its link. Links count from 1.
type Ch = (char, Style, usize, u16);
type Span = (Style, String);

#[derive(Debug, Clone)]
struct Block {
    /// Before the first row: quote bars, indents and the list marker. Later rows use `rest`.
    first: Vec<Span>,
    rest: Vec<Span>,
    body: Body,
}

#[derive(Debug, Clone)]
enum Body {
    Gap,
    Rule,
    Text(Vec<Ch>),
    /// Coloured lines, and the source line of the first.
    Code(Vec<Line>, usize),
    Table { align: Vec<Alignment>, rows: Vec<Vec<Vec<Ch>>>, headed: bool },
}

pub struct Document {
    blocks: Vec<Block>,
    links: Vec<String>,
    /// Each heading's anchor and source line.
    headings: Vec<(String, usize)>,
}

pub struct Row {
    pub spans: Vec<Span>,
    /// Code blocks have a background from the column given to the right edge.
    pub bg: Option<(u16, Color)>,
    /// The source line it starts on.
    pub line: usize,
    pub changed: bool,
    /// Columns that link somewhere.
    pub links: Vec<(Range<usize>, String)>,
}

enum Container {
    Quote,
    List(Option<u64>),
    Item { marker: String, colour: Color, used: bool },
}

struct Builder {
    blocks: Vec<Block>,
    inside: Vec<Container>,
    styles: Vec<Style>,
    text: Vec<Ch>,
    links: Vec<String>,
    link: u16,
    headings: Vec<(String, usize)>,
    /// Source offsets where lines start.
    starts: Vec<usize>,
}

pub fn parse(source: &str) -> Document {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_WIKILINKS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut b = Builder {
        blocks: vec![],
        inside: vec![],
        styles: vec![Style::new().fg(TEXT)],
        text: vec![],
        links: vec![],
        link: 0,
        headings: vec![],
        starts: std::iter::once(0).chain(source.match_indices('\n').map(|(i, _)| i + 1)).collect(),
    };
    let mut code: Option<(String, String, usize)> = None;
    let mut html: Option<(String, usize)> = None;
    let mut table: Option<(Vec<Alignment>, Vec<Vec<Vec<Ch>>>)> = None;
    for (event, at) in Parser::new_ext(source, options).into_offset_iter() {
        let line = b.line_of(at.start);
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => b.gap(),
                Tag::Heading { level, .. } => {
                    b.flush();
                    b.gap();
                    let style = match level {
                        HeadingLevel::H1 => Style::new().fg(WHITE).add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                        HeadingLevel::H2 => Style::new().fg(BLUE).add_modifier(Modifier::BOLD),
                        HeadingLevel::H3 => Style::new().fg(TEAL).add_modifier(Modifier::BOLD),
                        _ => Style::new().fg(TEXT).add_modifier(Modifier::BOLD),
                    };
                    b.styles.push(style);
                }
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.gap();
                    b.inside.push(Container::Quote);
                }
                Tag::List(start) => {
                    b.flush();
                    if !b.inside.iter().any(|c| matches!(c, Container::Item { .. })) {
                        b.gap();
                    }
                    b.inside.push(Container::List(start));
                }
                Tag::Item => {
                    b.flush();
                    let marker = match b.inside.last_mut() {
                        Some(Container::List(Some(n))) => {
                            *n += 1;
                            format!("{}. ", *n - 1)
                        }
                        _ => "• ".into(),
                    };
                    b.inside.push(Container::Item { marker, colour: DIM, used: false });
                }
                Tag::CodeBlock(kind) => {
                    b.flush();
                    b.gap();
                    let language = match kind {
                        CodeBlockKind::Fenced(l) => l.split([' ', ',', '{']).next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    code = Some((language, String::new(), 0));
                }
                Tag::MetadataBlock(_) => code = Some(("yaml".into(), String::new(), 0)),
                Tag::HtmlBlock => html = Some((String::new(), line)),
                Tag::Table(align) => {
                    b.flush();
                    b.gap();
                    table = Some((align, vec![]));
                }
                Tag::TableHead | Tag::TableRow => {
                    if let Some((_, rows)) = &mut table {
                        rows.push(vec![]);
                    }
                }
                Tag::Emphasis => b.push_style(|s| s.add_modifier(Modifier::ITALIC)),
                Tag::Strong => b.push_style(|s| {
                    let s = s.add_modifier(Modifier::BOLD);
                    if s.fg == Some(TEXT) { s.fg(WHITE) } else { s }
                }),
                Tag::Strikethrough => b.push_style(|s| s.add_modifier(Modifier::CROSSED_OUT)),
                Tag::Link { dest_url, .. } => {
                    b.push_style(|s| s.fg(TEAL).add_modifier(Modifier::UNDERLINED));
                    b.links.push(dest_url.to_string());
                    b.link = b.links.len().try_into().unwrap_or(0);
                }
                Tag::Image { .. } => {
                    b.push_style(|s| s.fg(DIM));
                    b.add("[image: ", line);
                }
                Tag::FootnoteDefinition(name) => {
                    b.flush();
                    b.gap();
                    b.inside.push(Container::Item { marker: format!("[{name}] "), colour: DIM, used: false });
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => b.flush(),
                TagEnd::Heading(_) => {
                    let title: String = b.text.iter().map(|c| c.0).collect();
                    b.headings.push((anchor(&title), line));
                    b.flush();
                    b.styles.pop();
                }
                TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item | TagEnd::FootnoteDefinition => {
                    b.flush();
                    // An empty list item still shows its marker.
                    if matches!(b.inside.last(), Some(Container::Item { used: false, .. })) {
                        b.push(Body::Text(vec![(' ', Style::new(), line, 0)]));
                    }
                    b.inside.pop();
                }
                TagEnd::CodeBlock | TagEnd::MetadataBlock(_) => {
                    if let Some((language, text, first)) = code.take() {
                        b.push(Body::Code(viewer::colour_code(&language, &text), first));
                    }
                }
                TagEnd::HtmlBlock => {
                    if let Some((text, line)) = html.take() {
                        let text = strip_tags(&text);
                        if !text.is_empty() {
                            b.gap();
                            b.add(&text, line);
                            b.flush();
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some((align, mut rows)) = table.take() {
                        // Markdown insists on a header, so some tables have a blank one.
                        let headed = rows.first().is_some_and(|h| h.iter().flatten().any(|c| c.0 != ' '));
                        if !headed && rows.len() > 1 {
                            rows.remove(0);
                        }
                        b.push(Body::Table { align, rows, headed });
                    }
                }
                TagEnd::TableCell => {
                    let cell = std::mem::take(&mut b.text);
                    if let Some(row) = table.as_mut().and_then(|t| t.1.last_mut()) {
                        row.push(cell);
                    }
                }
                TagEnd::Image => {
                    b.add("]", line);
                    b.styles.pop();
                }
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                    if tag == TagEnd::Link {
                        b.link = 0;
                    }
                    b.styles.pop();
                }
                _ => {}
            },
            Event::Text(t) => match &mut code {
                Some((_, text, first)) => {
                    if text.is_empty() {
                        *first = line;
                    }
                    text.push_str(&t);
                }
                None => b.add(&t, line),
            },
            Event::Code(t) => {
                b.push_style(|s| s.fg(YELLOW));
                b.add(&t, line);
                b.styles.pop();
            }
            Event::Html(t) => {
                if let Some((text, _)) = &mut html {
                    text.push_str(&t);
                }
            }
            Event::InlineHtml(t) if t.to_lowercase().starts_with("<br") => b.add("\n", line),
            Event::FootnoteReference(n) => b.add(&format!("[{n}]"), line),
            Event::SoftBreak => b.add(" ", line),
            Event::HardBreak => b.add("\n", line),
            Event::Rule => {
                b.flush();
                b.gap();
                b.push(Body::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Container::Item { marker, colour, .. }) =
                    b.inside.iter_mut().rev().find(|c| matches!(c, Container::Item { .. }))
                {
                    *marker = if done { "✓ ".into() } else { "☐ ".into() };
                    *colour = if done { GREEN } else { TEXT };
                }
            }
            _ => {}
        }
    }
    b.flush();
    Document { blocks: b.blocks, links: b.links, headings: b.headings }
}

impl Builder {
    /// 1-based source line of an offset.
    fn line_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|s| *s <= offset)
    }

    fn push_style(&mut self, change: impl Fn(Style) -> Style) {
        let now = *self.styles.last().unwrap_or(&Style::new());
        self.styles.push(change(now));
    }

    fn add(&mut self, text: &str, line: usize) {
        let style = *self.styles.last().unwrap_or(&Style::new());
        let shown = text.chars().filter(|c| *c == '\n' || !c.is_control());
        let link = self.link;
        self.text.extend(shown.map(|c| (c, style, line, link)));
    }

    fn flush(&mut self) {
        let text = std::mem::take(&mut self.text);
        if !text.is_empty() {
            self.push(Body::Text(text));
        }
    }

    /// A blank row, unless one is there already.
    fn gap(&mut self) {
        if self.blocks.last().is_some_and(|b| !matches!(b.body, Body::Gap)) {
            let bars: Vec<Span> = self
                .inside
                .iter()
                .take_while(|c| matches!(c, Container::Quote))
                .map(|_| (Style::new().fg(RULE), "┃ ".into()))
                .collect();
            self.blocks.push(Block { first: bars.clone(), rest: bars, body: Body::Gap });
        }
    }

    fn push(&mut self, body: Body) {
        let (mut first, mut rest) = (vec![], vec![]);
        for c in &mut self.inside {
            match c {
                Container::Quote => {
                    let bar = (Style::new().fg(RULE), "┃ ".to_string());
                    first.push(bar.clone());
                    rest.push(bar);
                }
                Container::List(_) => {}
                Container::Item { marker, colour, used } => {
                    let blank = (Style::new(), " ".repeat(marker.chars().count()));
                    first.push(if *used { blank.clone() } else { (Style::new().fg(*colour), marker.clone()) });
                    rest.push(blank);
                    *used = true;
                }
            }
        }
        self.blocks.push(Block { first, rest, body });
    }
}

/// Drops tags and comments, keeping the words between them.
fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let end = if rest[i..].starts_with("<!--") { "-->" } else { ">" };
        rest = rest[i..].find(end).map_or("", |j| &rest[i + j + end.len()..]);
    }
    out.push_str(rest);
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

fn char_width(c: char) -> usize {
    c.width().unwrap_or(0)
}

fn wide(text: &[Ch]) -> usize {
    text.iter().map(|c| char_width(c.0)).sum()
}

/// Splits text into rows no wider than `max`, at spaces where it can, or else after a slash.
fn wrap(text: &[Ch], max: usize) -> Vec<Range<usize>> {
    let max = max.max(1);
    let mut rows = Vec::new();
    let (mut start, mut width, mut space, mut slash) = (0, 0, None, None);
    let mut i = 0;
    while i < text.len() {
        let c = text[i].0;
        if c == '\n' {
            rows.push(start..i);
            (start, width, space, slash) = (i + 1, 0, None, None);
        } else if width + char_width(c) > max && i > start {
            if c == ' ' {
                rows.push(start..i);
                start = i + 1;
            } else if let Some(s) = space {
                rows.push(start..s);
                start = s + 1;
            } else {
                let at = slash.unwrap_or(i);
                rows.push(start..at);
                start = at;
            }
            i = start;
            (width, space, slash) = (0, None, None);
            continue;
        } else {
            if c == ' ' {
                space = Some(i);
            } else if c == '/' && i > start {
                slash = Some(i + 1);
            }
            width += char_width(c);
        }
        i += 1;
    }
    if start < text.len() || rows.is_empty() {
        rows.push(start..text.len());
    }
    rows
}

fn spans(text: &[Ch]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for (c, style, ..) in text {
        match out.last_mut() {
            Some((s, t)) if s == style => t.push(*c),
            _ => out.push((*style, c.to_string())),
        }
    }
    out
}

/// Shares the room out so the wordiest columns get the most, which keeps the table short.
fn column_widths(natural: &[usize], words: &[usize], room: usize) -> Vec<usize> {
    // Enough for each column's longest word, within reason.
    let mut widths: Vec<usize> = natural.iter().zip(words).map(|(n, w)| *n.min(w.clamp(&12, &26))).collect();
    if widths.iter().sum::<usize>() > room {
        // Too narrow even for that, so split it evenly.
        let share = (room / natural.len().max(1)).max(1);
        return natural.iter().map(|n| *n.min(&share)).collect();
    }
    for _ in widths.iter().sum()..room {
        // Give one more to whichever column would wrap onto the most rows.
        let next = (0..widths.len()).filter(|i| widths[*i] < natural[*i]).max_by_key(|i| natural[*i] * 100 / widths[*i]);
        let Some(i) = next else { break };
        widths[i] += 1;
    }
    widths
}

/// The name a heading gets in a link, such as "still-to-decide".
fn anchor(title: &str) -> String {
    let kept = title.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect::<String>();
    kept.replace(' ', "-")
}

impl Document {
    /// The source line of the heading that "#name" points to.
    pub fn heading(&self, name: &str) -> Option<usize> {
        let name = name.trim_start_matches('#').to_lowercase();
        self.headings.iter().find(|(a, _)| *a == name).map(|(_, l)| *l)
    }

    /// Where the links are in text that starts at column `x`.
    fn links_in(&self, text: &[Ch], mut x: usize, found: &mut Vec<(Range<usize>, String)>) {
        let mut last = 0;
        for c in text {
            let w = char_width(c.0);
            match (c.3, found.last_mut()) {
                (0, _) => {}
                (l, Some((r, _))) if l == last && r.end == x => r.end += w,
                (l, _) => found.push((x..x + w, self.links[l as usize - 1].clone())),
            }
            (last, x) = (c.3, x + w);
        }
    }

    pub fn rows(&self, width: usize, marks: &Marks) -> Vec<Row> {
        let mut out: Vec<Row> = Vec::new();
        let mut line = 1;
        for b in &self.blocks {
            let prefix_width: usize = b.rest.iter().flat_map(|(_, s)| s.chars()).map(char_width).sum();
            let room = width.saturating_sub(prefix_width).max(10);
            let begin = out.len();
            let mut row = |body: Vec<Span>, bg, line, changed, links| {
                let mut spans = if out.len() == begin { b.first.clone() } else { b.rest.clone() };
                spans.extend(body);
                out.push(Row { spans, bg, line, changed, links });
            };
            match &b.body {
                Body::Gap => row(vec![], None, line, false, vec![]),
                Body::Rule => row(vec![(Style::new().fg(RULE), "─".repeat(room.min(PROSE_WIDTH)))], None, line, false, vec![]),
                Body::Text(t) => {
                    for r in wrap(t, room.min(PROSE_WIDTH)) {
                        let t = &t[r];
                        line = t.first().map_or(line, |c| c.2);
                        let mut links = vec![];
                        self.links_in(t, prefix_width, &mut links);
                        row(spans(t), None, line, t.iter().any(|c| marks.has(c.2)), links);
                    }
                }
                Body::Code(lines, first) => {
                    for (i, l) in lines.iter().enumerate() {
                        line = first + i;
                        let chars: Vec<Ch> = l
                            .iter()
                            .flat_map(|(c, t)| t.chars().map(|ch| (ch, Style::new().fg(*c), 0, 0)))
                            .collect();
                        for r in wrap_code(&chars, room.saturating_sub(2)) {
                            let mut s = vec![(Style::new(), " ".to_string())];
                            s.extend(spans(&chars[r]));
                            row(s, Some((prefix_width as u16, CODE_BG)), line, marks.has(line), vec![]);
                        }
                    }
                }
                Body::Table { align, rows, headed } => {
                    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                    let natural: Vec<usize> = (0..columns)
                        .map(|c| {
                            let cells = rows.iter().filter_map(|r| r.get(c));
                            cells.flat_map(|t| t.split(|c| c.0 == '\n')).map(wide).max().unwrap_or(0).max(1)
                        })
                        .collect();
                    let words: Vec<usize> = (0..columns)
                        .map(|c| {
                            let cells = rows.iter().filter_map(|r| r.get(c));
                            cells.flat_map(|t| t.split(|c| c.0 == '\n' || c.0 == ' ')).map(wide).max().unwrap_or(0)
                        })
                        .collect();
                    let widths = column_widths(&natural, &words, room.saturating_sub(3 * columns.saturating_sub(1)));
                    let rule = |corner: &str| {
                        let line = widths.iter().map(|w| "─".repeat(*w)).collect::<Vec<_>>().join(corner);
                        vec![(Style::new().fg(RULE), line)]
                    };
                    let wrapped: Vec<Vec<Vec<Range<usize>>>> = rows
                        .iter()
                        .map(|r| r.iter().zip(&widths).map(|(t, w)| wrap(t, *w)).collect())
                        .collect();
                    // Rows that wrap need lines between them to stay readable.
                    let ruled = wrapped.iter().skip(*headed as usize).flatten().any(|c| c.len() > 1);
                    for (n, cells) in rows.iter().enumerate() {
                        line = cells.iter().flatten().next().map_or(line, |c| c.2);
                        let changed = cells.iter().flatten().any(|c| marks.has(c.2));
                        let height = wrapped[n].iter().map(Vec::len).max().unwrap_or(1);
                        for y in 0..height {
                            let (mut s, mut links, mut x): (Vec<Span>, _, _) = (vec![], vec![], prefix_width);
                            for (c, w) in widths.iter().enumerate() {
                                if c > 0 {
                                    s.push((Style::new().fg(RULE), " │ ".into()));
                                    x += 3;
                                }
                                let text: &[Ch] = match (cells.get(c), wrapped[n].get(c).and_then(|r| r.get(y))) {
                                    (Some(t), Some(r)) => &t[r.clone()],
                                    _ => &[],
                                };
                                let spare = w.saturating_sub(wide(text));
                                let before = match align.get(c) {
                                    Some(Alignment::Right) => spare,
                                    Some(Alignment::Center) => spare / 2,
                                    _ => 0,
                                };
                                s.push((Style::new(), " ".repeat(before)));
                                self.links_in(text, x + before, &mut links);
                                x += w;
                                let bold = |(st, t): Span| (if n == 0 && *headed { st.add_modifier(Modifier::BOLD) } else { st }, t);
                                s.extend(spans(text).into_iter().map(bold));
                                s.push((Style::new(), " ".repeat(spare - before)));
                            }
                            row(s, None, line, changed, links);
                        }
                        if (n == 0 && *headed) || (ruled && n + 1 < rows.len()) {
                            row(rule("─┼─"), None, line, false, vec![]);
                        }
                    }
                }
            }
        }
        out
    }
}

/// Code breaks anywhere, so its spacing survives.
fn wrap_code(text: &[Ch], max: usize) -> Vec<Range<usize>> {
    let max = max.max(1);
    let (mut rows, mut start, mut width) = (vec![], 0, 0);
    for (i, c) in text.iter().enumerate() {
        if width + char_width(c.0) > max {
            rows.push(start..i);
            (start, width) = (i, 0);
        }
        width += char_width(c.0);
    }
    rows.push(start..text.len());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn show_with(md: &str, width: usize, marks: Marks) -> Vec<Row> {
        parse(md).rows(width, &marks)
    }

    fn show(md: &str, width: usize) -> Vec<String> {
        let rows = show_with(md, width, Marks::Lines(HashSet::new()));
        rows.iter().map(|r| r.spans.iter().map(|s| s.1.as_str()).collect::<String>().trim_end().to_string()).collect()
    }

    #[test]
    fn lays_out_headings_and_wraps_prose() {
        assert_eq!(show("# Title\nOne **two** three\nfour `five`", 12), ["Title", "", "One two", "three four", "five"]);
    }

    #[test]
    fn lays_out_nested_and_task_lists() {
        let md = "Before\n\n- one two three\n  - inner\n- [x] done\n- [ ] not\n\n3. third\n4. fourth\n\nAfter";
        let want = ["Before", "", "• one two", "  three", "  • inner", "✓ done", "☐ not", "", "3. third", "4. fourth", "", "After"];
        assert_eq!(show(md, 12), want);
    }

    #[test]
    fn keeps_blank_rows_between_spaced_out_items() {
        assert_eq!(show("- one\n\n  more\n\n- two", 20), ["• one", "", "  more", "", "• two"]);
    }

    #[test]
    fn lays_out_tables_to_fit() {
        let md = "| A | Long |\n| --- | ---: |\n| x | one |\n| yy | t<br>u |";
        assert_eq!(show(md, 40), ["A  │ Long", "───┼─────", "x  │  one", "───┼─────", "yy │    t", "   │    u"]);
        for width in [12, 20, 33] {
            let rows = show("| Approach | What's stored | Verdict |\n|---|---|---|\n| `timestamptz` | UTC | Yes, because the database enforces it |", width);
            assert!(rows.iter().all(|r| r.chars().count() <= width), "{rows:#?}");
        }
    }

    #[test]
    fn leaves_out_blank_table_headers() {
        assert_eq!(show("| | |\n|---|---|\n| Date | today |\n| Who | me |", 40), ["Date │ today", "Who  │ me"]);
    }

    #[test]
    fn gives_wordy_columns_more_room() {
        assert_eq!(column_widths(&[5, 10], &[5, 10], 50), [5, 10]);
        assert_eq!(column_widths(&[20, 400, 30], &[9, 9, 19], 100), [12, 69, 19]);
        assert_eq!(column_widths(&[20, 400, 30], &[9, 9, 19], 30), [10, 10, 10]);
    }

    #[test]
    fn breaks_paths_after_a_slash() {
        assert_eq!(show("`src/pages/bookshelf/index.tsx`", 14), ["src/pages/", "bookshelf/", "index.tsx"]);
        assert_eq!(show("`/cs-feature-review`", 11), ["/cs-feature", "-review"]);
    }

    /// Set CODED_DOCS to a folder to check that every Markdown file in it lays out within the width.
    #[test]
    fn real_documents_fit() {
        let Some(dir) = std::env::var_os("CODED_DOCS") else { return };
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let text = std::fs::read_to_string(f.path()).unwrap();
            for width in [30, 60, 100, 160] {
                for r in show(&text, width) {
                    let w: usize = r.chars().map(char_width).sum();
                    assert!(w <= width, "{:?} at {width}: {w} {r}", f.file_name());
                }
            }
        }
    }

    #[test]
    fn lays_out_quotes_code_and_front_matter() {
        assert_eq!(show("> a\n>\n> b\n\n```cs\nint x;\n\n  y();\n```", 20), ["┃ a", "┃", "┃ b", "", " int x;", "", "   y();"]);
        assert_eq!(show("---\nname: x\n---\n\n# T", 20), [" name: x", "", "T"]);
    }

    #[test]
    fn hides_html_but_keeps_its_words() {
        assert_eq!(show("<!-- note -->\n\n<details><summary>More</summary>\n\nHi\n\n</details>", 20), ["More", "", "Hi"]);
    }

    #[test]
    fn knows_where_links_are_and_go() {
        let md = "## Still to decide?\n\n- see [the plan](plan.md#goal) now\n\n| a | b |\n|---|---|\n| x | [y](z.md) |";
        let rows = show_with(md, 40, Marks::Lines(HashSet::new()));
        let links: Vec<_> = rows.iter().flat_map(|r| r.links.clone()).collect();
        assert_eq!(links, [(6..14, "plan.md#goal".into()), (4..5, "z.md".into())]);
        assert_eq!(parse(md).heading("#still-to-decide"), Some(1));
    }

    #[test]
    fn marks_changed_lines() {
        let md = "one\n\ntwo\n\n```\nthree\nfour\n```\n\n| a |\n|---|\n| b |";
        let rows = show_with(md, 20, Marks::Lines([3, 7, 12].into()));
        let marked: Vec<String> = rows.iter().filter(|r| r.changed).map(|r| r.spans.iter().map(|s| s.1.trim()).collect()).collect();
        assert_eq!(marked, ["two", "four", "b"]);
    }

    #[test]
    fn never_drops_text_or_panics() {
        for md in ["", "-", "- \n- x", "| |\n|-|", "> - > x", "日本語のとても長い文章です", "[a](b) ![c](d)", "1. ```\n   x\n   ```"] {
            for width in [1, 11, 80] {
                show(md, width);
            }
        }
        assert_eq!(show("日本語のとても", 10), ["日本語のと", "ても"]);
    }
}
