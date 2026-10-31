//! Notifications (WN §4, SS §9): every note the shell shows, in the status
//! bar and (by the WN §4.3 policy, D3) as a toast card.
//!
//! * [`Notifier::note`] takes a note as the shell writes it and applies the
//!   policy ([`classify`]): Success, Warning and Error always become cards,
//!   Info only for the discrete events of D3; step results, breakpoint
//!   set/removed, run speed, "Running to …", "Assembled. Next: …" and the
//!   input-wait announcements stay in the status bar. The text is split into
//!   a bold title and a detail at a trailing "(see Messages)" (or
//!   " - see Messages"), else after the first ": " ([`split_note`]), and
//!   errors that point at Messages get the **Open Messages** action.
//! * Every notice, card or not, updates the status bar:
//!   [`Notifier::status_note`] is the newest one for `NOTE_SECONDS`, its
//!   text the title, a space and the detail.
//! * Cards: Info, Success and Warning live 6 s, errors until dismissed, Undo
//!   cards 10 s, session-restore cards (their own icon, or a Dismiss action)
//!   10 s. Hovering a card pauses its timer. At most [`MAX_CARDS`] show; a
//!   4th drops the oldest non-error card (with three errors, the oldest
//!   error). A notice equal to the newest card (kind and text) restarts that
//!   card instead of stacking, and the card keeps its action (or takes the
//!   new one's), so the shell's plain note and its toast for the same event
//!   (a stop in Write, an automatic assembly failure: R29) show once, with
//!   the action.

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
    /// Seconds left (as of the last tick; hovering pauses it).
    pub remaining: f64,
    /// `egui` time it was created (or restarted by an equal notice).
    pub created: f64,
    pub bold: Vec<Range<usize>>,
    pub icon: Option<Icon>,
}

impl Notice {
    /// The text of the status-bar note: the title, a space, the detail.
    pub fn text(&self) -> String {
        joined(&self.title, &self.detail)
    }

    /// Whether the action is an Undo (the Undo card style, WN §4.2).
    pub fn is_undo(&self) -> bool {
        matches!(self.action, Some(NoticeAction::Undo(_)))
    }
}

/// `title + " " + detail` (either alone when the other is empty).
fn joined(title: &str, detail: &str) -> String {
    match (title.is_empty(), detail.is_empty()) {
        (_, true) => title.to_string(),
        (true, false) => detail.to_string(),
        (false, false) => format!("{title} {detail}"),
    }
}

/// Most toast cards shown at once (WN §4.2).
pub const MAX_CARDS: usize = 3;
/// Lifetime of an Undo card (seconds, WN §4.2).
pub const UNDO_SECONDS: f64 = 10.0;
/// Lifetime of a session-restore card (seconds, WN §4.4).
pub const RESTORE_SECONDS: f64 = 10.0;
/// Notes kept for [`Notifier::status_note`] (the newest live one shows).
const MAX_NOTES: usize = 16;

/// The detail of a note that points at the Messages log.
pub const SEE_MESSAGES: &str = "(see Messages)";

/// Info notes that become cards (D3): discrete events the user asked for.
const INFO_CARDS: [&str; 6] =
    ["New file", "Paused", "Reset", "Reached the cursor line", "Paused at breakpoint", "Layout reset"];

/// Whether an Info note becomes a card (D3, WN §4.3).
fn info_is_card(text: &str) -> bool {
    INFO_CARDS.contains(&text)
        || (text.starts_with("That is line ") && text.ends_with("(an .include'd file)."))
        || text.starts_with("Restored your unsaved")
}

/// Whether a Warning note stays in the status bar: the input-wait
/// announcements (WN §4.3; the Console shows the wait itself).
fn warning_is_status_only(text: &str) -> bool {
    text.starts_with("Waiting for input:")
}

/// Split a note into its bold title and its detail (WN §4.3): a trailing
/// "(see Messages)" or " - see Messages" becomes the detail "(see Messages)";
/// otherwise the text splits after its first ": " ("Nothing to export yet:"
/// / "assemble (F3) …"); otherwise it is all title.
pub fn split_note(text: &str) -> (String, String) {
    let t = text.trim();
    if let Some(head) = t.strip_suffix(SEE_MESSAGES).map(str::trim_end).filter(|h| !h.is_empty()) {
        return (head.to_string(), SEE_MESSAGES.to_string());
    }
    for sep in [" - see Messages", " \u{2013} see Messages", " \u{2014} see Messages"] {
        let head = t.strip_suffix(sep).or_else(|| t.strip_suffix('.').and_then(|t| t.strip_suffix(sep)));
        if let Some(head) = head.map(str::trim_end).filter(|h| !h.is_empty()) {
            return (head.to_string(), SEE_MESSAGES.to_string());
        }
    }
    match t.find(": ") {
        Some(i) if !t[i + 2..].trim().is_empty() => (t[..=i].to_string(), t[i + 2..].trim_start().to_string()),
        _ => (t.to_string(), String::new()),
    }
}

/// The notice the WN §4.3 / D3 policy makes of a plain note: its surface,
/// title/detail split and action.
pub fn classify(kind: NoticeKind, text: &str) -> NoticeBuilder {
    let (title, detail) = split_note(text);
    let card = match kind {
        NoticeKind::Success | NoticeKind::Error => true,
        NoticeKind::Warning => !warning_is_status_only(text),
        NoticeKind::Info => info_is_card(text),
    };
    let n = NoticeBuilder::new(kind, title).detail(detail);
    let n = if card { n.toast() } else { n };
    if kind == NoticeKind::Error && text.contains("see Messages") { n.action(NoticeAction::OpenMessages) } else { n }
}

/// How long a notice lives (`None`: until dismissed).
fn lifetime(n: &NoticeBuilder) -> Option<f64> {
    match n.ttl {
        Ttl::Secs(s) => Some(s),
        Ttl::Sticky => None,
        Ttl::Default => match (n.kind, &n.action) {
            (NoticeKind::Error, _) => None,
            (_, Some(NoticeAction::Undo(_))) => Some(UNDO_SECONDS),
            (_, Some(NoticeAction::Dismiss)) => Some(RESTORE_SECONDS),
            _ if n.icon.is_some() => Some(RESTORE_SECONDS),
            _ => Some(NOTE_SECONDS),
        },
    }
}

/// Keeps the notices and decides where they show.
#[derive(Default)]
pub struct Notifier {
    next_id: u64,
    /// The toast cards shown now, oldest first (at most [`MAX_CARDS`]).
    cards: Vec<Notice>,
    /// Recent notices of every surface, oldest first, for the status bar
    /// (copies of cards carry no action).
    notes: Vec<Notice>,
    /// Seconds each card's timer was paused (hovered).
    paused: Vec<(u64, f64)>,
    /// The card under the pointer, as the toast layer last reported it.
    hovered: Option<u64>,
    /// The time of the last [`Notifier::tick`].
    last_tick: Option<f64>,
    /// A modal covers the toast layer: every card's timer waits
    /// ([`Notifier::hold_timers`]).
    held: bool,
    triggered: Vec<NoticeAction>,
}

impl Notifier {
    /// A note as the shell writes it; applies the D3 / WN §4.3 policy
    /// ([`classify`]: surface, title/detail split, actions).
    pub fn note(&mut self, now: f64, kind: NoticeKind, text: &str) -> u64 {
        self.push(now, classify(kind, text))
    }

    /// Show a notice. One equal to the newest card (kind and text) restarts
    /// that card instead of stacking and returns its id.
    pub fn push(&mut self, now: f64, n: NoticeBuilder) -> u64 {
        let text = joined(&n.title, &n.detail);
        if let Some(i) = self.cards.len().checked_sub(1).filter(|&i| {
            let last = &self.cards[i];
            last.kind == n.kind && last.text() == text
        }) {
            return self.restart(now, i, n);
        }
        let toast = n.surface == Surface::Toast;
        if toast {
            // The same event's plain note, given this frame, gives way to its card.
            self.notes.retain(|o| {
                !(o.surface == Surface::StatusOnly && o.created == now && o.kind == n.kind && o.text() == text)
            });
        }
        self.next_id += 1;
        let ttl = lifetime(&n);
        let notice = Notice {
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
        };
        if toast {
            self.remember(Notice { action: None, ..notice.clone() });
            self.cards.push(notice);
            self.trim_cards();
        } else {
            self.remember(notice);
        }
        self.next_id
    }

    /// A duplicate of card `i`: restart its timer. The card keeps its action
    /// (or takes the duplicate's, with its lifetime, when it has none) and
    /// becomes the newest note. A duplicate's Undo always replaces the
    /// card's: Undo puts back what the newest of the equal events removed
    /// (Clear breakpoints twice with the same count).
    fn restart(&mut self, now: f64, i: usize, n: NoticeBuilder) -> u64 {
        let ttl = lifetime(&n);
        let card = &mut self.cards[i];
        let id = card.id;
        let newer_undo = matches!(n.action, Some(NoticeAction::Undo(_)));
        if (card.action.is_none() && n.action.is_some()) || newer_undo {
            card.action = n.action;
            card.ttl = ttl;
        }
        if card.bold.is_empty() {
            card.bold = n.bold;
        }
        card.icon = card.icon.or(n.icon);
        card.created = now;
        card.remaining = card.ttl.unwrap_or(f64::INFINITY);
        let copy = Notice { action: None, ..card.clone() };
        self.paused.retain(|&(p, _)| p != id);
        self.notes.retain(|o| o.id != id);
        self.remember(copy);
        id
    }

    /// Keep a note for the status bar (the newest last).
    fn remember(&mut self, n: Notice) {
        self.notes.push(n);
        if self.notes.len() > MAX_NOTES {
            self.notes.remove(0);
        }
    }

    /// Drop cards beyond [`MAX_CARDS`]: the oldest non-error one, else the
    /// oldest error (never the card just added).
    fn trim_cards(&mut self) {
        while self.cards.len() > MAX_CARDS {
            let older = &self.cards[..self.cards.len() - 1];
            let i = older.iter().position(|c| c.kind != NoticeKind::Error).unwrap_or(0);
            let gone = self.cards.remove(i);
            self.paused.retain(|&(p, _)| p != gone.id);
        }
    }

    /// Seconds a card's timer was paused.
    fn paused_for(&self, id: u64) -> f64 {
        self.paused.iter().find(|&&(p, _)| p == id).map_or(0.0, |&(_, t)| t)
    }

    /// When a card expires (`None`: sticky).
    fn deadline(&self, card: &Notice) -> Option<f64> {
        card.ttl.map(|t| card.created + t + self.paused_for(card.id))
    }

    /// The note the status bar shows: the newest notice, for `NOTE_SECONDS`.
    pub fn status_note(&self, now: f64) -> Option<Note> {
        let n = self.notes.last().filter(|n| n.created + NOTE_SECONDS > now)?;
        Some(Note { text: n.text(), kind: n.kind, until: n.created + NOTE_SECONDS })
    }

    /// The toast cards shown now, oldest first.
    pub fn toasts(&self) -> &[Notice] {
        &self.cards
    }

    /// The toast layer saw the pointer over this card (or over none). That
    /// card's timer stays paused, whatever later ticks are given, until the
    /// layer reports another card or none.
    pub fn set_hovered(&mut self, id: Option<u64>) {
        self.hovered = id;
    }

    /// The card under the pointer, as last reported.
    #[cfg(test)]
    pub fn hovered(&self) -> Option<u64> {
        self.hovered
    }

    /// The time of the last [`Notifier::tick`] (`None` before the first).
    #[cfg(test)]
    pub fn last_tick(&self) -> Option<f64> {
        self.last_tick
    }

    /// While `on`, every card's timer waits, as a hovered card's does: the
    /// shell holds them while a modal window covers the toast layer, so a
    /// card shown under it (the session-restore cards under Welcome, the
    /// Undo card of Settings ▸ Restore defaults) lives its full time once
    /// the modal closes (SS §9.5, R70, R75).
    pub fn hold_timers(&mut self, on: bool) {
        self.held = on;
    }

    /// Advance time: drop expired cards and old notes. The `hovered` card
    /// (or the one the toast layer reported, [`Notifier::set_hovered`])
    /// waits: its timer does not run. While held ([`Notifier::hold_timers`])
    /// no card's timer runs.
    pub fn tick(&mut self, now: f64, hovered: Option<u64>) {
        let hovered = hovered.or(self.hovered);
        let dt = self.last_tick.map_or(0.0, |t| (now - t).max(0.0));
        self.last_tick = Some(self.last_tick.map_or(now, |t| t.max(now)));
        let timed = |c: &&Notice| c.ttl.is_some();
        let waiting: Vec<u64> = if self.held {
            self.cards.iter().filter(timed).map(|c| c.id).collect()
        } else {
            self.cards.iter().filter(timed).filter(|c| Some(c.id) == hovered).map(|c| c.id).collect()
        };
        for id in waiting {
            match self.paused.iter_mut().find(|(p, _)| *p == id) {
                Some((_, t)) => *t += dt,
                None => self.paused.push((id, dt)),
            }
        }
        let deadlines: Vec<Option<f64>> = self.cards.iter().map(|c| self.deadline(c)).collect();
        for (card, deadline) in self.cards.iter_mut().zip(&deadlines) {
            card.remaining = deadline.map_or(f64::INFINITY, |d| (d - now).max(0.0));
        }
        let mut deadlines = deadlines.into_iter();
        self.cards.retain(|_| deadlines.next().flatten().is_none_or(|d| d > now));
        let live: Vec<u64> = self.cards.iter().map(|c| c.id).collect();
        self.paused.retain(|(p, _)| live.contains(p));
        self.notes.retain(|n| n.created + NOTE_SECONDS > now || live.contains(&n.id));
    }

    /// Close a notice (its card and its status note).
    pub fn dismiss(&mut self, id: u64) {
        self.cards.retain(|n| n.id != id);
        self.notes.retain(|n| n.id != id);
        self.paused.retain(|&(p, _)| p != id);
    }

    /// The user pressed a notice's action: it runs (see
    /// [`Notifier::take_triggered`]) and the notice closes. Only a card still
    /// shown, or a note that never was a card, has an action to run (an
    /// expired Undo card cannot be undone).
    pub fn trigger(&mut self, id: u64) {
        let action = match self.cards.iter().position(|n| n.id == id) {
            Some(i) => self.cards.remove(i).action,
            None => self
                .notes
                .iter()
                .find(|n| n.id == id && n.surface == Surface::StatusOnly)
                .and_then(|n| n.action.clone()),
        };
        self.dismiss(id);
        self.triggered.extend(action);
    }

    /// The actions pressed since the last call.
    pub fn take_triggered(&mut self) -> Vec<NoticeAction> {
        std::mem::take(&mut self.triggered)
    }

    /// When the next card expires or the status note ends, to schedule a repaint.
    pub fn next_deadline(&self, now: f64) -> Option<f64> {
        let note = self.notes.last().map(|n| n.created + NOTE_SECONDS);
        self.cards.iter().filter_map(|c| self.deadline(c)).chain(note).filter(|&d| d > now).min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests;
