//! The glyph sweep (POLISH-KIT, SS §2.1, WN §1.3): every literal non-ASCII
//! character inside a string literal of the GUI sources either renders in
//! one of the app's families (IBM Plex Sans or Mono, then egui's fallbacks;
//! kit text borrows a char its mono font lacks from the sans one) or is
//! painted by `wb::icons` (`wb::text::glyph_icon` knows it).

use crate::wb::icons::glyph_icon;
use crate::wb::text::missing_glyphs;
use eframe::egui::{self, FontFamily};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every `.rs` file under `dir`.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).expect("source folder").map(|e| e.expect("dir entry").path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The contents of the string literals of Rust source `src` (plain, byte and
/// raw strings), comments and char literals skipped. Escapes are kept as
/// written (they are ASCII).
pub fn string_literals(src: &str) -> Vec<String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    while i < chars.len() {
        let c = chars[i];
        match c {
            '/' if at(i + 1) == '/' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if at(i + 1) == '*' => {
                let mut depth = 0;
                while i < chars.len() {
                    if chars[i] == '/' && at(i + 1) == '*' {
                        depth += 1;
                        i += 2;
                    } else if chars[i] == '*' && at(i + 1) == '/' {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            'r' if (at(i + 1) == '"' || at(i + 1) == '#') && !at(i.wrapping_sub(1)).is_alphanumeric() => {
                // A raw string r"…" or r#"…"#.
                let mut j = i + 1;
                let mut hashes = 0;
                while at(j) == '#' {
                    hashes += 1;
                    j += 1;
                }
                if at(j) != '"' {
                    i += 1;
                    continue;
                }
                j += 1;
                let start = j;
                loop {
                    if j >= chars.len() {
                        break;
                    }
                    if chars[j] == '"' && (0..hashes).all(|k| at(j + 1 + k) == '#') {
                        break;
                    }
                    j += 1;
                }
                out.push(chars[start..j.min(chars.len())].iter().collect());
                i = j + 1 + hashes;
            }
            '"' => {
                let mut j = i + 1;
                let mut s = String::new();
                while j < chars.len() && chars[j] != '"' {
                    if chars[j] == '\\' {
                        s.push(chars[j]);
                        j += 1;
                    }
                    if let Some(&ch) = chars.get(j) {
                        s.push(ch);
                    }
                    j += 1;
                }
                out.push(s);
                i = j + 1;
            }
            '\'' => {
                // A char literal ('x', '\n', '\u{2014}') or a lifetime ('a).
                if at(i + 1) == '\\' {
                    let mut j = i + 2;
                    while j < chars.len() && chars[j] != '\'' {
                        j += 1;
                    }
                    i = j + 1;
                } else if at(i + 2) == '\'' {
                    i += 3;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    out
}

/// A context with the app's fonts after one pass.
fn fonts_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::fonts::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

#[test]
fn string_literals_are_found_and_comments_skipped() {
    let src = "// “not this”\nlet a = \"Run ▸\"; /* ✕ */ let b = r#\"say \"⚠\"\"#; let c = '▾'; fn f<'a>() {}\n\
               let d = \"esc \\\" ✓\";";
    let found = string_literals(src);
    assert_eq!(found, vec!["Run ▸".to_owned(), "say \"⚠\"".to_owned(), "esc \\\" ✓".to_owned()]);
}

/// The sweep over the whole GUI crate.
#[test]
fn every_literal_glyph_renders_or_is_painted() {
    let ctx = fonts_ctx();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(files.len() > 100, "the GUI sources: {} files", files.len());
    // Each distinct non-ASCII char once, with the first file that uses it.
    let mut seen: BTreeMap<char, String> = BTreeMap::new();
    for file in &files {
        let src = std::fs::read_to_string(file).expect("source file");
        for literal in string_literals(&src) {
            for c in literal.chars().filter(|c| !c.is_ascii()) {
                seen.entry(c).or_insert_with(|| file.strip_prefix(&root).unwrap_or(file).display().to_string());
            }
        }
    }
    assert!(seen.len() > 20, "the sweep found the app's glyphs: {seen:?}");
    let text: String = seen.keys().collect();
    let sans_missing = missing_glyphs(&ctx, &FontFamily::Proportional, &text);
    let mono_missing = missing_glyphs(&ctx, &FontFamily::Monospace, &text);
    let bad: Vec<String> = sans_missing
        .into_iter()
        .filter(|&c| glyph_icon(c).is_none() && mono_missing.contains(&c))
        .map(|c| format!("{c:?} (U+{:04X}) in {}", c as u32, seen[&c]))
        .collect();
    assert!(bad.is_empty(), "glyphs that neither render nor are painted:\n{}", bad.join("\n"));
}
