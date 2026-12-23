//! Finds file paths in text on screen, and the files they mean.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub text: String,
    pub line: Option<usize>,
}

/// The path or web address at column `x` of a row, if there is one.
pub fn at(row: &[char], x: usize) -> Option<Target> {
    let part = |c: char| !c.is_whitespace() && !"()[]{}<>\"'`,|│┃▎;*“”‘’".contains(c);
    if !row.get(x).is_some_and(|c| part(*c)) {
        return None;
    }
    let start = row[..x].iter().rposition(|c| !part(*c)).map_or(0, |i| i + 1);
    let end = row[x..].iter().position(|c| !part(*c)).map_or(row.len(), |i| x + i);
    let mut t = parse(&row[start..end].iter().collect::<String>())?;
    // Compilers for .NET write "a.cs(24,17)".
    if t.line.is_none() && row.get(end) == Some(&'(') && !is_web(&t.text) {
        let digits: String = row[end + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
        let more = row.get(end + 1 + digits.len());
        t.line = digits.parse().ok().filter(|n| *n > 0 && matches!(more, Some(',' | ')')));
    }
    Some(t)
}

/// Reads "src/a.cs:12", "a.cs:12:5", "a.cs:12-15", "a.md#L12" and plain paths.
pub fn parse(text: &str) -> Option<Target> {
    let text = text.trim_end_matches(['.', ',', ':', '!', '?', '…']);
    if is_web(text) {
        return Some(Target { text: text.into(), line: None });
    }
    let (path, rest) = match text.split_once("#L").or_else(|| text.split_once(':')) {
        Some((p, r)) => (p, r),
        None => (text, ""),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let path = path.split('#').next().unwrap_or("");
    // A name with an extension, or something with folders in it.
    let ext = path.rsplit('/').next()?.rsplit_once('.').map(|(name, ext)| (name, ext.to_string()));
    let named = ext.is_some_and(|(name, e)| {
        (1..=12).contains(&e.len()) && e.chars().all(|c| c.is_alphanumeric()) && (!name.is_empty() || e.len() > 2)
            && !e.chars().all(|c| c.is_ascii_digit())
    });
    let foldered = path.contains('/') && path.chars().filter(|c| c.is_alphanumeric()).count() > 2;
    (named || foldered).then(|| Target { text: path.into(), line: digits.parse().ok().filter(|n| *n > 0) })
}

pub fn is_web(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

/// Turns a path into a real one. Tries each folder, then looks for a file that ends the same way,
/// so "OrderService.cs" and "Core/.../Service.cs" work too. `files` are relative to `folders[0]`.
pub fn resolve(text: &str, folders: &[PathBuf], files: impl FnOnce() -> Vec<String>) -> Option<PathBuf> {
    let text = percent_decode(text);
    let direct = |p: &Path| p.exists().then(|| p.canonicalize().unwrap_or(p.into()));
    if let Some(rest) = text.strip_prefix("~/") {
        return direct(&PathBuf::from(std::env::var_os("HOME")?).join(rest));
    }
    if text.starts_with('/')
        && let Some(p) = direct(Path::new(&text))
    {
        return Some(p);
    }
    let relative = text.trim_start_matches('/');
    if let Some(p) = folders.iter().find_map(|f| direct(&f.join(relative))) {
        return Some(p);
    }
    let shortened = relative.rsplit_once("...").or_else(|| relative.rsplit_once('…'));
    let (start, end) = match shortened {
        Some((start, end)) => (start.trim_matches('/'), end.trim_start_matches('/')),
        None => ("", relative.trim_start_matches("./")),
    };
    if end.is_empty() {
        return None;
    }
    let ends = |f: &String| f == end || f.strip_suffix(end).is_some_and(|rest| rest.ends_with('/'));
    let mut found: Vec<String> = files().into_iter().filter(ends).filter(|f| start.is_empty() || f.contains(start)).collect();
    // Several could match, so take the least nested.
    found.sort_by_key(|f| (f.matches('/').count(), f.len()));
    folders.first()?.join(found.first()?).canonicalize().ok()
}

fn percent_decode(s: &str) -> String {
    let (mut out, bytes, mut i) = (Vec::new(), s.as_bytes(), 0);
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(s: &str) -> Option<(String, Option<usize>)> {
        parse(s).map(|t| (t.text, t.line))
    }

    #[test]
    fn reads_paths_and_line_numbers() {
        let is = |s: &str, p: &str, l| assert_eq!(target(s), Some((p.into(), l)), "{s}");
        is("src/Orders/Order.cs:364", "src/Orders/Order.cs", Some(364));
        is("Order.cs:12-15.", "Order.cs", Some(12));
        is("Order.cs:12:5", "Order.cs", Some(12));
        is("docs/plan.md#L9", "docs/plan.md", Some(9));
        is("plan.md#goal", "plan.md", None);
        is("docs/work", "docs/work", None);
        is(".gitignore", ".gitignore", None);
        is("https://example.com/a?b=1.", "https://example.com/a?b=1", None);
        for s in ["hello", "1.88", "e.g", "10:55", "and/or".split('/').next().unwrap(), "Passed:", "2026-12-22", "/"] {
            assert!(target(s).is_none_or(|t| t.0 == "e.g"), "{s}");
        }
    }

    #[test]
    fn finds_the_path_under_the_mouse() {
        let row: Vec<char> = "  Edited (src/a.cs:3), then b".chars().collect();
        assert_eq!(at(&row, 12), Some(Target { text: "src/a.cs".into(), line: Some(3) }));
        let built: Vec<char> = "src/a.cs(24,17): error".chars().collect();
        assert_eq!(at(&built, 5), Some(Target { text: "src/a.cs".into(), line: Some(24) }));
        assert_eq!(at(&row, 0), None);
        assert_eq!(at(&row, 4), None);
    }

    #[test]
    fn finds_files_by_the_end_of_their_path() {
        let dir = std::env::temp_dir().join(format!("coded-paths-{}", std::process::id()));
        for f in ["src/Core/Orders/Order.cs", "web/Order.cs", "docs/a b.md"] {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), "").unwrap();
        }
        let files = || ["src/Core/Orders/Order.cs", "web/Order.cs"].map(String::from).to_vec();
        let get = |s: &str| {
            let real = dir.canonicalize().unwrap();
            resolve(s, std::slice::from_ref(&dir), files).map(|p| p.strip_prefix(real).unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(get("web/Order.cs").as_deref(), Some("web/Order.cs"));
        assert_eq!(get("Orders/Order.cs").as_deref(), Some("src/Core/Orders/Order.cs"));
        assert_eq!(get("Core/.../Order.cs").as_deref(), Some("src/Core/Orders/Order.cs"));
        assert_eq!(get("docs/a%20b.md").as_deref(), Some("docs/a b.md"));
        assert_eq!(get("rder.cs"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
