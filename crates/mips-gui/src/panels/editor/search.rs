//! Find / replace over the document text: plain text, or a regular
//! expression (`regex-lite`, PLAN D20) when the `.*` toggle is on.

use std::ops::Range;

/// How the query is matched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SearchOptions {
    /// Match upper/lower case exactly (otherwise ASCII letters compare case-insensitively).
    pub match_case: bool,
    /// Only match whole words: the characters around a match must not be
    /// letters, digits or `_`.
    pub whole_word: bool,
    /// The query is a regular expression (`regex-lite` syntax). The
    /// replacement stays literal text (`$t0` is a register, not a group).
    pub regex: bool,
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

/// Every non-overlapping occurrence of `query` in `text`, in order (none
/// when the query is an invalid regular expression). An empty query
/// matches nothing.
#[cfg(test)]
pub fn find_all(text: &str, query: &str, opts: SearchOptions) -> Vec<Match> {
    search(text, query, opts).unwrap_or_default()
}

/// [`find_all`], or why a regular-expression query is invalid (a short
/// reason for the counter, e.g. `unclosed “(”`).
pub fn search(text: &str, query: &str, opts: SearchOptions) -> Result<Vec<Match>, String> {
    if query.is_empty() {
        return Ok(Vec::new());
    }
    if opts.regex {
        return find_regex(text, query, opts);
    }
    Ok(find_plain(text, query, opts))
}

/// The regular-expression search: non-empty matches only. With whole word
/// on, a match must not touch a word character on a side where it starts
/// or ends with one (as the plain search).
fn find_regex(text: &str, query: &str, opts: SearchOptions) -> Result<Vec<Match>, String> {
    let re = regex_lite::RegexBuilder::new(query)
        .case_insensitive(!opts.match_case)
        .build()
        .map_err(|e| regex_reason(&e.to_string()))?;
    let ranges = re.find_iter(text).map(|m| m.range()).filter(|r| !r.is_empty()).filter(|r| {
        if !opts.whole_word {
            return true;
        }
        let matched = &text[r.clone()];
        let first = matched.chars().next().is_some_and(is_word_char);
        let last = matched.chars().next_back().is_some_and(is_word_char);
        let before = text[..r.start].chars().next_back().is_some_and(is_word_char);
        let after = text[r.end..].chars().next().is_some_and(is_word_char);
        !(first && before) && !(last && after)
    });
    Ok(positions(text, ranges))
}

/// Matches for sorted, non-overlapping byte ranges of `text`: their lines,
/// columns and character indices, counted in one pass.
fn positions(text: &str, ranges: impl Iterator<Item = Range<usize>>) -> Vec<Match> {
    let mut out = Vec::new();
    // Line, column and character index at byte `at`.
    let (mut line, mut col, mut ci, mut at) = (0usize, 0usize, 0usize, 0usize);
    let mut advance = |to: usize, line: &mut usize, col: &mut usize, ci: &mut usize| {
        for c in text[at..to].chars() {
            if c == '\n' {
                *line += 1;
                *col = 0;
            } else {
                *col += 1;
            }
            *ci += 1;
        }
        at = to;
    };
    let mut last_end = 0;
    for r in ranges {
        if r.start < last_end || r.end > text.len() {
            continue;
        }
        last_end = r.end;
        advance(r.start, &mut line, &mut col, &mut ci);
        let (start_line, start_col, start_ci) = (line, col, ci);
        advance(r.end, &mut line, &mut col, &mut ci);
        // A match across lines keeps its start line; its columns run on from its start.
        let cols = if line == start_line { start_col..col } else { start_col..start_col + (ci - start_ci) };
        out.push(Match { bytes: r, line: start_line, cols, chars: start_ci..ci });
    }
    out
}

/// A short reason for a `regex-lite` error, for the counter
/// (`✕ regex: {reason}`).
pub fn regex_reason(message: &str) -> String {
    let m = message.to_ascii_lowercase();
    let reason = if m.contains("open group without closing") || m.contains("expected closing ')'") {
        "unclosed \u{201c}(\u{201d}"
    } else if m.contains("closing ')' without matching") {
        "unmatched \u{201c})\u{201d}"
    } else if m.contains("character class") && (m.contains("no closing bracket") || m.contains("unclosed")) {
        "unclosed \u{201c}[\u{201d}"
    } else if m.contains("repetition operator must be applied") {
        "nothing to repeat"
    } else if m.contains("counted repetition") {
        "bad \u{201c}{n,m}\u{201d}"
    } else if m.contains("escape") && m.contains("end of pattern") {
        "trailing \u{201c}\\\u{201d}"
    } else if m.contains("unrecognized escape") {
        "unknown escape"
    } else if m.contains("not supported") {
        "not supported"
    } else {
        let first = message.lines().next().unwrap_or("invalid pattern").trim();
        return first.chars().take(40).collect();
    };
    reason.to_string()
}

/// The counter of the find bar: "3 of 12", "No results", or the regex
/// error `✕ regex: unclosed “(”`.
pub fn counter_for(query: &str, error: Option<&str>, total: usize, current: Option<usize>) -> String {
    match error {
        Some(reason) => format!("\u{2715} regex: {reason}"),
        None => counter_text(query, total, current),
    }
}

/// The plain-text search.
fn find_plain(text: &str, query: &str, opts: SearchOptions) -> Vec<Match> {
    let mut out = Vec::new();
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
#[cfg(test)]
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

    const CASE: SearchOptions = SearchOptions { match_case: true, whole_word: false, regex: false };
    const NOCASE: SearchOptions = SearchOptions { match_case: false, whole_word: false, regex: false };
    const WORD: SearchOptions = SearchOptions { match_case: false, whole_word: true, regex: false };
    const RE: SearchOptions = SearchOptions { match_case: false, whole_word: false, regex: true };

    #[test]
    fn regular_expressions() {
        let t = "li $t0, 1\nLI $t1, 22\n# é li $t9, 333";
        let ms = search(t, r"\$t[0-9]", RE).unwrap();
        assert_eq!(ms.len(), 3);
        assert_eq!((ms[2].line, ms[2].cols.clone()), (2, 7..10), "columns count characters (é)");
        assert_eq!(&t[ms[2].bytes.clone()], "$t9");
        assert_eq!(ms[2].chars.start, t[..ms[2].bytes.start].chars().count());
        // Case follows the Aa toggle.
        assert_eq!(search(t, "li", RE).unwrap().len(), 3);
        assert_eq!(search(t, "li", SearchOptions { match_case: true, ..RE }).unwrap().len(), 2);
        // Whole word with a regex: `[0-9]+` does not match inside `$t0`.
        let word = SearchOptions { whole_word: true, ..RE };
        let found: Vec<&str> = search(t, "[0-9]+", word).unwrap().iter().map(|m| &t[m.bytes.clone()]).collect();
        assert_eq!(found, ["1", "22", "333"]);
        // Empty matches are skipped.
        assert!(search(t, "x*", RE).unwrap().is_empty());
        // A plain search takes the same text literally.
        assert!(search(t, "$t[0-9]", NOCASE).unwrap().is_empty());
        // A match across lines keeps its first line.
        let ms = search("ab\ncd", "b\nc", RE).unwrap();
        assert_eq!((ms[0].line, ms[0].chars.clone()), (0, 1..4));
    }

    #[test]
    fn regex_errors_have_short_reasons() {
        assert_eq!(search("msort(", "msort(", RE), Err("unclosed \u{201c}(\u{201d}".to_string()));
        assert_eq!(search("a)", "a)", RE), Err("unmatched \u{201c})\u{201d}".to_string()));
        assert_eq!(search("[", "[ab", RE), Err("unclosed \u{201c}[\u{201d}".to_string()));
        assert_eq!(search("x", "*x", RE), Err("nothing to repeat".to_string()));
        assert!(find_all("msort(", "msort(", RE).is_empty());
        assert_eq!(search("msort(", "msort(", NOCASE).map(|m| m.len()), Ok(1), "plain text has no syntax");
        let err = search("x", "(", RE).unwrap_err();
        assert_eq!(counter_for("(", Some(&err), 0, None), "\u{2715} regex: unclosed \u{201c}(\u{201d}");
        assert_eq!(counter_for("x", None, 0, None), "No results");
        assert_eq!(counter_for("x", None, 7, Some(2)), "3 of 7");
    }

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
