//! Exceptions (coprocessor 0 cause codes) and runtime errors.

/// MIPS32 exception cause codes (the `ExcCode` field of the CP0 Cause register).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExceptionCause {
    Interrupt = 0,
    /// Address error on load or instruction fetch (AdEL).
    AddressLoad = 4,
    /// Address error on store (AdES).
    AddressStore = 5,
    /// Bus error on instruction fetch (IBE).
    BusInstruction = 6,
    /// Bus error on data access (DBE).
    BusData = 7,
    Syscall = 8,
    /// `break` instruction (Bp).
    Breakpoint = 9,
    /// Reserved / unknown instruction (RI).
    ReservedInstruction = 10,
    CoprocessorUnusable = 11,
    /// Signed arithmetic overflow (Ov).
    Overflow = 12,
    /// Trap instruction condition true (Tr).
    Trap = 13,
    FloatingPoint = 15,
}

impl ExceptionCause {
    /// The 5-bit ExcCode value stored in Cause bits 6..2.
    pub fn code(self) -> u32 {
        self as u32
    }

    pub fn from_code(code: u32) -> Option<Self> {
        use ExceptionCause::*;
        Some(match code {
            0 => Interrupt,
            4 => AddressLoad,
            5 => AddressStore,
            6 => BusInstruction,
            7 => BusData,
            8 => Syscall,
            9 => Breakpoint,
            10 => ReservedInstruction,
            11 => CoprocessorUnusable,
            12 => Overflow,
            13 => Trap,
            15 => FloatingPoint,
            _ => return None,
        })
    }

    /// Standard mnemonic, e.g. `AdEL`.
    pub fn mnemonic(self) -> &'static str {
        use ExceptionCause::*;
        match self {
            Interrupt => "Int",
            AddressLoad => "AdEL",
            AddressStore => "AdES",
            BusInstruction => "IBE",
            BusData => "DBE",
            Syscall => "Sys",
            Breakpoint => "Bp",
            ReservedInstruction => "RI",
            CoprocessorUnusable => "CpU",
            Overflow => "Ov",
            Trap => "Tr",
            FloatingPoint => "FPE",
        }
    }

    /// Plain-English description.
    pub fn description(self) -> &'static str {
        use ExceptionCause::*;
        match self {
            Interrupt => "external interrupt",
            AddressLoad => "address error on load or instruction fetch",
            AddressStore => "address error on store",
            BusInstruction => "bus error on instruction fetch",
            BusData => "bus error on data reference",
            Syscall => "syscall",
            Breakpoint => "breakpoint (break instruction)",
            ReservedInstruction => "reserved (unknown) instruction",
            CoprocessorUnusable => "coprocessor unusable",
            Overflow => "arithmetic overflow",
            Trap => "trap",
            FloatingPoint => "floating-point exception",
        }
    }
}

/// An exception raised while executing one instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exception {
    pub cause: ExceptionCause,
    /// Faulting address for address errors (stored in CP0 BadVAddr).
    pub bad_addr: Option<u32>,
    /// Human-readable explanation, e.g. "address 0x10010001 is not word-aligned".
    pub message: String,
}

impl Exception {
    pub fn new(cause: ExceptionCause, message: impl Into<String>) -> Self {
        Self { cause, bad_addr: None, message: message.into() }
    }

    pub fn with_addr(cause: ExceptionCause, addr: u32, message: impl Into<String>) -> Self {
        Self { cause, bad_addr: Some(addr), message: message.into() }
    }
}

/// An error that stopped the program (an exception with no handler installed,
/// or a simulator-level failure such as an invalid syscall).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    /// Address of the instruction that caused the error.
    pub pc: u32,
    /// The exception cause, if the error is a MIPS exception.
    pub cause: Option<ExceptionCause>,
    pub bad_addr: Option<u32>,
    pub message: String,
}

impl RuntimeError {
    pub fn from_exception(pc: u32, e: &Exception) -> Self {
        Self { pc, cause: Some(e.cause), bad_addr: e.bad_addr, message: e.message.clone() }
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.cause {
            Some(c) => write!(
                f,
                "Runtime exception at 0x{:08x}: {} [{} - {}]",
                self.pc,
                self.message,
                c.mnemonic(),
                c.description()
            ),
            None => write!(f, "Runtime error at 0x{:08x}: {}", self.pc, self.message),
        }
    }
}
