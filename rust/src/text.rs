//! What drawing needs to know about letters. Windows does the work, see win/letters.rs.

use crate::geometry::Rect;
use crate::paint::Mask;

#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    /// "" = the font of the system
    pub family: String,
    /// Pixels
    pub size: f64,
    pub weight: u16,
    /// Extra space between letters, in parts of the size
    pub spacing: f64,
    /// Parts of the size
    pub line_height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// As long as it is, on one line.
    Line,
    /// On one line, "…" when it is wider.
    Ellipsis(f64),
    /// Centred lines of up to this width.
    Centered(f64),
    /// Lines of up to this width, starting on the left.
    Wrapped(f64),
}

#[derive(Clone, Debug, Default)]
pub struct Shaped {
    pub letters: Mask,
    pub width: f64,
    pub height: f64,
    /// Where each part of the text is; a part that goes on in the next line has several boxes.
    pub parts: Vec<Vec<Rect>>,
}

pub trait Shaper {
    /// Width (with spaces at the end) and height.
    fn size(&mut self, text: &str, font: &Font, fit: Fit) -> (f64, f64);
    /// `parts`: the pieces of the text in order, by their length in UTF-16 units.
    fn shape(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize]) -> Shaped;
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Every letter is a square of the font size, bold ones a bit wider.
    pub struct Squares;

    impl Squares {
        fn lines(text: &str, font: &Font, fit: Fit) -> (f64, Vec<usize>) {
            let advance = (font.size * if font.weight > 600 { 1.1 } else { 1.0 }).round();
            let count = text.chars().count();
            let per_line = match fit {
                Fit::Line => count,
                Fit::Ellipsis(w) => return (advance, vec![count.min((w / advance) as usize)]),
                Fit::Centered(w) | Fit::Wrapped(w) => ((w / advance) as usize).max(1),
            }.max(1);
            let lines = (0..count.max(1)).step_by(per_line).map(|from| per_line.min(count - from.min(count))).collect();
            (advance, lines)
        }
    }

    impl Shaper for Squares {
        fn size(&mut self, text: &str, font: &Font, fit: Fit) -> (f64, f64) {
            let (advance, lines) = Self::lines(text, font, fit);
            (*lines.iter().max().unwrap() as f64 * advance, lines.len() as f64 * font.size * font.line_height)
        }
        fn shape(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize]) -> Shaped {
            let (width, height) = self.size(text, font, fit);
            let (advance, lines) = Self::lines(text, font, fit);
            let mut letters = Mask::new(width as usize, height as usize);
            letters.data.fill(255);
            let per_line = lines[0].max(1);
            let place = |i: usize| Rect { x: (i % per_line) as f64 * advance, y: (i / per_line) as f64 * font.size * font.line_height, width: advance, height: font.size * font.line_height };
            let mut at = 0;
            let parts = parts.iter().map(|len| (at..at + len).map(place).inspect(|_| at += 1).collect()).collect();
            Shaped { letters, width, height, parts }
        }
    }
}
