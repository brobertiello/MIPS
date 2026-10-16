//! `mips-cli`: assemble and run MIPS32 assembly programs from the command
//! line, with the same assembler and simulator as the desktop app.
//!
//! * `mips-cli run <file.asm> [options]` runs a program with its console on
//!   the terminal (see `mips-cli help run`).
//! * `mips-cli asm <file.asm> [--format hex|bin|listing]` prints machine code.

mod args;
mod input;
mod listing;
mod report;
mod run;
mod source;

use args::Command;

/// The source has assembly errors.
pub const EXIT_ASSEMBLY: i32 = 2;
/// An unhandled exception, invalid syscall, or input that ran out.
pub const EXIT_RUNTIME: i32 = 3;
/// `--max-steps` was reached.
pub const EXIT_STEP_LIMIT: i32 = 4;
/// The command line is invalid (sysexits `EX_USAGE`).
pub const EXIT_USAGE: i32 = 64;
/// The source or input file cannot be read (sysexits `EX_NOINPUT`).
pub const EXIT_NO_INPUT: i32 = 66;
/// Writing the output or reading the terminal failed (sysexits `EX_IOERR`).
pub const EXIT_IO: i32 = 74;

fn main() {
    let argv: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let code = match args::parse(&argv) {
        Ok(Command::Help(topic)) => {
            print!("{}", args::help_text(topic));
            0
        }
        Ok(Command::Version) => {
            println!("mips-cli {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Ok(Command::Run(run_args)) => run::run(&run_args),
        Ok(Command::Asm(asm_args)) => source::asm(&asm_args),
        Err(e) => {
            eprintln!("error: {e}\nRun `mips-cli --help` for usage.");
            EXIT_USAGE
        }
    };
    std::process::exit(code);
}
