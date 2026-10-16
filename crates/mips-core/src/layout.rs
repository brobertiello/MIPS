//! Memory map (MARS-compatible default configuration).
//!
//! ```text
//! 0xffff0000 ┌──────────────────────┐ MMIO (keyboard & display at 0xffff0000..0xffff0010)
//! 0x90000000 ├──────────────────────┤ .kdata
//! 0x80000000 ├──────────────────────┤ .ktext (exception handler at 0x80000180)
//! 0x7fffeffc │  stack (grows down)  │ initial $sp
//!            │          ...         │
//! 0x10040000 │  heap (grows up)     │ sbrk
//! 0x10010000 ├──────────────────────┤ .data
//! 0x10008000 │                      │ initial $gp
//! 0x10000000 ├──────────────────────┤ .extern
//! 0x00400000 ├──────────────────────┤ .text
//! 0x00000000 └──────────────────────┘ reserved
//! ```

use serde::{Deserialize, Serialize};

pub const TEXT_BASE: u32 = 0x0040_0000;
pub const EXTERN_BASE: u32 = 0x1000_0000;
pub const GP_INIT: u32 = 0x1000_8000;
pub const DATA_BASE: u32 = 0x1001_0000;
pub const HEAP_BASE: u32 = 0x1004_0000;
/// Addresses at or above this (and below [`KTEXT_BASE`]) are labelled "stack".
pub const STACK_REGION: u32 = 0x7000_0000;
pub const SP_INIT: u32 = 0x7fff_effc;
pub const KTEXT_BASE: u32 = 0x8000_0000;
pub const EXCEPTION_HANDLER: u32 = 0x8000_0180;
pub const KDATA_BASE: u32 = 0x9000_0000;
pub const MMIO_BASE: u32 = 0xffff_0000;

/// Keyboard & display MMIO registers (MARS "Keyboard and Display MMIO Simulator").
pub const RECEIVER_CONTROL: u32 = 0xffff_0000;
pub const RECEIVER_DATA: u32 = 0xffff_0004;
pub const TRANSMITTER_CONTROL: u32 = 0xffff_0008;
pub const TRANSMITTER_DATA: u32 = 0xffff_000c;

/// Logical memory segment an address falls in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Segment {
    Reserved,
    Text,
    Extern,
    Data,
    Heap,
    Stack,
    KText,
    KData,
    Mmio,
}

impl Segment {
    pub const ALL: [Segment; 9] = [
        Segment::Reserved,
        Segment::Text,
        Segment::Extern,
        Segment::Data,
        Segment::Heap,
        Segment::Stack,
        Segment::KText,
        Segment::KData,
        Segment::Mmio,
    ];

    pub fn of(addr: u32) -> Segment {
        match addr {
            a if a < TEXT_BASE => Segment::Reserved,
            a if a < EXTERN_BASE => Segment::Text,
            a if a < DATA_BASE => Segment::Extern,
            a if a < HEAP_BASE => Segment::Data,
            a if a < STACK_REGION => Segment::Heap,
            a if a < KTEXT_BASE => Segment::Stack,
            a if a < KDATA_BASE => Segment::KText,
            a if a < MMIO_BASE => Segment::KData,
            _ => Segment::Mmio,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Segment::Reserved => "reserved",
            Segment::Text => ".text",
            Segment::Extern => ".extern",
            Segment::Data => ".data",
            Segment::Heap => "heap",
            Segment::Stack => "stack",
            Segment::KText => ".ktext",
            Segment::KData => ".kdata",
            Segment::Mmio => "MMIO",
        }
    }

    /// A good address to start viewing this segment at.
    pub fn view_base(self) -> u32 {
        match self {
            Segment::Reserved => 0,
            Segment::Text => TEXT_BASE,
            Segment::Extern => EXTERN_BASE,
            Segment::Data => DATA_BASE,
            Segment::Heap => HEAP_BASE,
            Segment::Stack => SP_INIT & !0xff,
            Segment::KText => KTEXT_BASE,
            Segment::KData => KDATA_BASE,
            Segment::Mmio => MMIO_BASE,
        }
    }

    /// Whether this segment holds instructions.
    pub fn is_code(self) -> bool {
        matches!(self, Segment::Text | Segment::KText)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments() {
        assert_eq!(Segment::of(0), Segment::Reserved);
        assert_eq!(Segment::of(TEXT_BASE), Segment::Text);
        assert_eq!(Segment::of(GP_INIT), Segment::Extern);
        assert_eq!(Segment::of(DATA_BASE + 4), Segment::Data);
        assert_eq!(Segment::of(HEAP_BASE), Segment::Heap);
        assert_eq!(Segment::of(SP_INIT), Segment::Stack);
        assert_eq!(Segment::of(EXCEPTION_HANDLER), Segment::KText);
        assert_eq!(Segment::of(KDATA_BASE), Segment::KData);
        assert_eq!(Segment::of(0xffff_fffc), Segment::Mmio);
    }
}
