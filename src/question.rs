//! Spots when a message from Claude ends by asking you something.

/// The question at the end of a message, on one line. Choices listed after it don't count as the end.
pub fn asked(text: &str) -> Option<String> {
    let mut fenced = false;
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| {
            let fence = l.starts_with("```");
            fenced ^= fence;
            !fence && !fenced && !l.is_empty()
        })
        .collect();
    let line = lines.iter().rev().take(12).find(|l| !is_choice(l) || ends_with_question(l))?;
    if !ends_with_question(line) {
        return None;
    }
    let line = plain(line);
    // Its last sentence.
    let start = line.char_indices().zip(line.chars().skip(1)).filter(|((i, c), next)| ".!?:".contains(*c) && next.is_whitespace() && i + 2 < line.len()).last().map_or(0, |((i, _), _)| i + 1);
    let said = line[start..].trim().trim_start_matches(is_bullet).trim();
    (said.chars().any(char::is_alphanumeric)).then(|| said.to_string())
}

fn is_bullet(c: char) -> bool {
    "-*•#> ".contains(c)
}

/// "1. Yes", "- Yes", "b) Yes" or a row of a table.
fn is_choice(line: &str) -> bool {
    let number = line.split_once(['.', ')']).is_some_and(|(n, rest)| (n.len() <= 2) && !n.is_empty() && n.chars().all(char::is_alphanumeric) && rest.starts_with(' '));
    number || line.starts_with(['-', '•', '|']) || line.starts_with("* ")
}

fn ends_with_question(line: &str) -> bool {
    line.trim_end_matches(['*', '_', '`', ')', '"', ' ']).ends_with('?')
}

fn plain(line: &str) -> String {
    line.replace("**", "").replace('`', "").trim_end_matches(['*', '_']).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_question_at_the_end() {
        let is = |t: &str, want: &str| assert_eq!(asked(t).as_deref(), Some(want), "{t}");
        is("Phase 2 is done.\n\n**Shall I start phase 3?**", "Shall I start phase 3?");
        is("```\nChecks: ok\nNext:       Phase 3, refunds. Continue?\n```\nAll done. Continue?", "Continue?");
        is("Next: Phase 3, refunds. Continue?", "Continue?");
        is("Which would you like?\n\n1. Keep the cache\n2. Drop it", "Which would you like?");
        is("Two things:\n- Is `a.cs` right?\n- Do we need v1.2 too?", "Do we need v1.2 too?");
        is("It works (want to see it?)", "It works (want to see it?)");
    }

    #[test]
    fn leaves_statements_alone() {
        for t in ["Done.", "", "Is it right? Yes, it is.", "What changed?\n\nThe cache is gone.", "```\nwhy?\n```", "Why did it fail?\n\n- The key was wrong\n\nI've fixed it.", "- one\n- two", "?"] {
            assert_eq!(asked(t), None, "{t}");
        }
    }
}
