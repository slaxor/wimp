//! The standard RISC OS 3 desktop (Wimp) palette as `0x00RRGGBB`.

pub const WHITE: u32 = 0xFFFFFF;
pub const GREY1: u32 = 0xDDDDDD;
pub const GREY2: u32 = 0xBBBBBB;
pub const GREY3: u32 = 0x999999;
pub const GREY4: u32 = 0x777777;
pub const GREY5: u32 = 0x555555;
pub const GREY6: u32 = 0x333333;
pub const BLACK: u32 = 0x000000;
pub const DARK_BLUE: u32 = 0x004499;
pub const YELLOW: u32 = 0xEEEE00;
pub const GREEN: u32 = 0x00CC00;
pub const RED: u32 = 0xDD0000;
pub const CREAM: u32 = 0xEEEEBB;
pub const ARMY_GREEN: u32 = 0x558800;
pub const ORANGE: u32 = 0xFFBB00;
pub const LIGHT_BLUE: u32 = 0x00BBFF;

/// Wimp colours 0..=15 by number, as used in RISC OS templates.
pub const WIMP: [u32; 16] = [
    WHITE, GREY1, GREY2, GREY3, GREY4, GREY5, GREY6, BLACK, DARK_BLUE, YELLOW, GREEN, RED, CREAM,
    ARMY_GREEN, ORANGE, LIGHT_BLUE,
];
