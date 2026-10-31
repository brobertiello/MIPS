//! FINISH (wave 10b, R89): the one warning count when only lints warn.

use super::*;
use crate::assemble_stage::{self, BuildState, build_state};
use crate::panels::report;
use crate::status_bar::StatusRole;
use crate::wb::Tone;
use std::time::SystemTime;

/// An unused data label is a lint, not an assembler warning: every surface
/// counts it (one count, R89), but the build keeps the ok look (WA §2.4,
/// board WbAssemble: green ● ASSEMBLED with "0 ERRORS · 1 WARNING").
#[test]
fn lint_warnings_alone_are_counted_but_keep_the_ok_look() {
    let mut h = Harness::with_source(&format!("{PROGRAM}        .data\nunused: .word 7\n"));
    h.act(Action::Assemble);
    let build = h.app.doc.last_build.clone().expect("a build");
    assert_eq!(build.warning_count(), 0, "the assembler did not warn");
    let state = build_state(&h.app.doc, &h.app.shell.frame_ui);
    assert_eq!(state, BuildState::Ok { warnings: 1 });
    assert_eq!(h.app.doc.problems().warnings, 1, "Problems counts the lint too");
    assert!(!assemble_stage::warned(&h.app.doc, &h.app.shell.frame_ui));

    let inputs = h.app.stage_inputs(SystemTime::now());
    let header = assemble_stage::header(&inputs);
    assert_eq!(header.hint.as_ref().map(|(_, tone)| *tone), Some(Tone::Muted), "{:?}", header.hint);
    let status = assemble_stage::status(&inputs);
    let lead = status.lead.expect("a lead");
    assert_eq!((lead.text.as_str(), lead.role), ("ASSEMBLED", StatusRole::Ok));
    let items: Vec<&str> = status.items.iter().map(|i| i.text.as_str()).collect();
    assert!(items.contains(&"0 ERRORS \u{b7} 1 WARNING"), "{items:?}");
    // No ▲ badge on the Report tab without assembler warnings.
    assert_eq!(report::badge_for(state, build.warning_count()), None);
}
