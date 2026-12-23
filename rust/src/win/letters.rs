//! Letters drawn by DirectWrite and Direct2D, without a graphics device.

use crate::geometry::Rect;
use crate::paint::Mask;
use crate::text::{Fit, Font, Shaped, Shaper};
use std::collections::HashMap;
use windows_numerics::Vector2;
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

const MAX_WIDTH: f64 = 16000.0; // what Direct2D can draw at once; a longer line is cut off
const MARGIN: f64 = 4.0; // letters may stick out of their box a little

/// A picture in memory that GDI can draw as well.
pub struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub width: usize,
    pub height: usize,
}

impl Dib {
    pub fn new(width: usize, height: usize) -> Result<Self> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width.max(1) as i32,
            biHeight: -(height.max(1) as i32), // first row on top
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        // SAFETY: `bits` stays valid until the bitmap is deleted in `drop`
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, old, bits: bits.cast(), width: width.max(1), height: height.max(1) })
        }
    }
    pub fn dc(&self) -> HDC {
        self.dc
    }
    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the section has exactly this many pixels, and `&mut self` keeps everybody else away
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.width * self.height)
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: made in `new` and not used after this
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// The font Windows uses for its own texts.
fn system_font() -> String {
    let mut metrics = NONCLIENTMETRICSW { cbSize: size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
    // SAFETY: the structure is as large as it says
    let known = unsafe { SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, metrics.cbSize, Some((&raw mut metrics).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let name = String::from_utf16_lossy(metrics.lfMessageFont.lfFaceName.split(|c| *c == 0).next().unwrap_or(&[]));
    if known.is_err() || name.is_empty() { "Segoe UI".into() } else { name }
}

pub struct Letters {
    write: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    scratch: Dib,
    system_font: String,
    locale: HSTRING,
    formats: HashMap<String, IDWriteTextFormat>,
}

struct Layout {
    layout: IDWriteTextLayout,
    width: f64,
    height: f64,
    /// How far the lines were moved to the right to centre them in a box of their own width.
    shift: f64,
}

impl Letters {
    pub fn new(locale: &str) -> Result<Self> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: plain calls, everything is owned by the returned objects
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let draw: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = draw.CreateDCRenderTarget(&properties)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?;
            Ok(Self { write, target, brush, scratch: Dib::new(1, 1)?, system_font: system_font(), locale: HSTRING::from(locale), formats: HashMap::new() })
        }
    }

    /// Names of the installed fonts, as the user knows them.
    pub fn families(&self) -> Vec<String> {
        // SAFETY: plain calls with buffers of the right size
        let names = unsafe {
            let mut collection = None;
            if self.write.GetSystemFontCollection(&mut collection, false).is_err() {
                return vec![];
            }
            let Some(collection) = collection else { return vec![] };
            (0..collection.GetFontFamilyCount()).filter_map(|i| {
                let names = collection.GetFontFamily(i).ok()?.GetFamilyNames().ok()?;
                let (mut index, mut exists) = (0, Default::default());
                names.FindLocaleName(&self.locale, &mut index, &mut exists).ok()?;
                let index = if exists.as_bool() { index } else { 0 };
                let mut buffer = vec![0u16; names.GetStringLength(index).ok()? as usize + 1];
                names.GetString(index, &mut buffer).ok()?;
                buffer.pop();
                String::from_utf16(&buffer).ok()
            }).collect::<std::collections::BTreeSet<_>>()
        };
        names.into_iter().collect()
    }

    fn format(&mut self, font: &Font, fit: Fit) -> Result<IDWriteTextFormat> {
        let is_centered = matches!(fit, Fit::Centered(_));
        let key = format!("{font:?} {is_centered}");
        if let Some(format) = self.formats.get(&key) {
            return Ok(format.clone());
        }
        let family = HSTRING::from(if font.family.is_empty() { &self.system_font } else { &font.family });
        // SAFETY: plain calls
        let format = unsafe {
            let format = self.write.CreateTextFormat(&family, None, DWRITE_FONT_WEIGHT(font.weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, font.size as f32, &self.locale)?;
            // The letters in the middle of the line height, as browsers do it
            let probe = self.write.CreateTextLayout(&HSTRING::from("Ag"), &format, 1000.0, 1000.0)?;
            let mut metrics = [DWRITE_LINE_METRICS::default()];
            let mut count = 0;
            probe.GetLineMetrics(Some(&mut metrics), &mut count)?;
            let line = (font.size * font.line_height) as f32;
            format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, (line - metrics[0].height) / 2.0 + metrics[0].baseline)?;
            if is_centered {
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            format
        };
        if self.formats.len() > 64 {
            self.formats.clear();
        }
        self.formats.insert(key, format.clone());
        Ok(format)
    }

    fn layout(&mut self, text: &str, font: &Font, fit: Fit) -> Result<Layout> {
        let format = self.format(font, fit)?;
        let text: Vec<u16> = text.encode_utf16().map(|c| if matches!(c, 10 | 13) { 32 } else { c }).collect();
        let room = match fit {
            Fit::Line => MAX_WIDTH,
            Fit::Ellipsis(w) | Fit::Centered(w) | Fit::Wrapped(w) => w.clamp(1.0, MAX_WIDTH),
        };
        // SAFETY: plain calls; ranges beyond the end of the text are allowed
        unsafe {
            let layout = self.write.CreateTextLayout(&text, &format, room as f32, 100_000.0)?;
            if matches!(fit, Fit::Line | Fit::Ellipsis(_)) {
                layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            }
            if matches!(fit, Fit::Ellipsis(_)) {
                let sign = self.write.CreateEllipsisTrimmingSign(&layout)?;
                layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &sign)?;
            }
            if font.spacing != 0.0 {
                let range = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, (font.spacing * font.size) as f32, 0.0, range)?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let width = match fit {
                Fit::Line => m.widthIncludingTrailingWhitespace as f64,
                Fit::Ellipsis(w) => (m.widthIncludingTrailingWhitespace as f64).min(w),
                _ => m.width as f64,
            };
            let shift = if matches!(fit, Fit::Centered(_)) { m.left as f64 } else { 0.0 };
            Ok(Layout { layout, width, height: m.height as f64, shift })
        }
    }

    fn draw(&mut self, l: &Layout) -> Result<Mask> {
        let (width, height) = ((l.width + 2.0 * MARGIN).ceil().min(MAX_WIDTH) as usize, (l.height + 2.0 * MARGIN).ceil().min(MAX_WIDTH) as usize);
        if width > self.scratch.width || height > self.scratch.height {
            self.scratch = Dib::new(width.max(self.scratch.width), height.max(self.scratch.height))?;
        }
        let area = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
        // SAFETY: the target draws into the scratch picture, which is at least as large as `area`
        unsafe {
            self.target.BindDC(self.scratch.dc(), &area)?;
            self.target.BeginDraw();
            self.target.Clear(None);
            let origin = Vector2 { x: (MARGIN - l.shift) as f32, y: MARGIN as f32 };
            self.target.DrawTextLayout(origin, &l.layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            self.target.EndDraw(None, None)?;
        }
        let mut mask = Mask::new(width, height);
        (mask.left, mask.top) = (-MARGIN as i32, -MARGIN as i32);
        let row_len = self.scratch.width;
        for (from, to) in self.scratch.pixels().chunks_exact(row_len).zip(mask.data.chunks_exact_mut(width)) {
            for (p, a) in from.iter().zip(to) {
                *a = (p >> 24) as u8;
            }
        }
        // A long line must not keep its memory for the rest of the day
        if self.scratch.width * self.scratch.height > 1_000_000 {
            self.scratch = Dib::new(1, 1)?;
        }
        Ok(mask)
    }

    fn part_boxes(l: &Layout, parts: &[usize]) -> Result<Vec<Vec<Rect>>> {
        let mut start = 0;
        parts.iter().map(|len| {
            let mut found = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
            let mut count = 0;
            // SAFETY: plain call; when there are more boxes than room for them it only tells how many
            let look = |found: &mut Vec<_>, count: &mut u32| unsafe { l.layout.HitTestTextRange(start, *len as u32, 0.0, 0.0, Some(found), count) };
            if let Err(err) = look(&mut found, &mut count) {
                if count as usize <= found.len() {
                    return Err(err);
                }
                found.resize(count as usize, Default::default());
                look(&mut found, &mut count)?;
            }
            start += *len as u32;
            Ok(found[..count as usize].iter().map(|b| Rect { x: b.left as f64 - l.shift, y: b.top as f64, width: b.width as f64, height: b.height as f64 }).collect())
        }).collect()
    }

    fn try_shape(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize]) -> Result<Shaped> {
        let layout = self.layout(text, font, fit)?;
        Ok(Shaped { letters: self.draw(&layout)?, width: layout.width, height: layout.height, parts: Self::part_boxes(&layout, parts).unwrap_or_default() }) // without them it is only not coloured
    }
}

/// Without letters the rest still works, so a failure (no memory, a broken font) only leaves the text out.
impl Shaper for Letters {
    fn size(&mut self, text: &str, font: &Font, fit: Fit) -> (f64, f64) {
        self.layout(text, font, fit).map_or((0.0, font.size * font.line_height), |l| (l.width, l.height))
    }
    fn shape(&mut self, text: &str, font: &Font, fit: Fit, parts: &[usize]) -> Shaped {
        self.try_shape(text, font, fit, parts).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_over_many_lines_is_shown_and_can_be_coloured() {
        let mut letters = crate::testing::letters("zh-TW");
        let font = Font { family: String::new(), size: 20.0, weight: 400, spacing: 0.0, line_height: 1.5 };
        for text in ["字".repeat(60), "أنا I أنت you هو he هي she نحن we هم they أنتم all".into()] {
            let len = text.encode_utf16().count();
            let shaped = letters.shape(&text, &font, Fit::Wrapped(100.0), &[len]);
            assert!(shaped.letters.data.iter().any(|a| *a > 0), "{text}");
            assert!(shaped.parts.len() == 1 && shaped.parts[0].len() > 8, "{text}: {:?}", shaped.parts);
        }
    }
}
