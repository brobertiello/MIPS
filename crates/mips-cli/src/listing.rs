//! Text renderings of an assembled program (hex, binary, listing), of single
//! instructions for `--trace`, and of assembler diagnostics.

use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::Segment;
use mips_core::program::TextEntry;
use mips_core::{Diagnostic, Program, Severity};
use std::fmt::Write as _;

/// Disassemble the word at `addr`, naming branch/jump targets by label.
pub fn disassemble_word(program: &Program, addr: u32, word: u32) -> String {
    match decode(word) {
        Some(instr) => {
            let lookup = |target: u32| program.label_at(target).map(str::to_string);
            let opts = DisasmOptions { reg_names: true, hex_imm: false, symbols: Some(&lookup) };
            disassemble(&instr, addr, &opts)
        }
        None => format!(".word 0x{word:08x}"),
    }
}

fn user_text(program: &Program) -> impl Iterator<Item = &TextEntry> {
    program.text.iter().filter(|e| Segment::of(e.addr) == Segment::Text)
}

/// Whether the program has kernel code that hex/bin output leaves out.
pub fn has_kernel_text(program: &Program) -> bool {
    program.text.iter().any(|e| Segment::of(e.addr) == Segment::KText)
}

/// The holes in the user `.text` segment (left by `.text <address>`), as
/// `(first, last)` byte addresses.
pub fn text_gaps(program: &Program) -> Vec<(u32, u32)> {
    let mut gaps = Vec::new();
    let mut next = None;
    for e in user_text(program) {
        if let Some(n) = next
            && e.addr > n
        {
            gaps.push((n, e.addr - 1));
        }
        next = Some(e.addr.wrapping_add(4));
    }
    gaps
}

/// The user `.text` segment as a memory image, from its first word to its
/// last: word i is the one at the first address + 4i, with zero words in the
/// gaps, so that loading it at consecutive addresses keeps every jump target.
fn text_image(program: &Program) -> Vec<u32> {
    let mut words = Vec::new();
    let mut next = None;
    for e in user_text(program) {
        if let Some(n) = next
            && e.addr > n
        {
            words.extend(std::iter::repeat_n(0, ((e.addr - n) / 4) as usize));
        }
        words.push(e.word);
        next = Some(e.addr.wrapping_add(4));
    }
    words
}

/// The user `.text` image (see [`text_image`]), one 8-digit hex word per line.
pub fn hex_lines(program: &Program) -> Vec<String> {
    text_image(program).iter().map(|w| format!("{w:08x}")).collect()
}

/// The user `.text` image (see [`text_image`]), one 32-digit binary word per line.
pub fn bin_lines(program: &Program) -> Vec<String> {
    text_image(program).iter().map(|w| format!("{w:032b}")).collect()
}

fn file_name(program: &Program, file: u16) -> &str {
    program.files.get(file as usize).map(|f| f.name.as_str()).unwrap_or("?")
}

/// "12" for the main file, "lib.asm:3" for an included one.
fn line_ref(program: &Program, entry: &TextEntry) -> String {
    if entry.loc.file == 0 {
        entry.loc.line.to_string()
    } else {
        format!("{}:{}", file_name(program, entry.loc.file), entry.loc.line)
    }
}

/// A full listing: every instruction with address, machine code, disassembly
/// and source; then the initialised data as a hex dump; then the labels.
pub fn listing(program: &Program) -> String {
    let mut out = String::new();
    let user = user_text(program).count();
    let kernel = program.text.len() - user;
    let _ = writeln!(
        out,
        "# {}: {user} instruction word(s) in .text, {kernel} in .ktext, {} byte(s) of data",
        file_name(program, 0),
        program.data_size()
    );
    let mut segment = None;
    for e in &program.text {
        let seg = Segment::of(e.addr);
        if segment != Some(seg) {
            segment = Some(seg);
            let _ = writeln!(out, "\n{}", seg.name());
            let _ = writeln!(out, "  {:<10}  {:<10}  {:<32}  {:>5}  Source", "Address", "Code", "Basic", "Line");
        }
        for s in program.symbols.iter().filter(|s| s.addr == e.addr) {
            let _ = writeln!(out, "{}:", s.name);
        }
        let (line, source) =
            if e.expansion_index == 0 { (line_ref(program, e), e.source.as_str()) } else { (String::new(), "") };
        let basic = disassemble_word(program, e.addr, e.word);
        let row = format!("  0x{:08x}  0x{:08x}  {basic:<32}  {line:>5}  {source}", e.addr, e.word);
        let _ = writeln!(out, "{}", row.trim_end());
    }

    let mut chunks: Vec<_> = program.data.iter().filter(|c| !c.bytes.is_empty()).collect();
    chunks.sort_by_key(|c| c.addr);
    let mut segment = None;
    for chunk in chunks {
        let seg = Segment::of(chunk.addr);
        if segment != Some(seg) {
            segment = Some(seg);
            let _ = writeln!(out, "\n{} (initialised data)", seg.name());
        }
        for (i, row) in chunk.bytes.chunks(16).enumerate() {
            let addr = chunk.addr.wrapping_add(16 * i as u32);
            let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
            let ascii: String =
                row.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }).collect();
            let _ = writeln!(out, "  0x{addr:08x}  {:<47}  {ascii}", hex.join(" "));
        }
    }

    if !program.symbols.is_empty() {
        let _ = writeln!(out, "\nLabels");
        for s in &program.symbols {
            let global = if s.global { "  (global)" } else { "" };
            let _ = writeln!(out, "  0x{:08x}  {:<8}  {}{global}", s.addr, s.segment().name(), s.name);
        }
    }
    out
}

/// One `--trace` line: address, machine code, disassembly and source line.
pub fn trace_line(program: &Program, addr: u32, word: u32) -> String {
    let basic = disassemble_word(program, addr, word);
    let source = match program.text_at(addr) {
        Some(e) if e.expansion_index == 0 => format!("  # line {}: {}", line_ref(program, e), e.source),
        Some(e) => format!("  # line {} (continued)", line_ref(program, e)),
        None => String::new(),
    };
    format!("[trace] 0x{addr:08x}  {word:08x}  {basic:<30}{source}").trim_end().to_string()
}

/// "file:line:col: error: message" followed, when the text of that file is
/// known, by the source line and a caret under the column. `file` and
/// `source` are the name and text of the file the diagnostic is in
/// (`d.loc.file`), which may be an `.include`d one.
pub fn format_diagnostic(d: &Diagnostic, file: &str, source: Option<&str>) -> String {
    let kind = match d.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
    };
    let col = d.column.map(|c| format!(":{c}")).unwrap_or_default();
    let mut out = format!("{file}:{}{col}: {kind}: {}", d.loc.line, d.message);
    if let Some(text) = source.and_then(|s| s.lines().nth((d.loc.line as usize).saturating_sub(1))) {
        let number = d.loc.line.to_string();
        let _ = write!(out, "\n {number} | {}", text.trim_end());
        if let Some(c) = d.column {
            // Reproduce tabs so the caret lines up under the right character.
            let pad: String = text
                .chars()
                .take((c as usize).saturating_sub(1))
                .map(|ch| if ch == '\t' { '\t' } else { ' ' })
                .collect();
            let _ = write!(out, "\n {} | {pad}^", " ".repeat(number.len()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::SourceLoc;
    use mips_core::isa::{Fields, Op, encode};
    use mips_core::program::{DataChunk, SourceFile, Symbol};

    fn entry(addr: u32, word: u32, line: u32, source: &str, index: u8, len: u8) -> TextEntry {
        TextEntry {
            addr,
            word,
            loc: SourceLoc::new(0, line),
            source: source.into(),
            expansion_index: index,
            expansion_len: len,
        }
    }

    /// main: li $v0, 4 / j main, plus a kernel nop and one data chunk.
    fn sample() -> Program {
        let li = encode(Op::Addiu, &Fields { rt: 2, rs: 0, imm: 4, ..Fields::default() });
        let jump = encode(Op::J, &Fields { target: 0x0040_0000 >> 2, ..Fields::default() });
        let lui = encode(Op::Lui, &Fields { rt: 1, imm: 0x1001, ..Fields::default() });
        let ori = encode(Op::Ori, &Fields { rt: 4, rs: 1, imm: 0, ..Fields::default() });
        Program {
            files: vec![SourceFile { name: "demo.asm".into(), path: None }],
            text: vec![
                entry(0x0040_0000, li, 3, "li $v0, 4", 0, 1),
                entry(0x0040_0004, lui, 4, "la $a0, msg", 0, 2),
                entry(0x0040_0008, ori, 4, "la $a0, msg", 1, 2),
                entry(0x0040_000c, jump, 5, "j main", 0, 1),
                entry(0x8000_0180, 0, 9, "nop", 0, 1),
            ],
            data: vec![DataChunk { addr: 0x1001_0000, bytes: b"Hi!\n\0".to_vec() }],
            symbols: vec![
                Symbol { name: "main".into(), addr: 0x0040_0000, global: true, loc: SourceLoc::new(0, 3) },
                Symbol { name: "msg".into(), addr: 0x1001_0000, global: false, loc: SourceLoc::new(0, 1) },
            ],
            diagnostics: vec![],
        }
    }

    #[test]
    fn hex_and_binary_cover_user_text_only() {
        let p = sample();
        assert_eq!(hex_lines(&p), vec!["24020004", "3c011001", "34240000", "08100000"]);
        let bin = bin_lines(&p);
        assert_eq!(bin.len(), 4);
        assert_eq!(bin[0], "00100100000000100000000000000100");
        assert!(has_kernel_text(&p));
        assert!(text_gaps(&p).is_empty());
    }

    #[test]
    fn gaps_in_the_text_are_filled_with_zero_words() {
        let mut p = sample();
        // `.text 0x00400018` after the jump: two missing words.
        p.text.insert(4, entry(0x0040_0018, 0x0000_000c, 7, "syscall", 0, 1));
        assert_eq!(
            hex_lines(&p),
            vec!["24020004", "3c011001", "34240000", "08100000", "00000000", "00000000", "0000000c"]
        );
        assert_eq!(bin_lines(&p)[5], "0".repeat(32));
        assert_eq!(text_gaps(&p), vec![(0x0040_0010, 0x0040_0017)]);
    }

    #[test]
    fn listing_shows_code_data_and_labels() {
        let text = listing(&sample());
        assert!(
            text.starts_with("# demo.asm: 4 instruction word(s) in .text, 1 in .ktext, 5 byte(s) of data"),
            "{text}"
        );
        assert!(text.contains("\nmain:\n"), "{text}");
        assert!(text.contains("0x00400000  0x24020004  addiu $v0, $zero, 4"), "{text}");
        assert!(text.contains("j main"), "jump targets use label names:\n{text}");
        assert!(text.contains("\n.ktext\n"), "{text}");
        assert!(text.contains("0x10010000  48 69 21 0a 00"), "{text}");
        assert!(text.contains("Hi!.."), "{text}");
        assert!(text.contains("main  (global)"), "{text}");
        // The second word of "la" has no line number or source of its own.
        let continued = text.lines().find(|l| l.contains("0x00400008")).unwrap();
        assert_eq!(continued, "  0x00400008  0x34240000  ori $a0, $at, 0");
    }

    #[test]
    fn trace_lines_name_the_source() {
        let p = sample();
        let line = trace_line(&p, 0x0040_0000, p.text[0].word);
        let expected = format!("[trace] 0x00400000  24020004  {:<30}  # line 3: li $v0, 4", "addiu $v0, $zero, 4");
        assert_eq!(line, expected);
        assert!(trace_line(&p, 0x0040_0008, p.text[2].word).ends_with("# line 4 (continued)"));
        assert_eq!(disassemble_word(&p, 0x0040_0010, 0xfc00_0000), ".word 0xfc000000");
    }

    #[test]
    fn diagnostics_point_at_the_column() {
        let src = "main:\n\tlii $v0, 4\n";
        let d = Diagnostic::error(SourceLoc::new(0, 2), "unknown instruction `lii`").at_column(2);
        assert_eq!(
            format_diagnostic(&d, "x.asm", Some(src)),
            "x.asm:2:2: error: unknown instruction `lii`\n 2 | \tlii $v0, 4\n   | \t^"
        );
        // The file is named by the caller, which knows the included files.
        let w = Diagnostic::warning(SourceLoc::new(3, 1), "label never used");
        assert_eq!(
            format_diagnostic(&w, "lib.asm", Some("x: nop\n")),
            "lib.asm:1: warning: label never used\n 1 | x: nop"
        );
        assert_eq!(format_diagnostic(&w, "lib.asm", None), "lib.asm:1: warning: label never used");
        let past_the_end = Diagnostic::error(SourceLoc::new(0, 9), "missing .end_macro");
        assert_eq!(format_diagnostic(&past_the_end, "x.asm", Some(src)), "x.asm:9: error: missing .end_macro");
    }
}
