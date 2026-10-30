//! Notifications (WN §4, SS §9): every note the shell shows, in the status
//! bar and (by the WN §4.3 policy) as a toast card.
//!
//! Transitional (CONTRACTS): a minimal [`Notifier`] that keeps status notes
//! only: no cards, no policy, no actions fired. NOTIFY implements the rules
//! (stub → NOTIFY).

use crate::breakpoint_list::BreakpointBook;
use crate::settings::Settings;
use crate::status_bar::{NOTE_SECONDS, Note};
use crate::wb::Icon;
use crate::workbench::{Stage, WorkbenchSnapshot};
use std::ops::Range;

pub use crate::status_bar::NoteKind as NoticeKind;

/// Where a notice shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    StatusOnly,
    Toast,
}

/// What an Undo toast puts back.
#[derive(Clone)]
pub enum UndoToken {
    Breakpoints(Box<BreakpointBook>),
    Layout(Box<WorkbenchSnapshot>),
    Settings(Box<Settings>),
}

/// The action button of a toast.
#[derive(Clone)]
pub enum NoticeAction {
    OpenMessages,
    Undo(UndoToken),
    Dismiss,
    Assemble,
    ShowStage(Stage),
    GoToConsole,
}

/// How long a notice lives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ttl {
    /// The kind's default.
    Default,
    Secs(f64),
    /// Until dismissed.
    Sticky,
}

/// A notice being built.
#[derive(Clone)]
pub struct NoticeBuilder {
    pub kind: NoticeKind,
    pub title: String,
    pub detail: String,
    pub surface: Surface,
    pub action: Option<NoticeAction>,
    pub ttl: Ttl,
    /// Byte ranges of `detail` shown in bold.
    pub bold: Vec<Range<usize>>,
    pub icon: Option<Icon>,
}

impl NoticeBuilder {
    pub fn new(kind: NoticeKind, title: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            detail: String::new(),
            surface: Surface::StatusOnly,
            action: None,
            ttl: Ttl::Default,
            bold: Vec::new(),
            icon: None,
        }
    }

    pub fn detail(self, d: impl Into<String>) -> Self {
        Self { detail: d.into(), ..self }
    }

    pub fn toast(self) -> Self {
        Self { surface: Surface::Toast, ..self }
    }

    pub fn status_only(self) -> Self {
        Self { surface: Surface::StatusOnly, ..self }
    }

    pub fn action(self, a: NoticeAction) -> Self {
        Self { action: Some(a), ..self }
    }

    pub fn ttl(self, t: Ttl) -> Self {
        Self { ttl: t, ..self }
    }

    pub fn bold(mut self, r: Range<usize>) -> Self {
        self.bold.push(r);
        self
    }

    pub fn icon(self, i: Icon) -> Self {
        Self { icon: Some(i), ..self }
    }
}

/// A notice shown now.
#[derive(Clone)]
pub struct Notice {
    pub id: u64,
    pub kind: NoticeKind,
    pub title: String,
    pub detail: String,
    pub surface: Surface,
    pub action: Option<NoticeAction>,
    /// Seconds it lives (`None`: sticky).
    pub ttl: Option<f64>,
    /// Seconds left.
    pub remaining: f64,
    /// `egui` time it was created.
    pub created: f64,
    pub bold: Vec<Range<usize>>,
    pub icon: Option<Icon>,
}

impl Notice {
    /// The text of the status-bar note: the title, then the detail.
    fn text(&self) -> String {
        if self.detail.is_empty() { self.title.clone() } else { format!("{} {}", self.title, self.detail) }
    }

    /// `egui` time it expires (`None`: sticky).
    fn deadline(&self) -> Option<f64> {
        self.ttl.map(|t| self.created + t)
    }
}

/// Most notices kept at once.
const MAX_NOTICES: usize = 32;

/// Keeps the notices and decides where they show.
#[derive(Default)]
pub struct Notifier {
    next_id: u64,
    notices: Vec<Notice>,
    triggered: Vec<NoticeAction>,
}

impl Notifier {
    /// A note as the shell writes it today (applies the policy: stub → NOTIFY).
    pub fn note(&mut self, now: f64, kind: NoticeKind, text: &str) -> u64 {
        // stub → NOTIFY: no policy, every note is status-only.
        self.push(now, NoticeBuilder::new(kind, text))
    }

    /// Show a notice.
    pub fn push(&mut self, now: f64, n: NoticeBuilder) -> u64 {
        self.next_id += 1;
        let ttl = match n.ttl {
            Ttl::Default => Some(NOTE_SECONDS),
            Ttl::Secs(s) => Some(s),
            Ttl::Sticky => None,
        };
        self.notices.push(Notice {
            id: self.next_id,
            kind: n.kind,
            title: n.title,
            detail: n.detail,
            surface: n.surface,
            action: n.action,
            ttl,
            remaining: ttl.unwrap_or(f64::INFINITY),
            created: now,
            bold: n.bold,
            icon: n.icon,
        });
        if self.notices.len() > MAX_NOTICES {
            self.notices.remove(0);
        }
        self.next_id
    }

    /// The note the status bar shows: the newest live notice.
    pub fn status_note(&self, now: f64) -> Option<Note> {
        let n = self.notices.iter().rev().find(|n| n.deadline().is_none_or(|d| d > now))?;
        Some(Note { text: n.text(), kind: n.kind, until: n.deadline().unwrap_or(f64::MAX) })
    }

    /// The toast cards shown now. Stub → NOTIFY: none.
    pub fn toasts(&self) -> &[Notice] {
        // stub → NOTIFY
        &[]
    }

    /// Advance time: drop expired notices (the hovered card waits).
    pub fn tick(&mut self, now: f64, hovered: Option<u64>) {
        // stub → NOTIFY: hover pauses nothing yet.
        let _ = hovered;
        for n in &mut self.notices {
            n.remaining = n.deadline().map_or(f64::INFINITY, |d| (d - now).max(0.0));
        }
        self.notices.retain(|n| n.deadline().is_none_or(|d| d > now));
    }

    /// Close a notice.
    pub fn dismiss(&mut self, id: u64) {
        self.notices.retain(|n| n.id != id);
    }

    /// The user pressed a notice's action.
    pub fn trigger(&mut self, id: u64) {
        if let Some(i) = self.notices.iter().position(|n| n.id == id) {
            let n = self.notices.remove(i);
            self.triggered.extend(n.action);
        }
    }

    /// The actions pressed since the last call.
    pub fn take_triggered(&mut self) -> Vec<NoticeAction> {
        std::mem::take(&mut self.triggered)
    }

    /// When the next notice expires, to schedule a repaint.
    pub fn next_deadline(&self, now: f64) -> Option<f64> {
        self.notices.iter().filter_map(Notice::deadline).filter(|&d| d > now).min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_show_in_the_status_bar_until_they_expire() {
        let mut n = Notifier::default();
        assert!(n.status_note(0.0).is_none());
        let first = n.note(1.0, NoticeKind::Info, "Reset");
        let second = n.push(2.0, NoticeBuilder::new(NoticeKind::Error, "Assembly failed").detail("(see Messages)"));
        assert!(second > first);
        let note = n.status_note(2.5).expect("a note");
        assert_eq!((note.text.as_str(), note.kind), ("Assembly failed (see Messages)", NoticeKind::Error));
        assert_eq!(n.next_deadline(2.5), Some(1.0 + NOTE_SECONDS));
        n.tick(2.0 + NOTE_SECONDS, None);
        assert!(n.status_note(2.0 + NOTE_SECONDS).is_none());
        assert!(n.toasts().is_empty());
        let sticky =
            n.push(10.0, NoticeBuilder::new(NoticeKind::Warning, "x").ttl(Ttl::Sticky).action(NoticeAction::Assemble));
        assert!(n.status_note(1e9).is_some());
        n.trigger(sticky);
        assert!(matches!(n.take_triggered().as_slice(), [NoticeAction::Assemble]));
        assert!(n.status_note(11.0).is_none());
    }
}
