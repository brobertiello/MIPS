//! Keeping breakpoints on the same source lines when a program is
//! reassembled (after an edit or a settings change that moves addresses).

use mips_core::Program;
use std::collections::BTreeSet;

/// Translate breakpoint addresses from `old` to `new` by source location: a
/// breakpoint on word *k* of the statement at line *n* stays on word *k* of
/// line *n* (or the line's first word if it no longer has that many).
/// Breakpoints that were not on an assembled instruction keep their address
/// if it is an instruction in `new`; breakpoints whose line no longer
/// generates code are dropped.
pub fn remap(old: Option<&Program>, new: &Program, breakpoints: &BTreeSet<u32>) -> BTreeSet<u32> {
    breakpoints
        .iter()
        .filter_map(|&addr| match old.and_then(|p| p.text_at(addr)) {
            Some(entry) => new
                .text
                .iter()
                .find(|n| n.loc == entry.loc && n.expansion_index == entry.expansion_index)
                .map(|n| n.addr)
                .or_else(|| new.first_address_for_line(entry.loc)),
            None => new.text_at(addr).map(|_| addr),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::SourceLoc;
    use mips_core::layout::TEXT_BASE;
    use mips_core::program::TextEntry;

    fn program(lines: &[(u32, u8)]) -> Program {
        let text = lines
            .iter()
            .enumerate()
            .map(|(i, &(line, index))| TextEntry {
                addr: TEXT_BASE + 4 * i as u32,
                word: 0,
                loc: SourceLoc::new(0, line),
                source: String::new(),
                expansion_index: index,
                expansion_len: 2,
            })
            .collect();
        Program { text, ..Default::default() }
    }

    #[test]
    fn follows_source_lines() {
        // Lines 3, 4 (two words) and 5.
        let old = program(&[(3, 0), (4, 0), (4, 1), (5, 0)]);
        // A line was inserted before line 3: everything moved down one word.
        let new = program(&[(2, 0), (3, 0), (4, 0), (4, 1), (5, 0)]);
        let bps: BTreeSet<u32> = [TEXT_BASE, TEXT_BASE + 8].into();
        let moved = remap(Some(&old), &new, &bps);
        assert_eq!(moved, [TEXT_BASE + 4, TEXT_BASE + 12].into());
    }

    #[test]
    fn falls_back_and_drops() {
        let old = program(&[(3, 0), (4, 0), (4, 1)]);
        // Line 4 now expands to one word; line 3 is gone.
        let new = program(&[(4, 0), (6, 0)]);
        let bps: BTreeSet<u32> = [TEXT_BASE, TEXT_BASE + 8].into();
        assert_eq!(remap(Some(&old), &new, &bps), [TEXT_BASE].into());
    }

    #[test]
    fn without_an_old_program_addresses_are_kept_if_valid() {
        let new = program(&[(1, 0), (2, 0)]);
        let bps: BTreeSet<u32> = [TEXT_BASE + 4, 0x1001_0000].into();
        assert_eq!(remap(None, &new, &bps), [TEXT_BASE + 4].into());
        // Not an instruction in the old program either: kept only if valid now.
        let old = program(&[(1, 0)]);
        assert_eq!(remap(Some(&old), &new, &bps), [TEXT_BASE + 4].into());
    }
}
