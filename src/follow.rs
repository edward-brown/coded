//! Finds commented lines again after the file has changed, and says whether they've changed too.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Change {
    #[default]
    No,
    /// The lines are the same, but something beside them isn't.
    Near,
    Yes,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Where the lines are now. If they've gone, the line above them.
    pub from: usize,
    pub to: usize,
    pub change: Change,
    pub old: Vec<String>,
    pub new: Vec<String>,
}

/// How many lines away counts as beside.
const NEAR: usize = 3;
/// Past this many comparisons, the middle of a file counts as rewritten.
const MOST: usize = 4_000_000;

/// Where each old line is among the new ones, as far as they match up.
fn line_up(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let mut at = vec![None; old.len()];
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    for (i, a) in at.iter_mut().enumerate() {
        if i < start {
            *a = Some(i);
        } else if i >= old.len() - end {
            *a = Some(new.len() - (old.len() - i));
        }
    }
    let (a, b) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    if a.is_empty() || b.is_empty() || a.len() * b.len() > MOST {
        return at;
    }
    // The longest run of lines in both, found from the end so it can be read from the start.
    let wide = b.len() + 1;
    let mut best = vec![0u32; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i * wide + j] = if a[i] == b[j] { best[(i + 1) * wide + j + 1] + 1 } else { best[(i + 1) * wide + j].max(best[i * wide + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            at[start + i] = Some(start + j);
            (i, j) = (i + 1, j + 1);
        } else if best[(i + 1) * wide + j] >= best[i * wide + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    at
}

/// Follows lines `from` to `to`, counted from 1, out of `was` and into `now`.
pub fn follow(was: &str, from: usize, to: usize, now: &str) -> Found {
    let old: Vec<&str> = was.lines().map(str::trim_end).collect();
    let new: Vec<&str> = now.lines().map(str::trim_end).collect();
    let (first, last) = (from.max(1) - 1, to.min(old.len()));
    if first >= last {
        return Found { from, to, ..Found::default() };
    }
    let at = line_up(&old, &new);
    let kept: std::collections::HashSet<usize> = at.iter().flatten().copied().collect();
    let gone = |r: std::ops::Range<usize>| r.filter(|i| at[*i].is_none()).map(|i| old[i].to_string()).collect::<Vec<_>>();
    let came = |r: std::ops::Range<usize>| r.filter(|j| !kept.contains(j)).map(|j| new[j].to_string()).collect::<Vec<_>>();
    // What's between the nearest lines on each side that are still there.
    let top = (0..first).rev().find_map(|i| at[i]).map_or(0, |j| j + 1);
    let bottom = (last..old.len()).find_map(|i| at[i]).unwrap_or(new.len()).max(top);
    let whole = (first..last).all(|i| at[i].is_some_and(|j| j == at[first].unwrap_or(0) + i - first));
    if let (true, Some(start)) = (whole, at[first]) {
        let end = start + last - first;
        let (old_near, new_near) = (gone(first.saturating_sub(NEAR)..(last + NEAR).min(old.len())), came(start.saturating_sub(NEAR)..(end + NEAR).min(new.len())));
        let change = if old_near.is_empty() && new_near.is_empty() { Change::No } else { Change::Near };
        return Found { from: start + 1, to: end, change, old: old_near, new: new_near };
    }
    let (from, to) = if bottom > top { (top + 1, bottom) } else { (top.max(1), top.max(1)) };
    Found { from, to, change: Change::Yes, old: gone(first..last), new: came(top..bottom) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAS: &str = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\n";

    fn at(now: &str) -> (usize, usize, Change) {
        let f = follow(WAS, 5, 6, now);
        (f.from, f.to, f.change)
    }

    #[test]
    fn follows_lines_as_the_file_moves() {
        assert_eq!(at(WAS), (5, 6, Change::No));
        assert_eq!(at("x\ny\na\nb\nc\nd\ne\nf\ng\nh\ni\nj\n"), (7, 8, Change::No));
        // Far enough away not to matter.
        assert_eq!(at("X\nb\nc\nd\ne\nf\ng\nh\ni\nJ\n"), (5, 6, Change::No));
        // A line added right after is often the answer.
        let f = follow(WAS, 5, 6, "a\nb\nc\nd\ne\nf\nnew\ng\nh\ni\nj\n");
        assert_eq!((f.from, f.to, f.change, f.new), (5, 6, Change::Near, vec!["new".to_string()]));
    }

    #[test]
    fn says_what_the_lines_became() {
        let f = follow(WAS, 5, 6, "0\na\nb\nc\nd\nE\nand\nf\ng\nh\ni\nj\n");
        assert_eq!((f.from, f.to, f.change), (6, 8, Change::Yes));
        assert_eq!((f.old, f.new), (vec!["e".to_string()], vec!["E".to_string(), "and".to_string()]));
        // Something pushed between them.
        assert_eq!(at("a\nb\nc\nd\ne\nx\nf\ng\nh\ni\nj\n"), (5, 7, Change::Yes));
        // Taken out, or everything gone.
        assert_eq!(at("a\nb\nc\nd\ng\nh\ni\nj\n"), (4, 4, Change::Yes));
        assert_eq!(at(""), (1, 1, Change::Yes));
        assert_eq!(follow("", 3, 4, "a"), Found { from: 3, to: 4, ..Found::default() });
    }
}
