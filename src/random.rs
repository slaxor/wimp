// SPDX-License-Identifier: GPL-3.0-only
//! Random bytes in the browser.

pub fn bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    let crypto = web_sys::window().and_then(|w| w.crypto().ok());
    crypto
        .map(|c| c.get_random_values_with_u8_array(&mut bytes))
        .expect("the browser has crypto.getRandomValues")
        .expect("crypto.getRandomValues fills up to 64 KiB");
    bytes
}
