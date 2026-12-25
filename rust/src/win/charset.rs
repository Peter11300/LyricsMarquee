//! Letters of texts from before Unicode.

use crate::lrc_file::OldEncoding;
use windows::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};

/// One letter, `None` when these bytes are none.
pub fn character(piece: &[u8], encoding: OldEncoding) -> Option<char> {
    if piece.is_empty() {
        return None; // the call below takes it for a mistake of its own
    }
    let mut wide = [0u16; 4];
    // SAFETY: the lengths go along with the buffers
    let length = unsafe { MultiByteToWideChar(encoding.code_page(), MB_ERR_INVALID_CHARS, piece, Some(&mut wide)) };
    let mut found = char::decode_utf16(wide[..length.max(0) as usize].iter().copied());
    // Windows has places for letters somebody may add: nobody can read those
    let letter = found.next()?.ok().filter(|c| !matches!(c, '\u{e000}'..='\u{f8ff}'));
    letter.filter(|_| found.next().is_none())
}
