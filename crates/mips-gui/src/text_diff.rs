//! Changed-line hunks between two versions of the source (WA §2.1).
//!
//! Stub → WA-MODEL: the common prefix and suffix are trimmed and the rest is
//! one hunk (WA-MODEL adds the Myers diff of the middle).

use std::ops::Range;

/// Consecutive changed lines: `old` lines replaced by `new` lines (0-based line indices).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<u32>,
    pub new: Range<u32>,
}

/// The changed-line hunks from `old` to `new`.
pub fn line_hunks(old: &str, new: &str) -> Vec<Hunk> {
    // stub → WA-MODEL
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (old_end, new_end) = (a.len() - suffix, b.len() - suffix);
    if prefix == old_end && prefix == new_end {
        return Vec::new();
    }
    let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
    vec![Hunk { old: n(prefix)..n(old_end), new: n(prefix)..n(new_end) }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_texts_have_no_hunks() {
        assert!(line_hunks("a\nb\n", "a\nb\n").is_empty());
        assert_eq!(line_hunks("a\nb\nc\n", "a\nx\nc\n"), vec![Hunk { old: 1..2, new: 1..2 }]);
    }
}
