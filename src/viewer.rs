//! Loads one file with syntax colours and marks for changed lines.
use crate::diff::{self, FileDiff};
use crate::markdown::{self, Document};
use crate::repo;
use ratatui::style::Color;
use std::collections::HashSet;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;
use std::time::SystemTime;
use syntect::highlighting::{
    Color as Rgb, HighlightState, Highlighter, HighlightIterator, ScopeSelectors, StyleModifier, Theme, ThemeItem, ThemeSettings,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

const MAX_BYTES: u64 = 8 << 20;
/// Colouring a bigger file would take too long to be worth it.
const MAX_COLOURED_BYTES: usize = 1 << 20;

pub type Line = Vec<(Color, String)>;

pub struct Doc {
    pub lines: Vec<Line>,
    /// Markdown files only.
    pub preview: Option<Document>,
    /// The whole file with its changes in place, if it has any.
    pub diff: Option<FileDiff>,
    pub marks: Marks,
    pub modified: Option<SystemTime>,
    /// Shown instead of the text.
    pub message: Option<String>,
}

pub enum Marks {
    All,
    Lines(HashSet<usize>),
}

impl Marks {
    pub fn has(&self, line: usize) -> bool {
        match self {
            Marks::All => true,
            Marks::Lines(l) => l.contains(&line),
        }
    }
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Loads the file and calls `show` once with plain text, then again with colours and marks.
pub fn load(path: &Path, worktree: &Path, mut show: impl FnMut(Doc)) {
    let modified = modified(path);
    let doc = |lines, preview, marks, message| Doc { lines, preview, diff: None, marks, modified, message };
    let none = || Marks::Lines(HashSet::new());
    let text = match read(path) {
        Ok(t) => t,
        Err(m) => return show(doc(vec![], None, none(), Some(m))),
    };
    let plain: Vec<Line> = text.lines().map(|l| vec![(TEXT, clean(l))]).collect();
    let small = text.len() <= MAX_COLOURED_BYTES;
    let preview = || (small && is_markdown(path)).then(|| markdown::parse(&text));
    show(doc(plain.clone(), preview(), none(), None));
    let marks = if path.starts_with(worktree) {
        repo::changed_lines(worktree, path).map_or(Marks::All, Marks::Lines)
    } else {
        none()
    };
    let lines = if small { colour(path, &text) } else { plain };
    let diff = diff::one(worktree, path);
    show(Doc { diff, ..doc(lines, preview(), marks, None) });
}

fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

pub fn read(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|_| "This file no longer exists.".to_string())?;
    if meta.len() > MAX_BYTES {
        return Err(format!("This file is {} MB, too big to show here.", meta.len() >> 20));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Can't read this file: {e}"))?;
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Err("This isn't a text file.".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

/// Tabs become spaces and control characters go, so a file can't move the cursor about.
pub fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        match c {
            '\t' => (0..4 - out.chars().count() % 4).for_each(|_| out.push(' ')),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

pub const TEXT: Color = Color::Rgb(0xd8, 0xdb, 0xe2);

fn syntaxes() -> &'static SyntaxSet {
    static S: OnceLock<SyntaxSet> = OnceLock::new();
    S.get_or_init(two_face::syntax::extra_newlines)
}

fn theme() -> &'static Theme {
    static T: OnceLock<Theme> = OnceLock::new();
    T.get_or_init(|| {
        let rgb = |h: u32| Rgb { r: (h >> 16) as u8, g: (h >> 8) as u8, b: h as u8, a: 255 };
        let rules = [
            ("comment, punctuation.definition.comment", 0x9aa1ae),
            ("string, punctuation.definition.string", 0xe5c07b),
            ("constant.numeric, constant.language, constant.character", 0xe8a87c),
            ("keyword, storage, storage.type.keyword, variable.language", 0xc9a6f5),
            ("keyword.operator, keyword.operator.assignment", 0xd8dbe2),
            ("entity.name.type, entity.name.class, entity.other.inherited-class, support.class, support.type", 0x7fd1c1),
            ("entity.name.function, support.function, variable.function", 0x8ab8ff),
            ("entity.name.tag, support.type.property-name, meta.mapping.key string", 0x8ab8ff),
            ("entity.other.attribute-name", 0x7fd1c1),
            ("markup.heading, entity.name.section, punctuation.definition.heading", 0x8ab8ff),
            ("markup.raw, markup.inline.raw", 0xe5c07b),
            ("markup.underline.link", 0x7fd1c1),
        ];
        Theme {
            settings: ThemeSettings { foreground: Some(rgb(0xd8dbe2)), ..Default::default() },
            scopes: rules
                .iter()
                .filter_map(|(scope, c)| {
                    Some(ThemeItem {
                        scope: ScopeSelectors::from_str(scope).ok()?,
                        style: StyleModifier { foreground: Some(rgb(*c)), background: None, font_style: None },
                    })
                })
                .collect(),
            ..Default::default()
        }
    })
}

fn syntax_for(path: &Path, text: &str) -> Option<&'static SyntaxReference> {
    let name = path.file_name()?.to_str()?;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or(name).to_lowercase();
    let s = syntaxes();
    s.find_syntax_by_extension(name).or_else(|| by_extension(&ext)).or_else(|| s.find_syntax_by_first_line(text))
}

fn by_extension(ext: &str) -> Option<&'static SyntaxReference> {
    let ext = match ext {
        "csproj" | "props" | "targets" | "slnx" | "config" | "resx" | "nuspec" => "xml",
        "razor" | "cshtml" => "html",
        "jsonc" | "jsonl" | "json5" | "webmanifest" => "json",
        "mts" | "cts" => "ts",
        "mjs" | "cjs" | "jsx" => "js",
        "zsh" | "command" => "sh",
        e => e,
    };
    syntaxes().find_syntax_by_extension(ext)
}

/// Colours a code block by the language named on its fence, such as "csharp" or "ts".
pub fn colour_code(language: &str, text: &str) -> Vec<Line> {
    let language = language.to_lowercase();
    let syntax = match language.as_str() {
        "" => None,
        "csharp" => by_extension("cs"),
        l => by_extension(l).or_else(|| syntaxes().find_syntax_by_token(l)),
    };
    colour_as(syntax, text)
}

pub fn colour(path: &Path, text: &str) -> Vec<Line> {
    colour_as(syntax_for(path, text), text)
}

fn colour_as(syntax: Option<&SyntaxReference>, text: &str) -> Vec<Line> {
    let Some(syntax) = syntax else {
        return text.lines().map(|l| vec![(TEXT, clean(l))]).collect();
    };
    let highlighter = Highlighter::new(theme());
    let mut parse = ParseState::new(syntax);
    let mut state = HighlightState::new(&highlighter, ScopeStack::new());
    text.lines()
        .map(|l| {
            let l = clean(l) + "\n";
            let Ok(ops) = parse.parse_line(&l, syntaxes()) else { return vec![(TEXT, l.trim_end().into())] };
            HighlightIterator::new(&mut state, &ops, &l, &highlighter)
                .map(|(s, t)| (Color::Rgb(s.foreground.r, s.foreground.g, s.foreground.b), t.trim_end_matches('\n').to_string()))
                .filter(|(_, t)| !t.is_empty())
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_without_changing_the_text() {
        for (name, text) in [
            ("a.cs", "public class A {\n\tstring x = \"hi\"; // note\n}"),
            ("a.tsx", "const a = <div className=\"x\">hi</div>;"),
            ("a.csproj", "<Project Sdk=\"x\" />"),
            ("a.md", "# Title\n\n- `code`"),
            ("a.yml", "steps:\n  - script: echo"),
        ] {
            let lines = colour(Path::new(name), text);
            let joined: Vec<String> = lines.iter().map(|l| l.iter().map(|(_, t)| t.as_str()).collect()).collect();
            assert_eq!(joined, text.lines().map(clean).collect::<Vec<_>>());
            assert!(lines.iter().flatten().any(|(c, _)| *c != TEXT), "{name} has no colours");
        }
    }

    #[test]
    fn strips_control_characters_and_expands_tabs() {
        assert_eq!(clean("a\tb\x1b[31mc"), "a   b[31mc");
    }
}
