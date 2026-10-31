//! Tests of the reference browser: every page and tab renders, navigation
//! requests, search (flat list, tab counts, Enter), the topic action row,
//! breadcrumbs, the history, and the glyphs of its strings.

use super::test_support::{Harness, key, text};
use super::*;
use mips_core::isa::Op;
use mips_core::{IoRequest, Status};

fn draw(p: &mut ReferenceBrowser) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| p.ui(ui, cx)
}

#[test]
fn every_page_renders() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    h.frames(1, draw(&mut p));
    let mut pages: Vec<Page> = p.index.as_ref().unwrap().entries.iter().map(|e| e.page.clone()).collect();
    // Plus pages that have no list entry.
    pages.extend([Page::Home, Page::Syscall(999), Page::Register(usize::MAX), Page::Topic(usize::MAX)]);
    // With and without a loaded program (register pages show live values).
    for status in [Status::Idle, Status::WaitingForInput(IoRequest::ReadInt)] {
        h.machine.status = status;
        for page in &pages {
            p.state.go(page.clone(), true);
            h.frames(1, draw(&mut p));
        }
    }
    // Narrow panes too.
    h.screen = egui::vec2(260.0, 300.0);
    for op in [Op::Add, Op::Ext, Op::Bc1t, Op::CEqD, Op::Syscall] {
        p.state.go(Page::Instruction(op), true);
        h.frames(2, draw(&mut p));
    }
}

#[test]
fn navigation_requests_are_consumed() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    h.nav.reference = Some(RefTarget::Instruction(Op::Lw));
    h.frames(1, draw(&mut p));
    assert!(h.nav.reference.is_none());
    assert_eq!(p.state.page, Page::Instruction(Op::Lw));
    h.nav.reference = Some(RefTarget::Register("$sp".into()));
    h.frames(1, draw(&mut p));
    assert!(matches!(p.state.page, Page::Register(_)));
    h.nav.reference = Some(RefTarget::Search("sltiu".into()));
    h.frames(1, draw(&mut p));
    assert_eq!(p.state.search, "sltiu");
    assert_eq!(p.state.page, Page::Instruction(Op::Sltiu));
    for target in [
        RefTarget::Pseudo("li".into()),
        RefTarget::Directive(".word".into()),
        RefTarget::Syscall(4),
        RefTarget::Topic("getting-started".into()),
    ] {
        h.nav.reference = Some(target);
        h.frames(1, draw(&mut p));
        assert!(h.nav.reference.is_none());
    }
    // Back retraces the visited pages.
    let visited = p.state.back.len();
    assert!(visited >= 4);
    p.state.go_back();
    p.state.go_forward();
    assert_eq!(p.state.back.len(), visited);
}

#[test]
fn a_search_request_for_a_loose_word_lists_matches_without_jumping() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    h.nav.reference = Some(RefTarget::Instruction(Op::Lw));
    h.frames(1, draw(&mut p));
    // "main" only occurs in descriptions (the div page mentions "remainder").
    h.nav.reference = Some(RefTarget::Search("main".into()));
    h.frames(2, draw(&mut p));
    assert_eq!(p.state.page, Page::Instruction(Op::Lw), "the page stays");
    assert_eq!(p.state.search, "main");
    assert!(p.state.match_count() > 0);
    assert!(h.painted().contains("matches"), "{}", h.painted());
}

#[test]
fn typing_a_search_and_pressing_enter_opens_the_best_match() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    h.frames(1, draw(&mut p));
    // Focus the search box through the panel's own request.
    p.state.focus_search = true;
    h.frames(1, draw(&mut p));
    h.frame(vec![text("BGEZAL")], draw(&mut p));
    assert!(p.state.searching());
    assert!(p.state.match_count() >= 1);
    h.frame(vec![key(egui::Key::Enter)], draw(&mut p));
    assert_eq!(p.state.page, Page::Instruction(Op::Bgezal));
    // A search with no results says so instead of showing an empty list.
    p.state.search = "qqqqzzzz".into();
    h.frames(1, draw(&mut p));
    assert_eq!(p.state.match_count(), 0);
}

/// Draw `page` in a tall window and return the painted text.
fn page_text(h: &mut Harness, p: &mut ReferenceBrowser, page: Page) -> String {
    h.screen = egui::vec2(1000.0, 4000.0);
    p.state.go(page, false);
    h.frames(2, draw(p));
    h.painted()
}

#[test]
fn pages_show_the_real_docs() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    // Instruction pages link to the notation explainer.
    let notation = mips_core::docs::topic("reference-notation").expect("topic exists");
    let text = page_text(&mut h, &mut p, Page::Instruction(Op::Add));
    assert!(text.contains(notation.title), "{text}");
    // Exception pages use docs::exception_docs (description and advice).
    let ov = mips_core::docs::exception_doc(mips_core::ExceptionCause::Overflow);
    let text = page_text(&mut h, &mut p, Page::Exception(12));
    assert!(text.contains("Tracking it down"), "{text}");
    let first_words: String = ov.advice.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
    assert!(text.contains(&first_words), "{first_words:?} in {text}");
    // Pseudo pages show every documented form (blt has a register and an immediate form).
    let text = page_text(&mut h, &mut p, Page::Pseudo("blt".into()));
    assert!(text.contains("Form 2:"), "{text}");
}

#[test]
fn register_targets_resolve_with_or_without_dollar() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    for (target, expected) in
        [("pc", "pc"), ("$hi", "hi"), ("lo", "lo"), ("$f12", "$f12"), ("f12", "$f12"), ("$12 (Status)", "$12 (Status)")]
    {
        h.nav.reference = Some(RefTarget::Register(target.into()));
        h.frames(1, draw(&mut p));
        let Page::Register(i) = p.state.page else { panic!("{target}: {:?}", p.state.page) };
        assert_eq!(p.index.as_ref().unwrap().registers[i].name, expected, "{target}");
    }
}

#[test]
fn history_is_bounded() {
    let mut s = BrowserState::default();
    for op in Op::all().take(HISTORY_LIMIT + 20) {
        s.go(Page::Instruction(op), false);
    }
    assert_eq!(s.back.len(), HISTORY_LIMIT);
    // Re-opening the current page does not grow the history.
    let page = s.page.clone();
    s.go(page, true);
    assert_eq!(s.back.len(), HISTORY_LIMIT);
    assert_eq!(s.reveal, REVEAL_FRAMES);
}

/// The index of a topic by id.
fn topic_index(id: &str) -> usize {
    mips_core::docs::topics().iter().position(|t| t.id == id).expect("topic exists")
}

/// The entry rows of a list, as entry indices.
fn entries(rows: &[NavRow]) -> Vec<usize> {
    rows.iter()
        .filter_map(|r| match r {
            NavRow::Entry { entry, .. } => Some(*entry),
            NavRow::Section(_) => None,
        })
        .collect()
}

/// The section titles of a list.
fn sections(rows: &[NavRow]) -> Vec<String> {
    rows.iter()
        .filter_map(|r| match r {
            NavRow::Section(title) => Some(title.clone()),
            NavRow::Entry { .. } => None,
        })
        .collect()
}

/// Every tab lists its groups: Topics numbered 1–19 (then registers and
/// exceptions), the others under section titles; every entry is listed in
/// exactly one tab.
#[test]
fn every_tab_lists_its_entries() {
    let index = RefIndex::build();
    let topics = tab_rows(&index, RefTab::Topics);
    let n = mips_core::docs::topics().len();
    assert_eq!(n, 19);
    for (i, row) in topics.iter().take(n).enumerate() {
        let NavRow::Entry { entry, number } = row else { panic!("{row:?}") };
        assert_eq!(*number, Some(i + 1));
        assert_eq!(index.entries[*entry].page, Page::Topic(i));
    }
    assert!(sections(&topics).contains(&"Exceptions".to_string()), "{topics:?}");
    let mut listed: Vec<usize> = RefTab::ALL.iter().flat_map(|&t| entries(&tab_rows(&index, t))).collect();
    listed.sort_unstable();
    assert_eq!(listed, (0..index.entries.len()).collect::<Vec<_>>(), "every entry once");
    for tab in RefTab::ALL.into_iter().skip(1) {
        let rows = tab_rows(&index, tab);
        assert!(matches!(rows.first(), Some(NavRow::Section(_))), "{tab:?} starts with a section");
        for e in entries(&rows) {
            assert_eq!(RefTab::of(index.entries[e].group), tab);
        }
    }
    let directives = sections(&tab_rows(&index, RefTab::Directives));
    assert!(directives.len() >= 3, "{directives:?}");
    let mut unique = directives.clone();
    unique.dedup();
    assert_eq!(unique, directives, "each directive group once");
    assert_eq!(syscall_group(4), syscall_group(17));
    assert_ne!(syscall_group(17), syscall_group(30));
    assert_ne!(syscall_group(44), syscall_group(50));
}

/// Each tab draws its list; choosing a segment switches the list and keeps the page.
#[test]
fn each_tab_renders_and_the_segments_switch_it() {
    let mut h = Harness::new();
    h.screen = egui::vec2(1160.0, 770.0);
    let mut p = ReferenceBrowser::new();
    h.frames(2, draw(&mut p));
    let painted = h.painted();
    for tab in RefTab::ALL {
        assert!(painted.contains(tab.label()), "{tab:?} segment in {painted}");
    }
    assert!(painted.contains("Getting Started with the Simulator"), "{painted}");
    assert!(painted.contains("1 of 19"), "{painted}");
    for (tab, row) in [
        (RefTab::Instructions, "add"),
        (RefTab::Pseudo, "abs"),
        (RefTab::Directives, ".word"),
        (RefTab::Syscalls, "print_int"),
        (RefTab::Topics, "Debugging Tips"),
    ] {
        p.set_tab(tab);
        h.frames(2, draw(&mut p));
        assert_eq!(p.tab(), tab);
        assert!(h.texts.iter().any(|t| t.contains(row)), "{tab:?}: {row} in {}", h.painted());
        assert_eq!(p.page(), &Page::Topic(0), "a tab change keeps the page");
    }
}

/// A search lists the matches of every tab in one flat list, best first,
/// with each segment's count; a segment limits the list; clearing ends it.
#[test]
fn a_search_shows_one_flat_list_with_tab_counts() {
    let index = RefIndex::build();
    let scores = index.search("add");
    let rows = search_rows(&index, &scores, None);
    assert!(sections(&rows).is_empty(), "no sections while searching");
    let first = entries(&rows)[0];
    assert_eq!(index.entries[first].page, Page::Instruction(Op::Add), "the best match first");
    let counts = match_counts(&index, &scores);
    assert_eq!(counts.iter().sum::<usize>(), rows.len());
    assert!(counts[1] > 0, "{counts:?}");
    let only = search_rows(&index, &scores, Some(RefTab::Instructions));
    assert_eq!(only.len(), counts[1]);

    let mut h = Harness::new();
    h.screen = egui::vec2(1160.0, 770.0);
    let mut p = ReferenceBrowser::new();
    h.frames(1, draw(&mut p));
    p.focus_search();
    h.frames(1, draw(&mut p));
    h.frame(vec![text("add")], draw(&mut p));
    h.frames(1, draw(&mut p));
    assert!(p.searching());
    let painted = h.painted();
    assert!(painted.contains(&format!("Instructions {}", counts[1])), "{painted}");
    assert!(painted.contains(&format!("Topics {}", counts[0])), "{painted}");
    assert!(painted.contains(&format!("{} matches", rows.len())), "{painted}");
    p.set_tab(RefTab::Instructions);
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains(&format!("{} matches", counts[1])), "{}", h.painted());
    p.clear_search();
    h.frames(1, draw(&mut p));
    assert!(!p.searching());
    assert_eq!(p.tab(), RefTab::Topics, "the browsed tab is back");
}

/// The topic page: breadcrumb, title, body and the action row; Next opens
/// the next topic, the last topic has no Next.
#[test]
fn a_topic_page_has_its_breadcrumb_and_actions() {
    let mut h = Harness::new();
    h.screen = egui::vec2(1160.0, 2400.0);
    let mut p = ReferenceBrowser::new();
    let i = topic_index("functions-and-the-stack");
    p.open_target(&RefTarget::Topic("functions-and-the-stack".into()));
    h.frames(3, draw(&mut p));
    let painted = h.painted();
    assert!(painted.contains("11 of 19"), "{painted}");
    assert!(painted.contains("Functions and the Stack"), "{painted}");
    assert!(painted.contains("\u{2039} Back"), "history exists: {painted}");
    // The action row ends the page.
    p.scroll_page_to(100_000.0);
    h.frames(2, draw(&mut p));
    let painted = h.painted();
    assert!(painted.contains("Open the example: Recursive factorial"), "{painted}");
    assert!(painted.contains("Next: System Calls and Console I/O \u{203a}"), "{painted}");
    assert!(h.actions.is_empty(), "drawing alone asks for nothing: {:?}", h.actions);
    let factorial = crate::examples::EXAMPLES.iter().position(|e| e.file_name == "factorial.asm").unwrap();
    assert_eq!(pages::topic_example("functions-and-the-stack"), Some(factorial));
    assert_eq!(pages::example_label(factorial), "Open the example: Recursive factorial");
    p.state.go(Page::Topic(i + 1), false);
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("System Calls and Console I/O"), "{}", h.painted());
    // The last topic has no Next.
    p.state.go(Page::Topic(18), false);
    p.scroll_page_to(100_000.0);
    h.frames(2, draw(&mut p));
    assert!(!h.painted().contains("Next:"), "{}", h.painted());
}

/// Every TOPIC_EXAMPLES row names a real topic and a bundled example.
#[test]
fn topic_examples_name_real_topics_and_files() {
    for (id, file) in pages::TOPIC_EXAMPLES {
        assert!(mips_core::docs::topic(id).is_some(), "no topic {id}");
        assert!(crate::examples::EXAMPLES.iter().any(|e| e.file_name == file), "no example {file}");
        let i = pages::topic_example(id).unwrap();
        assert_eq!(crate::examples::EXAMPLES[i].file_name, file);
    }
    assert_eq!(pages::topic_example("debugging-tips"), None);
    assert_eq!(pages::topic_example("reference-notation"), None);
}

/// Breadcrumbs count within the page's group.
#[test]
fn breadcrumbs_count_within_the_group() {
    let index = RefIndex::build();
    assert_eq!(breadcrumb(&index, &Page::Topic(0)), "Topics \u{25b8} 1 of 19");
    assert_eq!(breadcrumb(&index, &Page::Topic(10)), "Topics \u{25b8} 11 of 19");
    assert!(breadcrumb(&index, &Page::Instruction(Op::Add)).starts_with("Instructions \u{25b8} 1 of "));
    assert!(breadcrumb(&index, &Page::Register(0)).starts_with("Registers \u{25b8} 1 of "));
    assert!(breadcrumb(&index, &Page::Syscall(1)).starts_with("Syscalls \u{25b8} 1 of "));
    assert_eq!(breadcrumb(&index, &Page::Home), "Reference");
}

/// Alt+Left / Alt+Right walk the history; a page opened from elsewhere
/// shows its tab.
#[test]
fn alt_arrows_walk_the_history_and_targets_show_their_tab() {
    let mut h = Harness::new();
    let mut p = ReferenceBrowser::new();
    h.frames(1, draw(&mut p));
    h.nav.reference = Some(RefTarget::Instruction(Op::Lw));
    h.frames(2, draw(&mut p));
    assert_eq!(p.tab(), RefTab::Instructions);
    let alt =
        |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::ALT };
    h.frame(vec![alt(Key::ArrowLeft)], draw(&mut p));
    assert_eq!(p.page(), &Page::Topic(0));
    h.frame(vec![alt(Key::ArrowRight)], draw(&mut p));
    assert_eq!(p.page(), &Page::Instruction(Op::Lw));
    assert_eq!(p.can_go(), (true, false));
}

/// The literal non-ASCII characters of the browser's strings draw in Sans
/// (Mono falls back to Sans for them; painted glyphs are icons).
#[test]
fn browser_strings_have_their_glyphs() {
    let h = Harness::new();
    h.ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let index = RefIndex::build();
    let mut strings: Vec<String> = vec![SEARCH_HINT.into(), "\u{2039} Back".into(), pages::next_label("x")];
    strings.extend((0..60).map(syscall_group).map(String::from));
    strings.push(breadcrumb(&index, &Page::Topic(0)));
    strings.extend(["\u{2022}".to_string(), "\u{2013}".to_string()]);
    for s in &strings {
        let missing: Vec<char> = crate::wb::text::missing_glyphs(&h.ctx, &egui::FontFamily::Proportional, s)
            .into_iter()
            .filter(|c| crate::wb::icons::glyph_icon(*c).is_none())
            .collect();
        assert!(missing.is_empty(), "{s:?} lacks {missing:?}");
    }
}
