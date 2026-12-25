//! Letters of texts from before Unicode.

use crate::lrc_file::OldEncoding;
use objc2_core_foundation::CFString;

/// One letter, `None` when these bytes are none.
pub fn character(piece: &[u8], encoding: OldEncoding) -> Option<char> {
    if piece.is_empty() {
        return None;
    }
    // SAFETY: the length goes along with the bytes, and macOS makes a copy
    let text = unsafe { CFString::with_bytes(None, piece.as_ptr(), piece.len() as isize, CFString::convert_windows_codepage_to_encoding(encoding.code_page()), false) }?.to_string();
    let mut found = text.chars();
    let letter = found.next().filter(|c| !matches!(c, '\u{e000}'..='\u{f8ff}'));
    letter.filter(|_| found.next().is_none())
}
