//! Pure (GUI-free) logic of the Labels table: filtering, sorting and previews.

use mips_core::program::Symbol;
use std::cmp::Ordering;

/// Column the table is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SortKey {
    Name,
    Address,
    /// What the label names: code, or the directive that declared the data.
    Type,
    Segment,
    Global,
    Line,
}

impl SortKey {
    /// Every sortable column, in display order (the Value column, between
    /// Type and Segment, cannot be sorted). The table lays its columns out
    /// in `symbols::COLUMNS`.
    #[cfg(test)]
    pub(crate) const ALL: [SortKey; 6] =
        [SortKey::Name, SortKey::Address, SortKey::Type, SortKey::Segment, SortKey::Global, SortKey::Line];

    /// Column title.
    pub(crate) fn title(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Address => "Address",
            SortKey::Type => "Type",
            SortKey::Segment => "Segment",
            SortKey::Global => "Global",
            SortKey::Line => "Line",
        }
    }

    /// What the column shows.
    pub(crate) fn tooltip(self) -> &'static str {
        match self {
            SortKey::Name => "The label's name, as written before the colon.",
            SortKey::Address => "The address the label stands for.",
            SortKey::Type => {
                "What the label names: code, or the data directive that declared it (.word ×3 = three words)."
            }
            SortKey::Segment => "The memory segment the address is in (.text code, .data data, ...).",
            SortKey::Global => "Declared with .globl, making it visible to other files.",
            SortKey::Line => "The source line where the label is defined.",
        }
    }
}

/// Which labels to list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KindFilter {
    All,
    /// Labels in `.text` / `.ktext`.
    Code,
    /// Labels anywhere else (`.data`, `.kdata`, `.extern`, ...).
    Data,
}

impl KindFilter {
    pub(crate) const ALL: [KindFilter; 3] = [KindFilter::All, KindFilter::Code, KindFilter::Data];

    pub(crate) fn label(self) -> &'static str {
        match self {
            KindFilter::All => "All labels",
            KindFilter::Code => "Code labels",
            KindFilter::Data => "Variables (data labels)",
        }
    }

    pub(crate) fn accepts(self, sym: &Symbol) -> bool {
        match self {
            KindFilter::All => true,
            KindFilter::Code => is_code(sym),
            KindFilter::Data => !is_code(sym),
        }
    }
}

/// The label names an instruction address (in `.text` or `.ktext`).
pub(crate) fn is_code(sym: &Symbol) -> bool {
    sym.segment().is_code()
}

/// Whether `sym` matches the filter text: a case-insensitive part of its
/// name, or (when the text starts with `0x`) part of its hexadecimal address.
pub(crate) fn matches_query(sym: &Symbol, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() || sym.name.to_ascii_lowercase().contains(&q) {
        return true;
    }
    match q.strip_prefix("0x") {
        Some(digits) if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()) => {
            format!("{:08x}", sym.addr).contains(digits)
        }
        _ => false,
    }
}

fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    a.chars().flat_map(char::to_lowercase).cmp(b.chars().flat_map(char::to_lowercase)).then_with(|| a.cmp(b))
}

/// Whether the filter text matches the label's type (`types[i]`): a filter
/// starting with `.` such as `.word` or `.asciiz` lists the variables
/// declared with that directive; `code` lists code labels.
fn matches_type(type_text: &str, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    (q.starts_with('.') || q == "code") && type_text.to_ascii_lowercase().starts_with(&q)
}

/// Indices into `symbols` of the labels to show, filtered and sorted.
/// `types[i]` is the Type column text of symbol `i` (missing entries count
/// as empty). Ties are broken by name and then address so the order is
/// stable. `Global` ascending lists `.globl` labels first.
pub(crate) fn build_view(
    symbols: &[Symbol],
    types: &[String],
    query: &str,
    kind: KindFilter,
    key: SortKey,
    ascending: bool,
) -> Vec<usize> {
    let type_of = |i: usize| types.get(i).map_or("", String::as_str);
    let mut rows: Vec<usize> = (0..symbols.len())
        .filter(|&i| {
            kind.accepts(&symbols[i]) && (matches_query(&symbols[i], query) || matches_type(type_of(i), query))
        })
        .collect();
    rows.sort_by(|&a, &b| {
        let (x, y) = (&symbols[a], &symbols[b]);
        let by_name = || cmp_ignore_case(&x.name, &y.name).then_with(|| x.addr.cmp(&y.addr));
        let by_addr = || x.addr.cmp(&y.addr).then_with(|| cmp_ignore_case(&x.name, &y.name));
        let order = match key {
            SortKey::Name => by_name(),
            SortKey::Address => by_addr(),
            SortKey::Type => type_of(a).cmp(type_of(b)).then_with(by_addr),
            SortKey::Segment => x.segment().cmp(&y.segment()).then_with(by_addr),
            SortKey::Global => y.global.cmp(&x.global).then_with(by_name),
            SortKey::Line => x.loc.cmp(&y.loc).then_with(by_name),
        };
        if ascending { order } else { order.reverse() }
    });
    rows
}

/// The bytes as readable text if they start with a printable string
/// (stopping at a NUL byte): `Hello\n` → `"Hello\n"`. At most `max_chars`
/// characters are shown, followed by `…` when there is more.
pub(crate) fn text_preview(bytes: &[u8], max_chars: usize) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let text = &bytes[..end];
    if text.is_empty() || !text.iter().all(|&b| (0x20..0x7f).contains(&b) || matches!(b, b'\n' | b'\t' | b'\r')) {
        return None;
    }
    let mut out = String::from("\"");
    for (i, &b) in text.iter().enumerate() {
        if i == max_chars {
            out.push_str("\"…");
            return Some(out);
        }
        match b {
            b'\n' => out.push_str("\\n"),
            b'\t' => out.push_str("\\t"),
            b'\r' => out.push_str("\\r"),
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            _ => out.push(char::from(b)),
        }
    }
    out.push('"');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::program::SourceLoc;

    fn sym(name: &str, addr: u32, global: bool, line: u32) -> Symbol {
        Symbol { name: name.into(), addr, global, loc: SourceLoc::new(0, line) }
    }

    fn symbols() -> Vec<Symbol> {
        vec![
            sym("main", 0x0040_0000, true, 10),
            sym("loop", 0x0040_0010, false, 14),
            sym("Done", 0x0040_0020, false, 20),
            sym("msg", 0x1001_0000, false, 3),
            sym("array", 0x1001_0010, true, 4),
            sym("handler", 0x8000_0180, false, 30),
        ]
    }

    fn names(syms: &[Symbol], rows: &[usize]) -> Vec<String> {
        rows.iter().map(|&i| syms[i].name.clone()).collect()
    }

    #[test]
    fn code_and_data() {
        let s = symbols();
        assert!(is_code(&s[0]));
        assert!(is_code(&s[5]));
        assert!(!is_code(&s[3]));
        let code = build_view(&s, &[], "", KindFilter::Code, SortKey::Address, true);
        assert_eq!(names(&s, &code), ["main", "loop", "Done", "handler"]);
        let data = build_view(&s, &[], "", KindFilter::Data, SortKey::Address, true);
        assert_eq!(names(&s, &data), ["msg", "array"]);
        assert_eq!(build_view(&s, &[], "", KindFilter::All, SortKey::Address, true).len(), 6);
    }

    #[test]
    fn filtering() {
        let s = symbols();
        assert!(matches_query(&s[0], ""));
        assert!(matches_query(&s[0], "MA"));
        assert!(matches_query(&s[2], "done"));
        assert!(!matches_query(&s[0], "loop"));
        // Address search needs the 0x prefix.
        assert!(matches_query(&s[3], "0x1001"));
        assert!(matches_query(&s[1], "0x00400010"));
        assert!(!matches_query(&s[1], "0x1001"));
        assert!(!matches_query(&s[1], "0x"));
        assert!(!matches_query(&s[1], "1001"));
        let rows = build_view(&s, &[], "o", KindFilter::All, SortKey::Name, true);
        assert_eq!(names(&s, &rows), ["Done", "loop"]);
    }

    #[test]
    fn sorting() {
        let s = symbols();
        let by_name = build_view(&s, &[], "", KindFilter::All, SortKey::Name, true);
        assert_eq!(names(&s, &by_name), ["array", "Done", "handler", "loop", "main", "msg"]);
        let by_name_desc = build_view(&s, &[], "", KindFilter::All, SortKey::Name, false);
        assert_eq!(names(&s, &by_name_desc), ["msg", "main", "loop", "handler", "Done", "array"]);
        let by_line = build_view(&s, &[], "", KindFilter::All, SortKey::Line, true);
        assert_eq!(names(&s, &by_line), ["msg", "array", "main", "loop", "Done", "handler"]);
        let by_global = build_view(&s, &[], "", KindFilter::All, SortKey::Global, true);
        assert_eq!(names(&s, &by_global)[..2], ["array", "main"]);
        let by_segment = build_view(&s, &[], "", KindFilter::All, SortKey::Segment, true);
        assert_eq!(names(&s, &by_segment), ["main", "loop", "Done", "msg", "array", "handler"]);
        assert_eq!(SortKey::ALL.len(), 6);
        assert!(SortKey::ALL.iter().all(|k| !k.title().is_empty() && !k.tooltip().is_empty()));
    }

    #[test]
    fn types_sort_and_filter() {
        let s = symbols();
        let types: Vec<String> =
            ["code", "code", "code", ".asciiz", ".word ×4", "code"].iter().map(|t| t.to_string()).collect();
        let by_type = build_view(&s, &types, "", KindFilter::All, SortKey::Type, true);
        assert_eq!(names(&s, &by_type), ["msg", "array", "main", "loop", "Done", "handler"]);
        let words = build_view(&s, &types, ".word", KindFilter::All, SortKey::Address, true);
        assert_eq!(names(&s, &words), ["array"]);
        let code = build_view(&s, &types, "code", KindFilter::All, SortKey::Address, true);
        assert_eq!(code.len(), 4);
        // Missing types count as empty.
        assert_eq!(build_view(&s, &types[..2], ".asciiz", KindFilter::All, SortKey::Name, true).len(), 0);
    }

    #[test]
    fn previews() {
        assert_eq!(text_preview(b"Hello\n\0junk", 32).as_deref(), Some("\"Hello\\n\""));
        assert_eq!(text_preview(b"say \"hi\"\0", 32).as_deref(), Some("\"say \\\"hi\\\"\""));
        assert_eq!(text_preview(b"abcdef", 3).as_deref(), Some("\"abc\"…"));
        assert_eq!(text_preview(b"\0abc", 32), None);
        assert_eq!(text_preview(&[0x01, 0x02, 0], 32), None);
        assert_eq!(text_preview(b"", 32), None);
    }
}
