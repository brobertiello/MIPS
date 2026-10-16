//! Command-line parsing (by hand, std only) and the help texts.

use std::path::PathBuf;

/// Instruction limit for `run` when `--max-steps` is not given.
pub const DEFAULT_MAX_STEPS: u64 = 50_000_000;

/// What the user asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Run(RunArgs),
    Asm(AsmArgs),
    Help(HelpTopic),
    Version,
}

/// Which help page to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpTopic {
    General,
    Run,
    Asm,
}

/// Where the program's console input comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputArg {
    /// `--input TEXT` (with `\n`-style escapes still unprocessed).
    Text(String),
    /// `--input-file PATH`.
    File(PathBuf),
}

/// Options of `mips-cli run`.
#[derive(Clone, Debug, PartialEq)]
pub struct RunArgs {
    pub file: PathBuf,
    pub delay_slots: bool,
    pub start_at_main: bool,
    pub max_steps: u64,
    pub input: Option<InputArg>,
    pub seed: Option<u64>,
    pub regs: bool,
    pub stats: bool,
    pub trace: bool,
    pub self_modifying: bool,
    pub allow_pseudo: bool,
    pub quiet: bool,
    /// Copy consumed input that is not typed at a terminal into standard
    /// output (off with `--no-echo`).
    pub echo: bool,
}

impl RunArgs {
    fn new(file: PathBuf) -> Self {
        Self {
            file,
            delay_slots: false,
            start_at_main: true,
            max_steps: DEFAULT_MAX_STEPS,
            input: None,
            seed: None,
            regs: false,
            stats: false,
            trace: false,
            self_modifying: false,
            allow_pseudo: true,
            quiet: false,
            echo: true,
        }
    }
}

/// Output format of `mips-cli asm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsmFormat {
    /// One 8-digit hex word per line (the `.text` segment).
    Hex,
    /// One 32-digit binary word per line (the `.text` segment).
    Bin,
    /// Addresses, machine code, disassembly, source, data and symbols.
    Listing,
}

/// Options of `mips-cli asm`.
#[derive(Clone, Debug, PartialEq)]
pub struct AsmArgs {
    pub file: PathBuf,
    pub format: AsmFormat,
    pub delay_slots: bool,
    pub allow_pseudo: bool,
}

/// A command line that cannot be understood; the message says why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError(pub String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

const RUN_FLAGS: &[&str] =
    &["delay-slots", "no-main", "regs", "stats", "trace", "self-modifying", "no-pseudo", "no-echo", "quiet", "help"];
const RUN_VALUES: &[&str] = &["input", "input-file", "max-steps", "seed"];
const ASM_FLAGS: &[&str] = &["delay-slots", "no-pseudo", "help"];
const ASM_VALUES: &[&str] = &["format"];

/// Parse the arguments after the program name.
pub fn parse(args: &[String]) -> Result<Command, UsageError> {
    let Some(first) = args.first() else {
        return Err(UsageError("no command given".into()));
    };
    match first.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help(match args.get(1).map(String::as_str) {
            None => HelpTopic::General,
            Some("run") => HelpTopic::Run,
            Some("asm") => HelpTopic::Asm,
            Some(other) => return Err(UsageError(format!("there is no help topic `{other}` (try `run` or `asm`)"))),
        })),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "run" => parse_run(&args[1..]),
        "asm" => parse_asm(&args[1..]),
        // `mips-cli prog.asm --trace` is short for `mips-cli run prog.asm --trace`.
        other if other.starts_with('-') || looks_like_source_file(other) => parse_run(args),
        other => Err(UsageError(format!("unknown command `{other}` (expected `run`, `asm` or `help`)"))),
    }
}

fn looks_like_source_file(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    [".asm", ".s", ".mips"].iter().any(|ext| lower.ends_with(ext))
}

/// One parsed `--name[=value]` option, or a positional argument.
enum Arg {
    Flag(String),
    Value(String, String),
    Positional(String),
}

/// Split arguments into flags, options with values and positionals,
/// validating option names against the allowed lists.
fn tokenize(args: &[String], flags: &[&str], values: &[&str]) -> Result<Vec<Arg>, UsageError> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut only_positional = false;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if only_positional || arg == "-" || !arg.starts_with('-') {
            out.push(Arg::Positional(arg.clone()));
            continue;
        }
        if arg == "--" {
            only_positional = true;
            continue;
        }
        let (name, inline) = match arg.strip_prefix("--") {
            Some(body) => match body.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (body.to_string(), None),
            },
            None => match arg.as_str() {
                "-h" => ("help".to_string(), None),
                "-q" if flags.contains(&"quiet") => ("quiet".to_string(), None),
                _ => return Err(UsageError(format!("unknown option `{arg}`{}", suggest(arg, flags, values)))),
            },
        };
        if flags.contains(&name.as_str()) {
            if inline.is_some() {
                return Err(UsageError(format!("--{name} does not take a value")));
            }
            out.push(Arg::Flag(name));
        } else if values.contains(&name.as_str()) {
            let value = match inline {
                Some(v) => v,
                None if i < args.len() => {
                    i += 1;
                    args[i - 1].clone()
                }
                None => return Err(UsageError(format!("--{name} needs a value"))),
            };
            out.push(Arg::Value(name, value));
        } else {
            return Err(UsageError(format!("unknown option `{arg}`{}", suggest(arg, flags, values))));
        }
    }
    Ok(out)
}

/// " (did you mean `--x`?)" for a near miss, or "".
fn suggest(arg: &str, flags: &[&str], values: &[&str]) -> String {
    let typed = arg.trim_start_matches('-').split('=').next().unwrap_or("");
    flags
        .iter()
        .chain(values)
        .map(|name| (edit_distance(typed, name), name))
        .filter(|(d, _)| *d <= 2)
        .min()
        .map(|(_, name)| format!(" (did you mean `--{name}`?)"))
        .unwrap_or_default()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Parse a non-negative integer: decimal (underscores allowed) or `0x` hex.
fn parse_number(name: &str, value: &str) -> Result<u64, UsageError> {
    let cleaned = value.trim().replace('_', "");
    let parsed = match cleaned.strip_prefix("0x").or_else(|| cleaned.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => cleaned.parse::<u64>(),
    };
    parsed.map_err(|_| UsageError(format!("--{name} expects a non-negative whole number, not `{value}`")))
}

fn single_file(positionals: Vec<String>, command: &str) -> Result<PathBuf, UsageError> {
    let mut it = positionals.into_iter();
    let file = it.next().ok_or_else(|| UsageError(format!("`{command}` needs the path of a .asm file")))?;
    if let Some(extra) = it.next() {
        return Err(UsageError(format!("unexpected argument `{extra}` (only one source file can be given)")));
    }
    Ok(PathBuf::from(file))
}

fn parse_run(args: &[String]) -> Result<Command, UsageError> {
    let mut positionals = Vec::new();
    let mut flags = Vec::new();
    let mut opts = Vec::new();
    for arg in tokenize(args, RUN_FLAGS, RUN_VALUES)? {
        match arg {
            Arg::Flag(f) if f == "help" => return Ok(Command::Help(HelpTopic::Run)),
            Arg::Flag(f) => flags.push(f),
            Arg::Value(n, v) => opts.push((n, v)),
            Arg::Positional(p) => positionals.push(p),
        }
    }
    let mut run = RunArgs::new(single_file(positionals, "run")?);
    for flag in flags {
        match flag.as_str() {
            "delay-slots" => run.delay_slots = true,
            "no-main" => run.start_at_main = false,
            "regs" => run.regs = true,
            "stats" => run.stats = true,
            "trace" => run.trace = true,
            "self-modifying" => run.self_modifying = true,
            "no-pseudo" => run.allow_pseudo = false,
            "no-echo" => run.echo = false,
            "quiet" => run.quiet = true,
            _ => unreachable!("flag list and match agree"),
        }
    }
    for (name, value) in opts {
        match name.as_str() {
            "input" | "input-file" => {
                if run.input.is_some() {
                    return Err(UsageError("give the program's input only once (--input or --input-file)".into()));
                }
                run.input =
                    Some(if name == "input" { InputArg::Text(value) } else { InputArg::File(PathBuf::from(value)) });
            }
            "max-steps" => {
                run.max_steps = parse_number(&name, &value)?;
                if run.max_steps == 0 {
                    return Err(UsageError("--max-steps must be at least 1".into()));
                }
            }
            "seed" => run.seed = Some(parse_number(&name, &value)?),
            _ => unreachable!("option list and match agree"),
        }
    }
    Ok(Command::Run(run))
}

fn parse_asm(args: &[String]) -> Result<Command, UsageError> {
    let mut positionals = Vec::new();
    let mut format = AsmFormat::Hex;
    let mut delay_slots = false;
    let mut allow_pseudo = true;
    for arg in tokenize(args, ASM_FLAGS, ASM_VALUES)? {
        match arg {
            Arg::Flag(f) => match f.as_str() {
                "help" => return Ok(Command::Help(HelpTopic::Asm)),
                "delay-slots" => delay_slots = true,
                "no-pseudo" => allow_pseudo = false,
                _ => unreachable!("flag list and match agree"),
            },
            Arg::Value(_, v) => {
                format = match v.to_ascii_lowercase().as_str() {
                    "hex" => AsmFormat::Hex,
                    "bin" | "binary" => AsmFormat::Bin,
                    "listing" | "list" => AsmFormat::Listing,
                    _ => return Err(UsageError(format!("--format must be hex, bin or listing, not `{v}`"))),
                }
            }
            Arg::Positional(p) => positionals.push(p),
        }
    }
    Ok(Command::Asm(AsmArgs { file: single_file(positionals, "asm")?, format, delay_slots, allow_pseudo }))
}

/// The text printed by `--help`.
pub fn help_text(topic: HelpTopic) -> String {
    let usage = "\
USAGE:
    mips-cli run <file.asm> [OPTIONS]      assemble and run a program
    mips-cli asm <file.asm> [OPTIONS]      assemble and print the machine code
    mips-cli help [run|asm]                show help
    mips-cli --version                     show the version
    (mips-cli <file.asm> [OPTIONS] is short for `mips-cli run <file.asm>`.)
";
    let run = format!(
        "\
RUN OPTIONS:
    --input TEXT          Console input for the program. Write \\n between lines,
                          e.g. --input \"Ada\\n36\\n\". Standard input is then not read.
    --input-file PATH     Like --input, but take the text from a file.
    --max-steps N         Stop after N instructions (default {DEFAULT_MAX_STEPS}).
    --seed N              Seed the random-number syscalls (40-44) so every run
                          produces the same numbers.
    --delay-slots         Simulate branch delay slots (the instruction after a
                          branch or jump always runs; jal links to PC + 8).
    --no-main             Start at the first instruction instead of the label main.
    --self-modifying      Allow the program to store into its text segment.
    --no-pseudo           Accept real instructions only (no li, la, blt, ...).
    --no-echo             Do not copy the input the program reads into standard
                          output (see below).
    --trace               Print every executed instruction to standard error.
    --regs                Print the registers when the program stops.
    --stats               Print instruction counts and speed when it stops.
    -q, --quiet           Do not print the \"program finished\" line or notes about
                          handled exceptions (errors are still printed).

    The program's output goes to standard output; everything else (traces,
    reports, notes and errors) goes to standard error. When the input is not
    typed at a terminal (--input, --input-file, a pipe or a file), each input
    line the program consumes is also copied into standard output where it is
    read, so the output reads like the terminal session; use --no-echo to turn
    this off (for example to compare the output with a file, or for a program
    that copies its input). When standard input is a terminal you type the
    program's input there; dialog syscalls (50-59) ask their questions on
    standard error and read the answer from the same input:
    answer y/n/c for yes/no/cancel, and type !cancel to press Cancel in an
    input dialog. When the input runs out (end of --input, of a pipe or file,
    or end-of-file typed at the terminal), reads see the end of the input:
    read (syscall 14) on fd 0 returns 0, read_string stores an empty string,
    the other reads stop the program with an \"end of input\" error, and
    dialogs are cancelled. File syscalls resolve relative paths against the
    current directory.
"
    );
    let asm = "\
ASM OPTIONS:
    --format hex          One 8-digit hexadecimal word per line (the default).
    --format bin          One 32-digit binary word per line.
    --format listing      Addresses, machine code, disassembly and source side by
                          side, followed by the data segment and the labels.
    --delay-slots         Assemble for branch delay slots.
    --no-pseudo           Accept real instructions only.

    hex and bin print the user .text segment as a memory image: line i is the
    word at the first address + 4*i, so gaps left by `.text <address>` are
    filled with zero words (a note on standard error says where). Use listing
    to see the addresses and .ktext.
";
    let exit = "\
EXIT STATUS:
    N     the program finished: exit (syscall 10) gives 0, exit2 (syscall 17)
          gives the value in $a0, running off the end of the program gives 0
    2     the source has assembly errors (all of them are listed)
    3     runtime error: an exception with no handler, a bad syscall, or a
          read after the end of the input
    4     the --max-steps limit was reached (an infinite loop?)
    64    the command line is invalid
    66    the source or input file cannot be read
    74    writing the output or reading the input failed
";
    let title = "mips-cli - assemble and run MIPS32 assembly programs (MARS-compatible)\n\n";
    match topic {
        HelpTopic::General => format!("{title}{usage}\n{run}\n{asm}\n{exit}"),
        HelpTopic::Run => format!("{title}USAGE:\n    mips-cli run <file.asm> [OPTIONS]\n\n{run}\n{exit}"),
        HelpTopic::Asm => {
            format!("{title}USAGE:\n    mips-cli asm <file.asm> [--format hex|bin|listing]\n\n{asm}\n{exit}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(line: &str) -> Result<Command, UsageError> {
        let args: Vec<String> = line.split_whitespace().map(String::from).collect();
        parse(&args)
    }

    fn run_args(line: &str) -> RunArgs {
        match parse_str(line) {
            Ok(Command::Run(r)) => r,
            other => panic!("expected run arguments for `{line}`, got {other:?}"),
        }
    }

    #[test]
    fn run_defaults() {
        let r = run_args("run prog.asm");
        assert_eq!(r, RunArgs::new(PathBuf::from("prog.asm")));
        assert_eq!(r.max_steps, DEFAULT_MAX_STEPS);
        assert!(r.start_at_main && r.allow_pseudo && !r.delay_slots && r.echo);
    }

    #[test]
    fn run_with_every_option() {
        let r = run_args(
            "run --delay-slots prog.asm --no-main --max-steps 1_000 --input a\\nb --seed 0x10 --regs --stats \
             --trace --self-modifying --no-pseudo --no-echo -q",
        );
        assert!(r.delay_slots && !r.start_at_main && r.regs && r.stats && r.trace && r.self_modifying && r.quiet);
        assert!(!r.allow_pseudo && !r.echo);
        assert_eq!(r.max_steps, 1000);
        assert_eq!(r.seed, Some(16));
        assert_eq!(r.input, Some(InputArg::Text("a\\nb".into())));
        assert_eq!(r.file, PathBuf::from("prog.asm"));
    }

    #[test]
    fn values_may_use_equals() {
        let r = run_args("run p.asm --max-steps=25 --input-file=in.txt --seed=7");
        assert_eq!(r.max_steps, 25);
        assert_eq!(r.input, Some(InputArg::File("in.txt".into())));
        assert_eq!(r.seed, Some(7));
    }

    #[test]
    fn a_source_file_alone_means_run() {
        assert_eq!(run_args("prog.asm --trace").file, PathBuf::from("prog.asm"));
        assert!(run_args("--trace prog.s").trace);
    }

    #[test]
    fn double_dash_ends_the_options() {
        assert_eq!(run_args("run -- -weird-name.asm").file, PathBuf::from("-weird-name.asm"));
    }

    #[test]
    fn asm_formats() {
        let f = |line: &str| match parse_str(line) {
            Ok(Command::Asm(a)) => a.format,
            other => panic!("{other:?}"),
        };
        assert_eq!(f("asm p.asm"), AsmFormat::Hex);
        assert_eq!(f("asm p.asm --format bin"), AsmFormat::Bin);
        assert_eq!(f("asm --format=LISTING p.asm"), AsmFormat::Listing);
        assert!(parse_str("asm p.asm --format pdf").unwrap_err().0.contains("hex, bin or listing"));
        match parse_str("asm p.asm --delay-slots --no-pseudo") {
            Ok(Command::Asm(a)) => assert!(a.delay_slots && !a.allow_pseudo),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse_str("--help"), Ok(Command::Help(HelpTopic::General)));
        assert_eq!(parse_str("help run"), Ok(Command::Help(HelpTopic::Run)));
        assert_eq!(parse_str("run p.asm -h"), Ok(Command::Help(HelpTopic::Run)));
        assert_eq!(parse_str("asm --help"), Ok(Command::Help(HelpTopic::Asm)));
        assert_eq!(parse_str("--version"), Ok(Command::Version));
        assert!(parse_str("help nothing").is_err());
    }

    #[test]
    fn usage_errors_explain_themselves() {
        let err = |line: &str| parse_str(line).unwrap_err().0;
        assert_eq!(err(""), "no command given");
        assert!(err("run").contains("needs the path"));
        assert!(err("run a.asm b.asm").contains("unexpected argument `b.asm`"));
        assert!(err("run a.asm --tarce").contains("did you mean `--trace`?"));
        assert!(err("run a.asm --bogus").starts_with("unknown option `--bogus`"));
        assert!(err("run a.asm --seed").contains("--seed needs a value"));
        assert!(err("run a.asm --seed=-1").contains("non-negative whole number"));
        assert!(err("run a.asm --max-steps 0").contains("at least 1"));
        assert!(err("run a.asm --trace=yes").contains("does not take a value"));
        assert!(err("run a.asm --input x --input-file y").contains("only once"));
        assert!(err("frobnicate").contains("unknown command"));
        assert!(err("run a.asm -x").contains("unknown option `-x`"));
    }

    #[test]
    fn edit_distance_counts_edits() {
        assert_eq!(edit_distance("trace", "trace"), 0);
        assert_eq!(edit_distance("tarce", "trace"), 2);
        assert_eq!(edit_distance("reg", "regs"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn help_mentions_every_option() {
        let general = help_text(HelpTopic::General);
        for name in RUN_FLAGS.iter().chain(RUN_VALUES).chain(ASM_VALUES) {
            if *name != "help" {
                assert!(general.contains(&format!("--{name}")), "help does not mention --{name}");
            }
        }
        assert!(general.contains("EXIT STATUS"));
        assert!(general.contains("\n    74    "), "every exit status is listed");
        assert!(help_text(HelpTopic::Run).contains("--max-steps"));
        assert!(help_text(HelpTopic::Run).contains("use --no-echo to turn"), "the echo is explained");
        assert!(help_text(HelpTopic::Asm).contains("--format listing"));
    }
}
