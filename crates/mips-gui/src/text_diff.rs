//! Changed-line hunks between two versions of the source (WA §2.1).
//!
//! The common prefix and suffix are trimmed first; the lines in between are
//! compared with Myers' O((N+M)·D) difference algorithm. When the two middles
//! differ by more than [`MAX_EDITS`] line insertions and deletions, the whole
//! middle is reported as one hunk instead. Line endings are normalised, so
//! `\r\n` and `\n` text compare equal, and a missing final newline is no change.

use std::collections::HashMap;
use std::ops::Range;

/// Most line insertions plus deletions the diff looks for before it reports
/// the whole changed middle as one hunk.
pub const MAX_EDITS: usize = 2_000;

/// Consecutive changed lines: `old` lines replaced by `new` lines (0-based line indices).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old: Range<u32>,
    pub new: Range<u32>,
}

/// The changed-line hunks from `old` to `new`, in order.
pub fn line_hunks(old: &str, new: &str) -> Vec<Hunk> {
    let a = split_lines(old);
    let b = split_lines(new);
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a_mid, b_mid) = (&a[prefix..a.len() - suffix], &b[prefix..b.len() - suffix]);
    if a_mid.is_empty() && b_mid.is_empty() {
        return Vec::new();
    }
    let whole = || vec![hunk(prefix..prefix + a_mid.len(), prefix..prefix + b_mid.len())];
    if a_mid.is_empty() || b_mid.is_empty() {
        return whole();
    }
    // Compare line numbers instead of strings.
    let mut ids: HashMap<&str, u32> = HashMap::new();
    let xs = intern(&mut ids, a_mid);
    let ys = intern(&mut ids, b_mid);
    let Some(matches) = myers(&xs, &ys, MAX_EDITS) else { return whole() };
    // The gaps between matched lines are the hunks.
    let mut hunks = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (mi, mj) in matches.into_iter().chain(std::iter::once((xs.len(), ys.len()))) {
        if mi > i || mj > j {
            hunks.push(hunk(prefix + i..prefix + mi, prefix + j..prefix + mj));
        }
        (i, j) = (mi + 1, mj + 1);
    }
    hunks
}

/// A number per distinct line (equal lines get equal numbers).
fn intern<'s>(ids: &mut HashMap<&'s str, u32>, lines: &[&'s str]) -> Vec<u32> {
    lines
        .iter()
        .map(|&s| {
            let next = ids.len() as u32;
            *ids.entry(s).or_insert(next)
        })
        .collect()
}

fn hunk(old: Range<usize>, new: Range<usize>) -> Hunk {
    let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
    Hunk { old: n(old.start)..n(old.end), new: n(new.start)..n(new.end) }
}

/// The lines of `text` without their `\n` / `\r\n` (a final newline ends the
/// last line instead of starting an empty one).
fn split_lines(text: &str) -> Vec<&str> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    if body.is_empty() && text.len() <= 1 {
        return if text.is_empty() { Vec::new() } else { vec![""] };
    }
    body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}

/// The matched (equal) line pairs `(i, j)` of a shortest edit script from
/// `a` to `b`, in order; `None` when it needs more than `max_d` edits.
fn myers(a: &[u32], b: &[u32], max_d: usize) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let limit = max_d.min(a.len() + b.len()) as isize;
    let off = limit + 1;
    // v[k + off] = furthest x reached on diagonal k.
    let mut v = vec![0isize; (2 * limit + 3) as usize];
    // For each d, the slice of v for k in -(d+1)..=(d+1) as it was before step d.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    for d in 0..=limit {
        trace.push(v[(off - d - 1) as usize..=(off + d + 1) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let at = |k: isize| v[(k + off) as usize];
            let mut x = if k == -d || (k != d && at(k - 1) < at(k + 1)) { at(k + 1) } else { at(k - 1) + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[(k + off) as usize] = x;
            if x >= n && y >= m {
                return Some(backtrack(&trace, n, m, d));
            }
            k += 2;
        }
    }
    None
}

/// Walk the trace back from (n, m) and collect the diagonal (matching) steps.
fn backtrack(trace: &[Vec<isize>], n: isize, m: isize, d_end: isize) -> Vec<(usize, usize)> {
    let mut matches = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=d_end).rev() {
        let v = &trace[d as usize];
        let at = |k: isize| v[(k + d + 1) as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) { k + 1 } else { k - 1 };
        let prev_x = at(prev_k);
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y && x > 0 && y > 0 {
            x -= 1;
            y -= 1;
            matches.push((x as usize, y as usize));
        }
        if d > 0 {
            (x, y) = (prev_x, prev_y);
        }
    }
    matches.reverse();
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(n: usize) -> String {
        (0..n).map(|i| format!("line {i}\n")).collect()
    }

    #[test]
    fn equal_texts_have_no_hunks() {
        assert!(line_hunks("a\nb\n", "a\nb\n").is_empty());
        assert!(line_hunks("", "").is_empty());
        assert!(line_hunks("a\nb", "a\nb\n").is_empty(), "a missing final newline is no change");
        assert_eq!(line_hunks("a\nb\nc\n", "a\nx\nc\n"), vec![Hunk { old: 1..2, new: 1..2 }]);
    }

    #[test]
    fn one_hunk_per_run_of_changed_lines() {
        // Insertion, deletion and replacement.
        assert_eq!(line_hunks("a\nc\n", "a\nb\nc\n"), vec![Hunk { old: 1..1, new: 1..2 }]);
        assert_eq!(line_hunks("a\nb\nc\n", "a\nc\n"), vec![Hunk { old: 1..2, new: 1..1 }]);
        assert_eq!(line_hunks("", "a\n"), vec![Hunk { old: 0..0, new: 0..1 }]);
        assert_eq!(line_hunks("a\nb\n", "x\ny\nz\n"), vec![Hunk { old: 0..2, new: 0..3 }]);
        // Two consecutive changed lines are one edit.
        assert_eq!(line_hunks("a\nb\nc\nd\n", "a\nB\nC\nd\n"), vec![Hunk { old: 1..3, new: 1..3 }]);
    }

    #[test]
    fn many_hunks_are_found_separately() {
        let old = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let new = "1\nTWO\n3\n4\nnew\n5\n6\n8\n9\nten\n";
        assert_eq!(
            line_hunks(old, new),
            vec![
                Hunk { old: 1..2, new: 1..2 },
                Hunk { old: 4..4, new: 4..5 },
                Hunk { old: 6..7, new: 7..7 },
                Hunk { old: 9..9, new: 9..10 },
            ]
        );
        // Moved lines: a delete and an insert.
        assert_eq!(
            line_hunks("a\nb\nc\n", "b\nc\na\n"),
            vec![Hunk { old: 0..1, new: 0..0 }, Hunk { old: 3..3, new: 2..3 }]
        );
    }

    #[test]
    fn crlf_and_lf_compare_equal() {
        assert!(line_hunks("a\r\nb\r\n", "a\nb\n").is_empty());
        assert_eq!(line_hunks("a\r\nb\r\nc\r\n", "a\nb\nX\n"), vec![Hunk { old: 2..3, new: 2..3 }]);
    }

    #[test]
    fn past_the_edit_cap_the_middle_is_one_hunk() {
        // 2,001 alternating changed lines need more than 2,000 edits.
        let old: String =
            (0..2_100).map(|i| if i % 2 == 0 { "same\n".to_string() } else { format!("old {i}\n") }).collect();
        let new: String =
            (0..2_100).map(|i| if i % 2 == 0 { "same\n".to_string() } else { format!("new {i}\n") }).collect();
        assert_eq!(line_hunks(&old, &new), vec![Hunk { old: 1..2_100, new: 1..2_100 }]);
        // Just under the cap: every changed line is its own hunk.
        let old: String =
            (0..1_000).map(|i| if i % 2 == 0 { "same\n".to_string() } else { format!("old {i}\n") }).collect();
        let new: String =
            (0..1_000).map(|i| if i % 2 == 0 { "same\n".to_string() } else { format!("new {i}\n") }).collect();
        assert_eq!(line_hunks(&old, &new).len(), 500);
    }

    #[test]
    fn hunks_cover_exactly_the_changed_lines() {
        let old = lines(300);
        let mut new_lines: Vec<String> = old.lines().map(str::to_string).collect();
        new_lines[10] = "edited".into();
        new_lines.insert(100, "inserted".into());
        new_lines.remove(200);
        let new: String = new_lines.iter().map(|l| format!("{l}\n")).collect();
        assert_eq!(
            line_hunks(&old, &new),
            vec![
                Hunk { old: 10..11, new: 10..11 },
                Hunk { old: 100..100, new: 100..101 },
                Hunk { old: 199..200, new: 200..200 },
            ]
        );
    }

    /// PLAN §7: `text_diff` on 50 k lines (target < 20 ms in release). Prints its number.
    #[test]
    #[ignore = "timing bench; run with `cargo test --release -p mips-gui -- --ignored text_diff_bench`"]
    fn text_diff_bench_50k_lines() {
        let old = lines(50_000);
        let mut new_lines: Vec<String> = old.lines().map(str::to_string).collect();
        for i in (0..50_000).step_by(997) {
            new_lines[i] = format!("edited {i}");
        }
        new_lines.insert(25_000, "inserted".into());
        let new: String = new_lines.iter().map(|l| format!("{l}\n")).collect();
        let started = std::time::Instant::now();
        let hunks = line_hunks(&old, &new);
        let took = started.elapsed();
        println!("text_diff: 50,000 lines, {} hunks in {:.2} ms", hunks.len(), took.as_secs_f64() * 1000.0);
        assert_eq!(hunks.len(), 52);
    }
}
