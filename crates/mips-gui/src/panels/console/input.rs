//! What the console input line expects, and validation of typed values
//! before they are handed to a waiting `read_int` / `read_float` /
//! `read_double` syscall (so a typo shows a friendly inline message instead
//! of crashing the program with "invalid integer input").
//!
//! Whether a line is accepted is decided by the syscalls' own parsers
//! ([`syscalls::parse_int`], [`syscalls::parse_f32`], [`syscalls::parse_f64`]),
//! so the console accepts exactly what the program will; this module only
//! adds the explanation when a line is rejected: a short note for the input
//! bar and the long text for its tooltip ([`InputError`], RB §9.5).
//!
//! It also decides how the input bar looks ([`bar_state`], the RB §9.4
//! table), so those rules are tested without drawing.

use crate::run_loop::group_thousands;
use crate::run_state::{GoalInfo, GoalKind};
use crate::wb::input::FieldState;
use mips_core::IoRequest;
use mips_core::syscalls;
use std::time::Duration;

/// How the console input line behaves at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    /// No read is pending: text typed now is buffered for later reads.
    TypeAhead,
    /// Syscall 5 is waiting for an integer line.
    Int,
    /// Syscall 6 is waiting for a float line.
    Float,
    /// Syscall 7 is waiting for a double line.
    Double,
    /// Syscall 8 is waiting for a line; at most `max_len - 1` characters are stored.
    Str { max_len: u32 },
    /// Syscall 12 is waiting for a single character (sent as soon as it is typed).
    Char,
    /// Syscall 14 on stdin is waiting for a line.
    File,
}

impl InputMode {
    /// The mode for the machine's pending request. `None` (nothing pending)
    /// and dialog requests (answered in a dialog window, not the console)
    /// both mean type-ahead.
    pub fn from_request(req: Option<&IoRequest>) -> InputMode {
        match req {
            Some(IoRequest::ReadInt) => InputMode::Int,
            Some(IoRequest::ReadFloat) => InputMode::Float,
            Some(IoRequest::ReadDouble) => InputMode::Double,
            Some(IoRequest::ReadString { max_len }) => InputMode::Str { max_len: *max_len },
            Some(IoRequest::ReadChar) => InputMode::Char,
            Some(IoRequest::ReadFile) => InputMode::File,
            _ => InputMode::TypeAhead,
        }
    }

    /// Whether the program is blocked waiting for this input.
    pub fn is_waiting(self) -> bool {
        self != InputMode::TypeAhead
    }
}

/// Why a line was rejected: `short` for the input bar's note (shown after
/// "✕ "), `long` for its tooltip and error logs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError {
    pub short: String,
    pub long: String,
}

impl InputError {
    pub fn new(short: impl Into<String>, long: impl Into<String>) -> Self {
        Self { short: short.into(), long: long.into() }
    }
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.long)
    }
}

/// Check a line before submitting it in `mode`. `Err` says what is expected.
pub fn validate(mode: InputMode, text: &str) -> Result<(), InputError> {
    match mode {
        InputMode::Int => validate_int(text),
        InputMode::Float => validate_float(text, "a float", |t| syscalls::parse_f32(t).is_some()),
        InputMode::Double => validate_float(text, "a double", |t| syscalls::parse_f64(t).is_some()),
        InputMode::TypeAhead | InputMode::Str { .. } | InputMode::Char | InputMode::File => Ok(()),
    }
}

/// An integer exactly as `read_int` ([`syscalls::parse_int`]) accepts it:
/// optional sign and decimal digits in the 32-bit signed range, or `0x`
/// followed by up to 32 bits of hex digits.
pub fn validate_int(text: &str) -> Result<(), InputError> {
    if syscalls::parse_int(text).is_some() {
        return Ok(());
    }
    // Rejected: explain why.
    let t = text.trim();
    if t.is_empty() {
        return Err(InputError::new(
            "Type a whole number, e.g. 42",
            "Type an integer (for example 42, -7 or 0x1F), then press Enter.",
        ));
    }
    let unsigned = t.strip_prefix(['+', '-']).unwrap_or(t);
    if let Some(hex) = unsigned.strip_prefix("0x").or_else(|| unsigned.strip_prefix("0X")) {
        if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(InputError::new(
                "Too big for 32 bits (max 0xFFFFFFFF)",
                format!("\"{t}\" does not fit in 32 bits (the largest is 0xFFFFFFFF)."),
            ));
        }
        return Err(InputError::new(
            "Not valid hex — use 0-9 and a-f after 0x",
            format!("\"{t}\" is not a valid hexadecimal number: use digits 0-9 and a-f after 0x."),
        ));
    }
    if !unsigned.is_empty() && unsigned.chars().all(|c| c.is_ascii_digit()) {
        return Err(InputError::new(
            format!("Out of range: {} to {}", i32::MIN, i32::MAX),
            format!("{t} is out of range: read_int accepts {} to {}.", i32::MIN, i32::MAX),
        ));
    }
    Err(InputError::new(
        "Not a whole number — try 42 or -7",
        format!("\"{t}\" is not an integer. Type a whole number such as 42, -7 or 0x1F."),
    ))
}

/// A floating-point number as the waiting syscall's parser (`accepts`) takes
/// it: decimal (`3.14`, `-2.5e-3`, `7`, `.5`), `Infinity` or `NaN`.
fn validate_float(text: &str, what: &str, accepts: impl Fn(&str) -> bool) -> Result<(), InputError> {
    if accepts(text) {
        return Ok(());
    }
    let t = text.trim();
    let long = format!("\"{t}\" is not a number. Type {what} such as 3.14, -2.5e-3 or 7.");
    if t.is_empty() {
        Err(InputError::new(
            "Type a number, e.g. 3.14",
            format!("Type {what} (for example 3.14, -2.5e-3 or 7), then press Enter."),
        ))
    } else if t.contains(',') {
        let dotted = t.replace(',', ".");
        Err(InputError::new(
            format!("Use a dot: {dotted} (a comma isn\u{2019}t a decimal point)"),
            format!("{long} Write the decimal point as a dot: {dotted}"),
        ))
    } else {
        Err(InputError::new("Not a number — try 3.14 or -2.5e-3", long))
    }
}

/// The note while `read_string` waits and the line fits:
/// `Enter sends · up to 19 chars ($a1 = 20 incl. NUL)`.
pub fn string_room_note(max_len: u32) -> String {
    let room = u64::from(max_len.saturating_sub(1));
    format!("Enter sends · up to {} chars ($a1 = {} incl. NUL)", group_thousands(room), group_thousands(max_len.into()))
}

/// The live warning when a `read_string` line is longer than what will be
/// stored: `21 chars · only 19 fit ($a1 = 20 incl. NUL) — the rest is cut`.
/// Characters are counted, not bytes: the syscall stores one Latin-1 byte
/// per character (MARS semantics, at most `max_len - 1` of them).
pub fn string_length_hint(text: &str, max_len: u32) -> Option<String> {
    let room = max_len.saturating_sub(1) as usize;
    let n = text.chars().count();
    (n > room).then(|| {
        format!(
            "{} chars · only {} fit ($a1 = {} incl. NUL) — the rest is cut",
            group_thousands(n as u64),
            group_thousands(room as u64),
            group_thousands(max_len.into())
        )
    })
}

/// Make control characters visible, for showing buffered input:
/// newline as `↵`, tab as `⇥` (both glyphs exist in the monospace font).
pub fn visible_input(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' => '↵',
            '\t' => '⇥',
            c if c.is_control() => '·',
            c => c,
        })
        .collect()
}

// ---------------------------------------------------------------- input bar (RB §9.3, §9.4)

/// Placeholder while nothing waits.
pub const HINT_TYPE_AHEAD: &str = "Type ahead — used by the next read syscall";
/// Placeholder while `read_char` waits.
pub const HINT_CHAR: &str = "Press one key — it\u{2019}s sent at once, no Enter needed";
/// Placeholder once the program finished.
pub const HINT_FINISHED: &str = "Program finished — Reset (F12) to run again";
/// Placeholder once the program stopped with an error.
pub const HINT_STOPPED: &str = "Program stopped — Reset (F12) to run again";
/// Placeholder with no program loaded.
pub const HINT_NO_PROGRAM: &str = "No program loaded — assemble one first (F3)";
/// Note while a line read waits.
pub const NOTE_WAITING: &str = "Enter sends · program is waiting";
/// Note while `read_char` waits.
pub const NOTE_CHAR: &str = "the key goes straight to $v0";
/// Note when nothing waits and nothing is queued.
pub const NOTE_NOTHING: &str = "nothing is waiting yet";
/// Note while a dialog (syscalls 50–59) waits.
pub const NOTE_DIALOG: &str = "answer the dialog window first";
/// Characters of queued pasted lines the note lists before "…".
const QUEUE_LIST_CHARS: usize = 24;

/// The label before the field.
pub fn label(mode: InputMode) -> &'static str {
    match mode {
        InputMode::Int => "read_int ▸",
        InputMode::Float => "read_float ▸",
        InputMode::Double => "read_double ▸",
        InputMode::Str { .. } => "read_string ▸",
        InputMode::Char => "read_char ▸",
        InputMode::File => "read (fd 0) ▸",
        InputMode::TypeAhead => "Input ▸",
    }
}

/// Where the program stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramState {
    NotLoaded,
    /// Loaded and not halted (running, paused or waiting).
    Live,
    Finished,
    Stopped,
}

/// The bar's fill: `hi_bg`, `error_bg`, `panel` or `raised`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarFill {
    Waiting,
    Error,
    Panel,
    Disabled,
}

/// The note's colour: `hi_ink`, `warn`, `error`, `muted` or `faint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteTone {
    Waiting,
    Warn,
    Error,
    Muted,
    Faint,
}

/// What clicking the note opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteClick {
    None,
    /// The pasted lines held for later reads.
    PasteQueue,
    /// The program's buffered (type-ahead) input.
    Buffered,
}

/// What the bar depends on.
#[derive(Clone, Copy, Debug)]
pub struct BarInputs<'a> {
    pub program: ProgramState,
    /// The console read that waits (`TypeAhead`: none).
    pub mode: InputMode,
    /// A dialog (syscalls 50–59) waits.
    pub dialog: bool,
    pub typed: &'a str,
    pub error: Option<&'a InputError>,
    /// Pasted lines held for later reads.
    pub queue: &'a [String],
    /// Lines in the program's input buffer.
    pub queued_lines: usize,
    pub sleep_left: Option<Duration>,
    pub goal: Option<&'a GoalInfo>,
}

/// How the bar looks.
#[derive(Clone, Debug, PartialEq)]
pub struct BarState {
    pub fill: BarFill,
    pub field: FieldState,
    pub label: &'static str,
    pub hint: &'static str,
    /// Empty: no note.
    pub note: String,
    pub tone: NoteTone,
    /// The note's tooltip when it says more than the note.
    pub tip: Option<String>,
    pub click: NoteClick,
}

/// The first row of the RB §9.4 table that matches.
pub fn bar_state(i: &BarInputs) -> BarState {
    let off = |hint| BarState {
        fill: BarFill::Disabled,
        field: FieldState::Disabled,
        label: label(InputMode::TypeAhead),
        hint,
        note: String::new(),
        tone: NoteTone::Faint,
        tip: None,
        click: NoteClick::None,
    };
    match i.program {
        ProgramState::NotLoaded => return off(HINT_NO_PROGRAM),
        ProgramState::Finished => return off(HINT_FINISHED),
        ProgramState::Stopped => return off(HINT_STOPPED),
        ProgramState::Live => {}
    }
    if i.mode.is_waiting() {
        let mut st = BarState {
            fill: BarFill::Waiting,
            field: FieldState::Waiting,
            label: label(i.mode),
            hint: "",
            note: NOTE_WAITING.into(),
            tone: NoteTone::Waiting,
            tip: None,
            click: NoteClick::None,
        };
        if let Some(e) = i.error {
            st.fill = BarFill::Error;
            st.field = FieldState::Error;
            st.note = format!("✕ {}", e.short);
            st.tone = NoteTone::Error;
            st.tip = Some(e.long.clone());
        } else if !i.queue.is_empty() {
            st.note = paste_note(i.queue);
            st.click = NoteClick::PasteQueue;
            st.tip = Some("Click to see the queued lines. Enter sends them after this line; Esc drops them.".into());
        } else if let InputMode::Str { max_len } = i.mode {
            match string_length_hint(i.typed, max_len) {
                Some(hint) => {
                    st.field = FieldState::Warn;
                    st.note = hint;
                    st.tone = NoteTone::Warn;
                }
                None => st.note = string_room_note(max_len),
            }
        } else if i.mode == InputMode::Char {
            st.hint = HINT_CHAR;
            st.note = NOTE_CHAR.into();
        }
        return st;
    }
    let mut st = BarState {
        fill: BarFill::Panel,
        field: FieldState::Normal,
        label: label(InputMode::TypeAhead),
        hint: HINT_TYPE_AHEAD,
        note: NOTE_NOTHING.into(),
        tone: NoteTone::Muted,
        tip: None,
        click: NoteClick::None,
    };
    if i.dialog {
        st.note = NOTE_DIALOG.into();
    } else if let Some(left) = i.sleep_left {
        st.note = format!("◔ program is sleeping (syscall 32) · {} ms left", group_thousands(left.as_millis() as u64));
    } else if i.queued_lines > 0 {
        let n = i.queued_lines;
        st.note = format!(
            "queued · {} line{} waiting for the next read",
            group_thousands(n as u64),
            if n == 1 { "" } else { "s" }
        );
        st.click = NoteClick::Buffered;
        st.tip = Some("Click to see the queued input or discard it.".into());
    } else if let Some(goal) = i.goal {
        st.note = format!("{} · nothing is waiting", goal_text(goal));
    } else {
        st.tone = NoteTone::Faint;
    }
    st
}

/// `pasted 4 lines · 3, 4, 5 queued for later reads ⟳`.
fn paste_note(queue: &[String]) -> String {
    let mut list = String::new();
    for (k, line) in queue.iter().enumerate() {
        if k > 0 {
            list.push_str(", ");
        }
        list.push_str(&visible_input(line));
        if list.chars().count() > QUEUE_LIST_CHARS {
            list = list.chars().take(QUEUE_LIST_CHARS).collect::<String>() + "…";
            break;
        }
    }
    format!("pasted {} lines · {list} queued for later reads ⟳", group_thousands(queue.len() as u64 + 1))
}

/// What a running goal is doing: `⮩ stepping over jal msort`.
fn goal_text(goal: &GoalInfo) -> String {
    match goal.kind {
        GoalKind::Over => format!("⮩ stepping over {}", goal.from_text),
        GoalKind::Out => format!("⮪ stepping out of {}", goal.func.as_deref().unwrap_or(&goal.from_text)),
        GoalKind::RunTo => format!("running to {}", goal.from_text),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_from_requests() {
        assert_eq!(InputMode::from_request(None), InputMode::TypeAhead);
        assert_eq!(InputMode::from_request(Some(&IoRequest::ReadInt)), InputMode::Int);
        assert_eq!(InputMode::from_request(Some(&IoRequest::ReadChar)), InputMode::Char);
        assert_eq!(InputMode::from_request(Some(&IoRequest::ReadString { max_len: 8 })), InputMode::Str { max_len: 8 });
        // Dialogs are answered elsewhere, so the console only buffers.
        let dialog = IoRequest::Confirm { message: "Sure?".into() };
        assert_eq!(InputMode::from_request(Some(&dialog)), InputMode::TypeAhead);
        assert!(!InputMode::TypeAhead.is_waiting());
        assert!(InputMode::Float.is_waiting());
    }

    /// Lines worth checking against both the console and the syscalls.
    const SAMPLES: &[&str] = &[
        "",
        " ",
        "42",
        "  -7 ",
        "+3",
        "0",
        "-0",
        "2147483647",
        "-2147483648",
        "2147483648",
        "-2147483649",
        "99999999999999999999999",
        "0x1F",
        "0XffffFFFF",
        "0x00000000ff",
        "-0x1F",
        "+0x10",
        "0x100000000",
        "0x",
        "0xg1",
        "abc",
        "4.5",
        "12a",
        "-",
        "--3",
        "1 2",
        "3.14",
        "-2.5e-3",
        "7",
        " 1e10 ",
        "1e40",
        "inf",
        "-Infinity",
        "NaN",
        ".5",
        "+2.",
        "1.5f",
        "2d",
        "1.2.3",
        "1,5",
        "0x10",
        "infinity",
        "e5",
        "1e",
    ];

    #[test]
    fn integers_are_accepted_exactly_as_read_int_does() {
        for text in SAMPLES {
            assert_eq!(
                validate(InputMode::Int, text).is_ok(),
                syscalls::parse_int(text).is_some(),
                "console and read_int disagree on {text:?}"
            );
        }
        for ok in ["42", "  -7 ", "+3", "2147483647", "-2147483648", "0x1F", "0XffffFFFF", "-0x1F"] {
            assert!(validate_int(ok).is_ok(), "{ok} should be accepted");
        }
        for bad in ["", "abc", "4.5", "12a", "-", "0x", "0xg1", "--3", "1 2"] {
            assert!(validate_int(bad).is_err(), "{bad} should be rejected");
        }
        assert!(validate_int("").unwrap_err().long.contains("Type an integer"));
        assert!(validate_int("2147483648").unwrap_err().long.contains("out of range"));
        assert!(validate_int("99999999999999999999999").unwrap_err().long.contains("out of range"));
        assert!(validate_int("0x100000000").unwrap_err().long.contains("32 bits"));
        assert!(validate_int("0xg1").unwrap_err().long.contains("hexadecimal"));
        assert!(validate_int("4.5").unwrap_err().long.contains("not an integer"));
        // The short texts of RB §9.5.
        let short = |t: &str| validate_int(t).unwrap_err().short;
        assert_eq!(short(""), "Type a whole number, e.g. 42");
        assert_eq!(short("0xg1"), "Not valid hex — use 0-9 and a-f after 0x");
        assert_eq!(short("0x100000000"), "Too big for 32 bits (max 0xFFFFFFFF)");
        assert_eq!(short("2147483648"), "Out of range: -2147483648 to 2147483647");
        assert_eq!(short("12abc"), "Not a whole number — try 42 or -7");
        let e = validate_int("12abc").unwrap_err();
        assert_eq!(e.to_string(), e.long);
    }

    #[test]
    fn floats_are_accepted_exactly_as_read_float_and_read_double_do() {
        for text in SAMPLES {
            assert_eq!(
                validate(InputMode::Float, text).is_ok(),
                syscalls::parse_f32(text).is_some(),
                "console and read_float disagree on {text:?}"
            );
            assert_eq!(
                validate(InputMode::Double, text).is_ok(),
                syscalls::parse_f64(text).is_some(),
                "console and read_double disagree on {text:?}"
            );
        }
        // Java-style suffixes, as MARS accepts them.
        assert!(validate(InputMode::Float, "1.5f").is_ok());
        assert!(validate(InputMode::Double, "2d").is_ok());
        for bad in ["", "abc", "1.2.3", "1,5", "0x10"] {
            assert!(validate(InputMode::Float, bad).is_err(), "{bad} should be rejected");
        }
        assert!(validate(InputMode::Float, " ").unwrap_err().long.contains("Type a float"));
        assert!(validate(InputMode::Double, "x").unwrap_err().long.contains("a double"));
        let short = |m, t: &str| validate(m, t).unwrap_err().short;
        assert_eq!(short(InputMode::Float, "3,14"), "Use a dot: 3.14 (a comma isn\u{2019}t a decimal point)");
        assert_eq!(short(InputMode::Double, ""), "Type a number, e.g. 3.14");
        assert_eq!(short(InputMode::Float, "abc"), "Not a number — try 3.14 or -2.5e-3");
    }

    #[test]
    fn other_modes_accept_anything() {
        assert!(validate(InputMode::Str { max_len: 4 }, "anything at all").is_ok());
        assert!(validate(InputMode::TypeAhead, "x").is_ok());
        assert!(validate(InputMode::File, "").is_ok());
    }

    #[test]
    fn string_hints() {
        assert_eq!(string_length_hint("abc", 10), None);
        assert_eq!(string_length_hint("abcdefghi", 10), None);
        assert_eq!(
            string_length_hint("abcdefghij", 10).unwrap(),
            "10 chars · only 9 fit ($a1 = 10 incl. NUL) — the rest is cut"
        );
        assert_eq!(
            string_length_hint("Ana María Gómez-López", 20).unwrap(),
            "21 chars · only 19 fit ($a1 = 20 incl. NUL) — the rest is cut"
        );
        assert!(string_length_hint("x", 1).is_some());
        // read_string stores one Latin-1 byte per character: "héllo" fits in 5.
        assert_eq!(string_length_hint("héllo", 6), None);
        assert!(string_length_hint("héllo!", 6).is_some());
        assert_eq!(string_room_note(20), "Enter sends · up to 19 chars ($a1 = 20 incl. NUL)");
    }

    #[test]
    fn visible_control_characters() {
        assert_eq!(visible_input("12\nab\t"), "12↵ab⇥");
    }

    fn inputs(program: ProgramState, mode: InputMode) -> BarInputs<'static> {
        BarInputs {
            program,
            mode,
            dialog: false,
            typed: "",
            error: None,
            queue: &[],
            queued_lines: 0,
            sleep_left: None,
            goal: None,
        }
    }

    #[test]
    fn the_bar_follows_the_state_table() {
        use ProgramState::*;
        let st = bar_state(&inputs(Live, InputMode::Int));
        assert_eq!(
            (st.fill, st.field, st.label, st.note.as_str(), st.tone),
            (BarFill::Waiting, FieldState::Waiting, "read_int ▸", NOTE_WAITING, NoteTone::Waiting)
        );
        let st = bar_state(&inputs(Live, InputMode::Char));
        assert_eq!((st.hint, st.note.as_str()), (HINT_CHAR, NOTE_CHAR));
        let st = bar_state(&inputs(Live, InputMode::Str { max_len: 20 }));
        assert_eq!(st.note, "Enter sends · up to 19 chars ($a1 = 20 incl. NUL)");
        let long_name = BarInputs { typed: "Ana María Gómez-López", ..inputs(Live, InputMode::Str { max_len: 20 }) };
        let st = bar_state(&long_name);
        assert_eq!((st.field, st.tone, st.fill), (FieldState::Warn, NoteTone::Warn, BarFill::Waiting));
        // An invalid line wins over the waiting rows.
        let error = validate(InputMode::Float, "3,14").unwrap_err();
        let st = bar_state(&BarInputs { error: Some(&error), ..inputs(Live, InputMode::Float) });
        assert_eq!(
            (st.fill, st.field, st.label, st.tone),
            (BarFill::Error, FieldState::Error, "read_float ▸", NoteTone::Error)
        );
        assert_eq!(st.note, "✕ Use a dot: 3.14 (a comma isn\u{2019}t a decimal point)");
        assert_eq!(st.tip.as_deref(), Some(error.long.as_str()));
        // Pasted lines held for later reads.
        let queue = ["3".to_string(), "4".into(), "5".into()];
        let st = bar_state(&BarInputs { queue: &queue, ..inputs(Live, InputMode::Int) });
        assert_eq!(st.note, "pasted 4 lines · 3, 4, 5 queued for later reads ⟳");
        assert_eq!(st.click, NoteClick::PasteQueue);
        let long: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
        assert!(bar_state(&BarInputs { queue: &long, ..inputs(Live, InputMode::Int) }).note.contains('…'));
        // Nothing waiting.
        let st = bar_state(&inputs(Live, InputMode::TypeAhead));
        assert_eq!(
            (st.fill, st.field, st.label, st.hint),
            (BarFill::Panel, FieldState::Normal, "Input ▸", HINT_TYPE_AHEAD)
        );
        assert_eq!((st.note.as_str(), st.tone), (NOTE_NOTHING, NoteTone::Faint));
        let st = bar_state(&BarInputs { queued_lines: 1, ..inputs(Live, InputMode::TypeAhead) });
        assert_eq!(st.note, "queued · 1 line waiting for the next read");
        assert_eq!((st.tone, st.click), (NoteTone::Muted, NoteClick::Buffered));
        let sleeping = BarInputs { sleep_left: Some(Duration::from_millis(312)), ..inputs(Live, InputMode::TypeAhead) };
        assert_eq!(bar_state(&sleeping).note, "◔ program is sleeping (syscall 32) · 312 ms left");
        let st = bar_state(&BarInputs { dialog: true, ..inputs(Live, InputMode::TypeAhead) });
        assert_eq!(st.note, NOTE_DIALOG);
        let goal = GoalInfo {
            kind: GoalKind::Over,
            from: 0x0040_0000,
            from_text: "jal msort".into(),
            func: Some("msort".into()),
            start_count: 0,
            from_main: false,
            call_depth: 0,
        };
        let st = bar_state(&BarInputs { goal: Some(&goal), ..inputs(Live, InputMode::TypeAhead) });
        assert_eq!(st.note, "⮩ stepping over jal msort · nothing is waiting");
        let out = GoalInfo { kind: GoalKind::Out, ..goal.clone() };
        assert_eq!(goal_text(&out), "⮪ stepping out of msort");
        let to = GoalInfo { kind: GoalKind::RunTo, from_text: "line 12".into(), ..goal };
        assert_eq!(goal_text(&to), "running to line 12");
        // Finished, stopped, nothing loaded: a disabled field and no note.
        for (program, hint) in [(Finished, HINT_FINISHED), (Stopped, HINT_STOPPED), (NotLoaded, HINT_NO_PROGRAM)] {
            let st = bar_state(&inputs(program, InputMode::TypeAhead));
            assert_eq!(
                (st.fill, st.field, st.hint, st.note.as_str()),
                (BarFill::Disabled, FieldState::Disabled, hint, "")
            );
        }
        assert_eq!(label(InputMode::File), "read (fd 0) ▸");
        assert_eq!(label(InputMode::Double), "read_double ▸");
    }
}
