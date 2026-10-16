//! Find / replace over the document text (plain text, not regular expressions).

use std::ops::Range;

/// How the query is matched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    /// Match upper/lower case exactly (otherwise ASCII letters compare case-insensitively).
    pub match_case: bool,
    /// Only match whole words: the characters around a match must not be
    /// letters, digits or `_`.
    pub whole_word: bool,
}

/// One occurrence of the query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Byte range in the text.
    pub bytes: Range<usize>,
    /// 0-based line of the match start.
    pub line: usize,
    /// Character columns of the match within that line.
    pub cols: Range<usize>,
    /// Character indices of the match in the whole text (for text cursors).
    pub chars: Range<usize>,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn bytes_match(hay: &[u8], needle: &[u8], match_case: bool) -> bool {
    if match_case { hay == needle } else { hay.eq_ignore_ascii_case(needle) }
}

/// Every non-overlapping occurrence of `query` in `text`, in order.
/// An empty query matches nothing.
pub fn find_all(text: &str, query: &str, opts: SearchOptions) -> Vec<Match> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    let tb = text.as_bytes();
    let qb = query.as_bytes();
    let q_chars = query.chars().count();
    let q_newlines = query.matches('\n').count();
    // Word boundaries are only required where the query itself starts/ends
    // with a word character (so `$t1` matches in `($t1)` but not in `$t10`).
    let first_is_word = query.chars().next().is_some_and(is_word_char);
    let last_is_word = query.chars().next_back().is_some_and(is_word_char);
    // Line, column and absolute character index of byte `i`.
    let (mut line, mut col, mut ci) = (0usize, 0usize, 0usize);
    let mut prev: Option<char> = None;
    let mut i = 0;
    while i < tb.len() {
        if i + qb.len() <= tb.len() && bytes_match(&tb[i..i + qb.len()], qb, opts.match_case) {
            let end = i + qb.len();
            let word_ok = !opts.whole_word
                || ((!first_is_word || !prev.is_some_and(is_word_char))
                    && (!last_is_word || !text[end..].chars().next().is_some_and(is_word_char)));
            if word_ok {
                out.push(Match { bytes: i..end, line, cols: col..col + q_chars, chars: ci..ci + q_chars });
                ci += q_chars;
                // Advance past the match, keeping line/column bookkeeping.
                let matched = &text[i..end];
                if q_newlines > 0 {
                    line += q_newlines;
                    col = matched.rsplit('\n').next().map_or(0, |tail| tail.chars().count());
                } else {
                    col += q_chars;
                }
                prev = matched.chars().next_back();
                i = end;
                continue;
            }
        }
        let c = text[i..].chars().next().unwrap_or('\0');
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
        ci += 1;
        prev = Some(c);
        i += c.len_utf8().max(1);
    }
    out
}

/// Index of the first match starting at or after byte `from`, wrapping
/// around to the first match.
pub fn next_match(matches: &[Match], from: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(matches.iter().position(|m| m.bytes.start >= from).unwrap_or(0))
}

/// Index of the last match starting before byte `before`, wrapping around
/// to the last match.
pub fn prev_match(matches: &[Match], before: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(matches.iter().rposition(|m| m.bytes.start < before).unwrap_or(matches.len() - 1))
}

/// `text` with every match replaced by `replacement`.
pub fn replace_all(text: &str, matches: &[Match], replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in matches {
        if m.bytes.start < last || m.bytes.end > text.len() {
            continue;
        }
        out.push_str(&text[last..m.bytes.start]);
        out.push_str(replacement);
        last = m.bytes.end;
    }
    out.push_str(&text[last..]);
    out
}

/// "3 of 12" / "No results" / "" (empty query): the match counter text.
pub fn counter_text(query: &str, total: usize, current: Option<usize>) -> String {
    if query.is_empty() {
        String::new()
    } else if total == 0 {
        "No results".to_string()
    } else {
        match current {
            Some(i) if i < total => format!("{} of {total}", i + 1),
            _ if total == 1 => "1 match".to_string(),
            _ => format!("{total} matches"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASE: SearchOptions = SearchOptions { match_case: true, whole_word: false };
    const NOCASE: SearchOptions = SearchOptions { match_case: false, whole_word: false };
    const WORD: SearchOptions = SearchOptions { match_case: false, whole_word: true };

    fn starts(ms: &[Match]) -> Vec<usize> {
        ms.iter().map(|m| m.bytes.start).collect()
    }

    #[test]
    fn finds_with_and_without_case() {
        let t = "li $t0, 1\nLI $t1, 2\nli $t10, 3";
        assert_eq!(starts(&find_all(t, "li", CASE)), vec![0, 20]);
        assert_eq!(starts(&find_all(t, "li", NOCASE)), vec![0, 10, 20]);
        assert!(find_all(t, "", NOCASE).is_empty());
        assert!(find_all(t, "xyz", NOCASE).is_empty());
    }

    #[test]
    fn whole_words() {
        let t = "li $t1, 1\nli $t10, 2\nadd.s $f0\nadd $t1";
        let ms = find_all(t, "$t1", WORD);
        assert_eq!(ms.len(), 2, "$t10 is not a whole-word match for $t1");
        assert_eq!(ms[0].line, 0);
        assert_eq!(ms[1].line, 3);
        // `.` is a word boundary, so `add` matches inside `add.s`.
        assert_eq!(find_all(t, "add", WORD).len(), 2);
        assert_eq!(find_all("loop2 loop", "loop", WORD).len(), 1);
    }

    #[test]
    fn positions_count_characters() {
        let t = "é li\n  li";
        let ms = find_all(t, "li", CASE);
        assert_eq!(ms[0].line, 0);
        assert_eq!(ms[0].cols, 2..4);
        assert_eq!(ms[1].line, 1);
        assert_eq!(ms[1].cols, 2..4);
        assert_eq!(ms[0].chars, 2..4);
        assert_eq!(ms[1].chars, 7..9);
        assert_eq!(&t[ms[0].bytes.clone()], "li");
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(starts(&find_all("aaaa", "aa", CASE)), vec![0, 2]);
    }

    #[test]
    fn multi_line_query_keeps_line_numbers() {
        let ms = find_all("a\nb\na\nb\nx a", "a\nb", CASE);
        assert_eq!(ms.len(), 2);
        assert_eq!(ms[1].line, 2);
        let ms = find_all("a\nb x a", "a\nb", CASE);
        assert_eq!(ms.len(), 1);
        let after = find_all("a\nb x", "x", CASE);
        assert_eq!(after[0].line, 1);
        assert_eq!(after[0].cols, 2..3);
    }

    #[test]
    fn next_and_previous_wrap() {
        let ms = find_all("x.x.x", "x", CASE);
        assert_eq!(next_match(&ms, 0), Some(0));
        assert_eq!(next_match(&ms, 1), Some(1));
        assert_eq!(next_match(&ms, 5), Some(0), "wraps to the first");
        assert_eq!(prev_match(&ms, 4), Some(1));
        assert_eq!(prev_match(&ms, 0), Some(2), "wraps to the last");
        assert_eq!(next_match(&[], 0), None);
        assert_eq!(prev_match(&[], 0), None);
    }

    #[test]
    fn replacing() {
        let t = "add $t0, $t0, $t1";
        let ms = find_all(t, "$t0", CASE);
        assert_eq!(replace_all(t, &ms, "$s0"), "add $s0, $s0, $t1");
        assert_eq!(replace_all(t, &[], "x"), t);
        let ms = find_all("aXa", "x", NOCASE);
        assert_eq!(replace_all("aXa", &ms, "yy"), "ayya");
    }

    #[test]
    fn counter() {
        assert_eq!(counter_text("", 0, None), "");
        assert_eq!(counter_text("x", 0, None), "No results");
        assert_eq!(counter_text("x", 12, Some(2)), "3 of 12");
        assert_eq!(counter_text("x", 12, None), "12 matches");
        assert_eq!(counter_text("x", 1, None), "1 match");
    }
}
