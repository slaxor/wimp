// SPDX-License-Identifier: GPL-3.0-only
//! The standard RISC OS 3 desktop (Wimp) palette as `0x00RRGGBB`.

/// Wimp colour 0.
pub const WHITE: u32 = 0xFFFFFF;
/// Wimp colour 1.
pub const GREY1: u32 = 0xDDDDDD;
/// Wimp colour 2.
pub const GREY2: u32 = 0xBBBBBB;
/// Wimp colour 3.
pub const GREY3: u32 = 0x999999;
/// Wimp colour 4.
pub const GREY4: u32 = 0x777777;
/// Wimp colour 5.
pub const GREY5: u32 = 0x555555;
/// Wimp colour 6.
pub const GREY6: u32 = 0x333333;
/// Wimp colour 7.
pub const BLACK: u32 = 0x000000;
/// Wimp colour 8.
pub const DARK_BLUE: u32 = 0x004499;
/// Wimp colour 9.
pub const YELLOW: u32 = 0xEEEE00;
/// Wimp colour 10.
pub const GREEN: u32 = 0x00CC00;
/// Wimp colour 11.
pub const RED: u32 = 0xDD0000;
/// Wimp colour 12: the title bar of the window with the input focus.
pub const CREAM: u32 = 0xEEEEBB;
/// Wimp colour 13.
pub const ARMY_GREEN: u32 = 0x558800;
/// Wimp colour 14.
pub const ORANGE: u32 = 0xFFBB00;
/// Wimp colour 15.
pub const LIGHT_BLUE: u32 = 0x00BBFF;

/// Wimp colours 0..=15 by number, as used in RISC OS templates.
pub const WIMP: [u32; 16] = [
    WHITE, GREY1, GREY2, GREY3, GREY4, GREY5, GREY6, BLACK, DARK_BLUE, YELLOW, GREEN, RED, CREAM,
    ARMY_GREEN, ORANGE, LIGHT_BLUE,
];
