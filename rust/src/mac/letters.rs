//! Letters drawn by Core Text.

use crate::geometry::Rect;
use crate::paint::Mask;
use crate::text::{Fit, Font, Shaped, Shaper};
use objc2::rc::Retained;
use objc2_app_kit::NSFont;
use objc2_core_foundation::{kCFBooleanTrue, CFArray, CFAttributedString, CFDictionary, CFNumber, CFRange, CFRetained, CFSet, CFString, CFType};
use objc2_core_graphics::{CGBitmapContextCreate, CGContext, CGImageAlphaInfo};
use objc2_core_text::*;
use objc2_foundation::{NSSet, NSString};
use std::collections::HashMap;

const MAX_WIDTH: f64 = 16000.0; // a longer line is cut off
const MARGIN: f64 = 4.0; // letters may stick out of their box a little

pub struct Letters {
    /// Chinese and Japanese share characters that look different.
    language: CFRetained<CFString>,
    fonts: HashMap<String, CFRetained<CTFont>>,
}

/// One line, with the place of its left end.
struct Line {
    line: CFRetained<CTLine>,
    x: f64,
    /// Without spaces at the end where the line was broken.
    width: f64,
    /// In UTF-16 units
    from: usize,
    to: usize,
}

struct Layout {
    lines: Vec<Line>,
    width: f64,
    line_height: f64,
    /// From the top of a line to the feet of its letters.
    baseline: f64,
}

impl Layout {
    fn height(&self) -> f64 {
        self.lines.len() as f64 * self.line_height
    }
}

fn dictionary(entries: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
    let (keys, values): (Vec<_>, Vec<_>) = entries.iter().copied().unzip();
    CFDictionary::from_slices(&keys, &values)
}

/// 400 -> 0.0, 700 -> 0.4: what Core Text calls the weights of CSS.
fn weight_of(css: u16) -> f64 {
    const KNOWN: [f64; 9] = [-0.8, -0.6, -0.4, 0.0, 0.23, 0.3, 0.4, 0.56, 0.62];
    KNOWN[(css as usize / 100).clamp(1, 9) - 1]
}

fn system_font(size: f64, weight: f64) -> CFRetained<CTFont> {
    let font = NSFont::systemFontOfSize_weight(size, weight);
    // SAFETY: NSFont and CTFont are the same thing ("toll-free bridged")
    unsafe { CFRetained::retain(std::ptr::NonNull::from(&*font).cast::<CTFont>()) }
}

/// `None` when it is not installed.
fn named_font(family: &str, size: f64, weight: f64) -> Option<CFRetained<CTFont>> {
    let weight = CFNumber::new_f64(weight);
    // SAFETY: names of the system; the dictionaries hold what each key asks for
    unsafe {
        let traits = dictionary(&[(kCTFontWeightTrait, &weight)]);
        let name = CFString::from_str(family);
        let wanted = CTFontDescriptor::with_attributes(dictionary(&[(kCTFontFamilyNameAttribute, &name), (kCTFontTraitsAttribute, &traits)]).as_opaque());
        let must_have = NSSet::from_slice(&[&*std::ptr::from_ref(kCTFontFamilyNameAttribute).cast::<NSString>()]);
        // The sets and strings of both frameworks are the same things, too
        let found = wanted.matching_font_descriptor(Some(&*Retained::as_ptr(&must_have).cast::<CFSet>()))?;
        Some(CTFont::with_font_descriptor(&found, size, std::ptr::null()))
    }
}

impl Letters {
    pub fn new(locale: &str) -> Self {
        let language = match locale {
            "zh-TW" => "zh-Hant",
            "zh-CN" => "zh-Hans",
            other => other,
        };
        Self { language: CFString::from_str(language), fonts: HashMap::new() }
    }

    /// Names of the installed fonts.
    pub fn families() -> Vec<String> {
        // SAFETY: plain call; the array holds strings
        let names = unsafe { CFRetained::cast_unchecked::<CFArray<CFString>>(CTFontManagerCopyAvailableFontFamilyNames()) };
        // Those with a dot are for the system alone
        let names: std::collections::BTreeSet<String> = names.iter().map(|name| name.to_string()).filter(|name| !name.starts_with('.')).collect();
        names.into_iter().collect()
    }

    fn font(&mut self, font: &Font) -> CFRetained<CTFont> {
        let key = format!("{} {} {}", font.family, font.size, font.weight);
        if self.fonts.len() > 64 {
            self.fonts.clear();
        }
        let weight = weight_of(font.weight);
        self.fonts.entry(key).or_insert_with(|| {
            let named = if font.family.is_empty() { None } else { named_font(&font.family, font.size, weight) };
            named.unwrap_or_else(|| system_font(font.size, weight))
        }).clone()
    }

    fn layout(&mut self, text: &str, font: &Font, fit: Fit) -> Layout {
        let face = self.font(font);
        let spacing = CFNumber::new_f64(font.spacing * font.size);
        // SAFETY: names of the system; the dictionary holds what each key asks for
        let attributes = unsafe {
            dictionary(&[
                (kCTFontAttributeName, &face), (kCTTrackingAttributeName, &spacing), (kCTLanguageAttributeName, &self.language),
                (kCTForegroundColorFromContextAttributeName, kCFBooleanTrue.expect("a constant of the system")),
            ])
        };
        // SAFETY: the dictionary holds what each key asks for, see above
        let styled = |text: &str| unsafe { CFAttributedString::new(None, Some(&CFString::from_str(text)), Some(attributes.as_opaque())) }.expect("there is memory");
        let text = styled(&text.replace(['\n', '\r'], " "));
        let len = text.length() as usize;
        // SAFETY: plain calls with ranges inside the text
        unsafe {
            let (ascent, descent) = (face.ascent(), face.descent());
            let width_of = |line: &CTLine| line.typographic_bounds(std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            let lines = match fit {
                Fit::Line | Fit::Ellipsis(_) => {
                    let whole = CTLine::with_attributed_string(&text);
                    let line = match fit {
                        Fit::Ellipsis(room) if width_of(&whole) > room => {
                            let sign = CTLine::with_attributed_string(&styled("…"));
                            whole.truncated_line(room, CTLineTruncationType::End, Some(&sign)).unwrap_or(sign)
                        }
                        _ => whole,
                    };
                    let width = width_of(&line);
                    vec![Line { line, x: 0.0, width, from: 0, to: len }]
                }
                Fit::Centered(room) | Fit::Wrapped(room) => broken(&text, len, room.clamp(1.0, MAX_WIDTH), width_of),
            };
            let width = lines.iter().map(|l| l.width).fold(0.0, f64::max);
            let is_centered = matches!(fit, Fit::Centered(_));
            let lines = lines.into_iter().map(|l| Line { x: if is_centered { (width - l.width) / 2.0 } else { 0.0 }, ..l }).collect();
            let line_height = font.size * font.line_height;
            // The letters in the middle of the line height, as browsers do it
            Layout { lines, width, line_height, baseline: (line_height - ascent - descent) / 2.0 + ascent }
        }
    }

    fn draw(l: &Layout) -> Mask {
        let size = |length: f64| (length + 2.0 * MARGIN).ceil().min(MAX_WIDTH) as usize;
        let mut mask = Mask::new(size(l.width), size(l.height()));
        (mask.left, mask.top) = (-MARGIN as i32, -MARGIN as i32);
        // SAFETY: the picture is as large as told, and outlives the context
        unsafe {
            // ponytail: only how much is covered counts, so a colourful emoji becomes a plain shape
            let context = CGBitmapContextCreate(mask.data.as_mut_ptr().cast(), mask.width, mask.height, 8, mask.width, None, CGImageAlphaInfo::Only.0);
            let Some(context) = context else { return mask };
            for (i, line) in l.lines.iter().enumerate() {
                let feet = (MARGIN + i as f64 * l.line_height + l.baseline).round();
                // Here the first row is at the bottom
                CGContext::set_text_position(Some(&context), MARGIN + line.x, mask.height as f64 - feet);
                line.line.draw(&context);
            }
        }
        mask
    }

    fn part_boxes(l: &Layout, parts: &[usize]) -> Vec<Vec<Rect>> {
        let mut end = 0;
        parts.iter().map(|len| {
            let start = end;
            end += len;
            l.lines.iter().enumerate().filter(|(_, line)| start < line.to && end > line.from).map(|(i, line)| {
                // SAFETY: plain call; places beyond the end are those of the end
                let at = |index: usize| unsafe { line.line.offset_for_string_index(index as isize, std::ptr::null_mut()) }.clamp(0.0, line.width);
                let (a, b) = (at(start.max(line.from)), at(end.min(line.to)));
                Rect { x: line.x + a.min(b), y: i as f64 * l.line_height, width: (b - a).abs(), height: l.line_height }
            }).collect()
        }).collect()
    }
}

/// As many lines as it takes, at least one.
///
/// # Safety
/// `len` has to be the length of `text`.
unsafe fn broken(text: &CFAttributedString, len: usize, room: f64, width_of: impl Fn(&CTLine) -> f64) -> Vec<Line> {
    // SAFETY: the caller's promise keeps every range inside the text
    unsafe {
        let setter = CTTypesetter::with_attributed_string(text);
        let mut lines = Vec::new();
        let mut from = 0;
        while from < len || lines.is_empty() {
            let count = (setter.suggest_line_break(from as isize, room).max(1) as usize).min(len - from);
            let line = setter.line(CFRange { location: from as isize, length: count as isize });
            let width = (width_of(&line) - line.trailing_whitespace_width()).max(0.0);
            lines.push(Line { line, x: 0.0, width, from, to: from + count });
            from += count;
        }
        lines
    }
}

impl Shaper for Letters {
    fn size(&mut self, text: &str, font: &Font, fit: Fit) -> (f64, f64) {
        let l = self.layout(text, font, fit);
        (l.width, l.height())
    }
    fn shape(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize]) -> Shaped {
        let l = self.layout(text, font, fit);
        Shaped { letters: Self::draw(&l), width: l.width, height: l.height(), parts: Self::part_boxes(&l, parts) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(family: &str, weight: u16) -> Font {
        Font { family: family.into(), size: 40.0, weight, spacing: 0.0, line_height: 1.5 }
    }

    fn ink(mask: &Mask) -> u64 {
        mask.data.iter().map(|a| *a as u64).sum()
    }

    #[test]
    fn letters_are_upright_and_in_the_middle_of_their_line() {
        let shaped = Letters::new("en").shape("L", &font("", 400), Fit::Line, &[]);
        assert_eq!(shaped.height, 60.0);
        let m = &shaped.letters;
        let rows: Vec<u64> = m.data.chunks_exact(m.width).map(|r| r.iter().map(|a| *a as u64).sum()).collect();
        let (first, last) = (rows.iter().position(|r| *r > 0).unwrap(), rows.iter().rposition(|r| *r > 0).unwrap());
        assert!(rows[last] > 2 * rows[first], "the foot of an L is below");
        let (above, below) = (first as f64 - MARGIN, 60.0 + MARGIN - last as f64);
        assert!(above > 8.0 && below > 8.0 && (above - below).abs() < 10.0, "{above} above, {below} below");
    }

    #[test]
    fn weight_family_and_spacing_make_a_difference() {
        let mut letters = Letters::new("zh-TW");
        for family in ["", "Helvetica Neue", "PingFang TC"] {
            let [thin, bold] = [400, 700].map(|w| ink(&letters.shape("歌詞 Lyrics", &font(family, w), Fit::Line, &[]).letters));
            assert!(bold as f64 > thin as f64 * 1.1, "{family}: {thin} {bold}");
        }
        let width = |letters: &mut Letters, f: &Font| letters.size("Lyrics", f, Fit::Line).0;
        let normal = width(&mut letters, &font("", 400));
        assert_ne!(width(&mut letters, &font("Courier New", 400)), normal);
        assert_eq!(width(&mut letters, &font("no such font", 400)), normal, "the font of the system instead");
        let wide = width(&mut letters, &Font { spacing: 0.1, ..font("", 400) });
        assert!((wide - normal - 6.0 * 4.0).abs() < 0.5, "{normal} -> {wide}");
        assert!(Letters::families().iter().any(|f| f == "PingFang TC"));
    }

    #[test]
    fn lines_break_and_every_part_knows_where_it_is() {
        let mut letters = Letters::new("zh-TW");
        let f = font("", 400);
        let shaped = letters.shape("故事的小黃花 從出生那年就飄著", &f, Fit::Centered(250.0), &[6, 1, 8]);
        assert!(shaped.width <= 250.0 && shaped.height >= 120.0, "{} x {}", shaped.width, shaped.height);
        assert_eq!(shaped.parts[0].len(), 1);
        assert!(shaped.parts[2].len() >= 2, "the last part goes on in the next line");
        assert!(shaped.parts.iter().flatten().all(|r| r.x >= -0.01 && r.right() <= shaped.width + 0.01));
        assert_eq!(letters.size("", &f, Fit::Wrapped(100.0)), (0.0, 60.0));
        assert_eq!(letters.size("a\nb", &f, Fit::Line).1, 60.0);
        let emoji = letters.shape("😀a", &f, Fit::Line, &[2, 1]);
        assert!(emoji.parts[1][0].x >= emoji.parts[0][0].right() - 0.01, "counted in UTF-16 units");
    }

    #[test]
    fn a_line_without_room_ends_with_dots() {
        let mut letters = Letters::new("en");
        let f = font("", 400);
        let whole = letters.size("A title that is long", &f, Fit::Line).0;
        let cut = letters.size("A title that is long", &f, Fit::Ellipsis(whole / 2.0)).0;
        assert!(cut <= whole / 2.0 && cut > whole / 4.0);
        assert_eq!(letters.size("A title that is long", &f, Fit::Ellipsis(whole + 1.0)).0, whole);
        assert!(letters.size("A title", &f, Fit::Ellipsis(3.0)).0 > 0.0);
    }
}
