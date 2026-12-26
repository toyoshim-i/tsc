//! Converts a `.tscbank` JSON file to a `.tscbnk` image in the browser.
//!
//! The page copies the file into `reserve(len)`, calls `convert()` and reads
//! `size()` bytes at `result()`. There is one buffer, for one file at a time.

use std::cell::RefCell;
use tsc_ui::bank::PatchSet;

thread_local!(static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) });

#[no_mangle]
pub extern "C" fn reserve(len: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|buf| {
        *buf = vec![0; len];
        buf.as_mut_ptr()
    })
}

/// 0: done, 1: not a bank file, 2: the bank is too large for the chip.
#[no_mangle]
pub extern "C" fn convert() -> u32 {
    BUFFER.with_borrow_mut(|buf| {
        let Ok(bank) = serde_json::from_slice::<PatchSet>(buf) else {
            return 1;
        };
        let (image, packed) = bank.to_fm1_bnk_bytes();
        *buf = image;
        (packed.overflow_pcm || packed.overflow_samples || packed.overflow_patches) as u32 * 2
    })
}

#[no_mangle]
pub extern "C" fn result() -> *const u8 {
    BUFFER.with_borrow(|buf| buf.as_ptr())
}

#[no_mangle]
pub extern "C" fn size() -> usize {
    BUFFER.with_borrow(|buf| buf.len())
}
