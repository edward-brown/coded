//! Searches what was said in every session, from Claude Code's transcripts.
use crate::sessions::{parse_time, what_you_said};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub you: bool,
    pub at: i64,
    pub text: String,
}

/// The best match in one session.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub session: String,
    pub at: i64,
    pub you: bool,
    /// The words around the match, on one line.
    pub snippet: String,
    /// How many messages match.
    pub count: usize,
    /// The match with a message either side.
    pub around: Vec<Message>,
}

#[derive(Default)]
struct Chat {
    read: u64,
    messages: Vec<Message>,
}

/// Every message, kept so that only what's new is read again.
#[derive(Default)]
pub struct Library {
    chats: HashMap<PathBuf, Chat>,
}

/// Longer messages are cut here. It's nearly always something pasted in.
const LONGEST: usize = 20_000;

impl Chat {
    fn read_new(&mut self, path: &Path) -> std::io::Result<()> {
        let len = std::fs::metadata(path)?.len();
        if len < self.read {
            *self = Self::default();
        }
        if len == self.read {
            return Ok(());
        }
        let mut r = BufReader::with_capacity(1 << 16, File::open(path)?);
        r.seek(SeekFrom::Start(self.read))?;
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = r.read_until(b'\n', &mut buf)?;
            // Still being written.
            if n == 0 || buf.last() != Some(&b'\n') {
                return Ok(());
            }
            self.read += n as u64;
            let line = String::from_utf8_lossy(&buf);
            // Most lines are tool results, which can be huge.
            if line.contains("\"human\"") || line.contains("\"type\":\"text\"") {
                self.messages.extend(message(&line));
            }
        }
    }
}

fn message(line: &str) -> Option<Message> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v["isSidechain"] == true {
        return None;
    }
    let content = &v["message"]["content"];
    let you = match v["type"].as_str()? {
        "user" if v["origin"]["kind"] == "human" => true,
        "assistant" => false,
        _ => return None,
    };
    let text = if you {
        what_you_said(content, usize::MAX)
    } else {
        content.as_array()?.iter().filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")
    };
    let text: String = text.replace("**", "").replace('`', "").trim().chars().take(LONGEST).collect();
    (!text.is_empty()).then(|| Message { you, at: v["timestamp"].as_str().and_then(parse_time).unwrap_or(0), text })
}

/// Lower case, letter for letter, so places in one are places in the other.
fn lower(text: &str) -> Vec<char> {
    text.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

fn find(text: &[char], what: &[char]) -> Option<usize> {
    text.windows(what.len().max(1)).position(|w| w == what)
}

impl Library {
    pub fn update(&mut self, files: &[PathBuf]) {
        self.chats.retain(|p, _| files.contains(p));
        for f in files {
            let _ = self.chats.entry(f.clone()).or_default().read_new(f);
        }
    }

    /// Sessions where one message has every word. Those with the words together come first, then the newest.
    pub fn search(&self, query: &str, most: usize) -> Vec<Hit> {
        let phrase = lower(query.trim());
        let words: Vec<Vec<char>> = query.split_whitespace().map(lower).collect();
        if words.is_empty() {
            return vec![];
        }
        let mut hits: Vec<(bool, Hit)> = Vec::new();
        for (path, chat) in &self.chats {
            let mut best: Option<(bool, usize, usize)> = None;
            let mut count = 0;
            for (i, m) in chat.messages.iter().enumerate() {
                let text = lower(&m.text);
                let whole = find(&text, &phrase);
                let Some(at) = whole.or_else(|| words.iter().map(|w| find(&text, w)).collect::<Option<Vec<_>>>()?.into_iter().min()) else { continue };
                count += 1;
                // The newest of the best.
                if best.is_none_or(|(b, ..)| whole.is_some() || !b) {
                    best = Some((whole.is_some(), i, at));
                }
            }
            let (Some((whole, i, at)), Some(id)) = (best, path.file_stem()) else { continue };
            let m = &chat.messages[i];
            let hit = Hit {
                session: id.to_string_lossy().into_owned(),
                at: m.at,
                you: m.you,
                snippet: snippet(&m.text, at),
                count,
                around: chat.messages[i.saturating_sub(1)..(i + 2).min(chat.messages.len())].to_vec(),
            };
            hits.push((whole, hit));
        }
        hits.sort_by_key(|(whole, h)| std::cmp::Reverse((*whole, h.at)));
        hits.into_iter().take(most).map(|(_, h)| h).collect()
    }
}

/// The words around a place in a message.
fn snippet(text: &str, at: usize) -> String {
    const BEFORE: usize = 30;
    let chars: Vec<char> = text.chars().collect();
    let mut from = at.saturating_sub(BEFORE);
    // Start on a whole word.
    while from > 0 && from < at && !chars[from - 1].is_whitespace() {
        from += 1;
    }
    let cut: String = chars[from..(from + 240).min(chars.len())].iter().collect();
    let line = cut.split_whitespace().collect::<Vec<_>>().join(" ");
    if from > 0 { format!("…{line}") } else { line }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_was_said() {
        let dir = std::env::temp_dir().join(format!("coded-chats-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let you = |t: &str, h: u32| serde_json::json!({"type": "user", "origin": {"kind": "human"}, "timestamp": format!("2026-12-0{h}T10:00:00.000Z"), "message": {"content": t}}).to_string() + "\n";
        let claude = |t: &str, h: u32| serde_json::json!({"type": "assistant", "timestamp": format!("2026-12-0{h}T10:00:01.000Z"), "message": {"content": [{"type": "text", "text": t}]}}).to_string() + "\n";
        let result = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"keep the cache"},{"type":"text","text":"keep the cache"}]}}"#.to_string() + "\n";
        let (a, b, c) = (dir.join("a.jsonl"), dir.join("b.jsonl"), dir.join("c.jsonl"));
        std::fs::write(&a, you("On disk or in memory?", 1) + &claude("Memory.\nThere are 900, so I'd KEEP the cache in memory", 1) + &you("Agreed", 1) + &result).unwrap();
        std::fs::write(&b, you("The cache is one we should keep", 3)).unwrap();
        std::fs::write(&c, you("Something else", 4) + "{\"half").unwrap();
        let mut l = Library::default();
        l.update(&[a.clone(), b.clone(), c.clone()]);
        let hits = l.search(" keep the cache ", 10);
        // Together beats newer.
        assert_eq!(hits.iter().map(|h| (h.session.as_str(), h.you, h.count)).collect::<Vec<_>>(), [("a", false, 1), ("b", true, 1)]);
        assert_eq!(hits[0].snippet, "Memory. There are 900, so I'd KEEP the cache in memory");
        assert_eq!(hits[0].around.iter().map(|m| m.text.as_str()).collect::<Vec<_>>()[2], "Agreed");
        assert!(l.search("cache nowhere", 10).is_empty() && l.search("  ", 10).is_empty());
        // Only what's new is read, and a half-written line is left for next time.
        std::fs::write(&c, you("Something else", 4) + &you("Keep the cache İ", 5)).unwrap();
        l.update(&[a, b, c.clone()]);
        assert_eq!(l.search("keep the cache", 1)[0].session, "c");
        assert_eq!(l.chats[&c].messages.len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cuts_out_the_words_around_it() {
        let text = format!("{} needle {}", "hay ".repeat(20), "straw ".repeat(80));
        let at = text.find("needle").unwrap();
        let s = snippet(&text, at);
        assert!(s.starts_with("…hay ") && s.contains("needle straw") && s.chars().count() < 260);
    }
}
