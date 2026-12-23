//! Drawing into memory: shapes and letters with soft edges on a transparent picture. Everything is in pixels.
//!
//! The lyrics bar changes little from frame to frame, so letters are kept as [`Mask`]s and only blended again. That is
//! cheaper than a graphics device, which costs more memory than the rest of the program.

use crate::appearance::Rgb;
use crate::geometry::Rect;

/// A colour that lets something through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub color: Rgb,
    pub alpha: f64,
}

pub const fn paint(color: Rgb, alpha: f64) -> Paint {
    Paint { color, alpha }
}

impl Paint {
    pub fn faded(self, by: f64) -> Self {
        Self { alpha: self.alpha * by, ..self }
    }
    /// On the way from `self` (0) to `other` (1).
    pub fn towards(self, other: Self, t: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * t;
        Self { color: mix_colors(self.color, other.color, t), alpha: mix(self.alpha, other.alpha) }
    }
}

pub fn mix_colors(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let mix = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t).round() as u8;
    Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// How much of each pixel is covered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
    /// Where the upper left pixel belongs, seen from the origin of whatever this is a picture of.
    pub left: i32,
    pub top: i32,
}

impl Mask {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, data: vec![0; width * height], left: 0, top: 0 }
    }

    /// The same with `by` empty pixels on every side.
    pub fn padded(&self, by: usize) -> Self {
        let mut out = Self::new(self.width + 2 * by, self.height + 2 * by);
        (out.left, out.top) = (self.left - by as i32, self.top - by as i32);
        for y in 0..self.height {
            let at = (y + by) * out.width + by;
            out.data[at..at + self.width].copy_from_slice(&self.data[y * self.width..][..self.width]);
        }
        out
    }

    /// Like a CSS shadow with this blur radius (a Gaussian of half that size), made larger so nothing is cut off.
    pub fn blurred(&self, radius: f64) -> Self {
        let sigma = radius / 2.0;
        // Three box filters are as good as a Gaussian
        let box_radius = (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round().max(0.0) as usize;
        let mut out = self.padded(3 * box_radius);
        if box_radius > 0 && out.width > 0 && out.height > 0 {
            let (w, h) = (out.width, out.height);
            let mut line = vec![0u8; w.max(h)];
            for _ in 0..3 {
                for y in 0..h {
                    box_blur(&mut out.data[y * w..(y + 1) * w], 1, w, box_radius, &mut line);
                }
                for x in 0..w {
                    box_blur(&mut out.data[x..], w, h, box_radius, &mut line);
                }
            }
        }
        out
    }

    /// Covered by either: `other`, moved by (dx, dy) and weakened, is added to this one.
    pub fn add(&mut self, other: &Self, dx: i32, dy: i32, strength: f64) {
        let strength = (strength * 256.0).round() as u32;
        let (dx, dy) = (other.left + dx - self.left, other.top + dy - self.top);
        for y in 0..other.height as i32 {
            for x in 0..other.width as i32 {
                let (tx, ty) = (x + dx, y + dy);
                if tx >= 0 && ty >= 0 && tx < self.width as i32 && ty < self.height as i32 {
                    let a = other.data[y as usize * other.width + x as usize] as u32 * strength / 256;
                    let d = &mut self.data[ty as usize * self.width + tx as usize];
                    *d = (*d as u32 + div255(a * (255 - *d as u32))) as u8;
                }
            }
        }
    }
}

fn box_blur(data: &mut [u8], step: usize, len: usize, radius: usize, line: &mut [u8]) {
    for i in 0..len {
        line[i] = data[i * step];
    }
    let size = 2 * radius as u32 + 1;
    let mut sum: u32 = line[..radius.min(len)].iter().map(|v| *v as u32).sum();
    for i in 0..len {
        if i + radius < len {
            sum += line[i + radius] as u32;
        }
        if i > radius {
            sum -= line[i - radius - 1] as u32;
        }
        data[i * step] = ((sum + size / 2) / size) as u8;
    }
}

/// Part of a picture, in whole pixels: from the upper left one up to, but without, the lower right one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    /// All pixels `rect` touches in a picture of this size.
    pub fn around(rect: Rect, width: usize, height: usize) -> Self {
        let within = |v: f64, most: usize| v.clamp(0.0, most as f64) as usize;
        let (x0, y0) = (within(rect.x.floor(), width), within(rect.y.floor(), height));
        Self { x0, y0, x1: within(rect.right().ceil(), width).max(x0), y1: within(rect.bottom().ceil(), height).max(y0) }
    }
    /// The smallest one with both in it.
    pub fn with(self, other: Self) -> Self {
        Self { x0: self.x0.min(other.x0), y0: self.y0.min(other.y0), x1: self.x1.max(other.x1), y1: self.y1.max(other.y1) }
    }
    /// Where its rows are in a picture `width` pixels wide.
    pub fn rows(self, width: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        (self.y0..self.y1).map(move |y| y * width + self.x0..y * width + self.x1)
    }
}

fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// The part of the picture that may be drawn on, with borders that fade out.
#[derive(Clone, Debug)]
pub struct Stage {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
    /// For each column / row inside; empty = everything is visible.
    fade_x: Vec<u8>,
    fade_y: Vec<u8>,
}

impl Stage {
    pub fn new(rect: Rect) -> Self {
        Self { x0: rect.x.round() as i32, y0: rect.y.round() as i32, x1: rect.right().round() as i32, y1: rect.bottom().round() as i32, fade_x: vec![], fade_y: vec![] }
    }

    fn fade(len: i32, part: f64) -> Vec<u8> {
        let len = len.max(0) as f64;
        (0..len as usize).map(|i| {
            let at = (i as f64 + 0.5) / len;
            ((at.min(1.0 - at) / part).clamp(0.0, 1.0) * 255.0).round() as u8
        }).collect()
    }
    /// The left and right `part` of it fade out.
    pub fn fading_sides(mut self, part: f64) -> Self {
        self.fade_x = Self::fade(self.x1 - self.x0, part);
        self
    }
    pub fn fading_ends(mut self, part: f64) -> Self {
        self.fade_y = Self::fade(self.y1 - self.y0, part);
        self
    }

    /// Only what is in `rect` as well.
    pub fn within(&self, rect: Rect) -> Self {
        let r = Self::new(rect);
        let mut out = self.clone();
        (out.x0, out.y0) = (self.x0.max(r.x0), self.y0.max(r.y0));
        (out.x1, out.y1) = (self.x1.min(r.x1).max(out.x0), self.y1.min(r.y1).max(out.y0));
        let cut = |fade: &[u8], from: i32, to: i32| if fade.is_empty() { vec![] } else { fade[(from as usize).min(fade.len())..(to as usize).min(fade.len())].to_vec() };
        out.fade_x = cut(&self.fade_x, out.x0 - self.x0, out.x1 - self.x0);
        out.fade_y = cut(&self.fade_y, out.y0 - self.y0, out.y1 - self.y0);
        out
    }

    fn row(&self, y: i32) -> u32 {
        self.fade_y.get((y - self.y0) as usize).map_or(255, |f| *f as u32)
    }
    fn column(&self, x: i32) -> u32 {
        self.fade_x.get((x - self.x0) as usize).map_or(255, |f| *f as u32)
    }
}

/// A picture as Windows wants it: 0xAARRGGBB, colours already multiplied by alpha, first row on top.
pub struct Canvas<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a mut [u32],
}

/// Alpha 0..=255 on top of what is there.
fn blend(pixel: &mut u32, color: Rgb, alpha: u32) {
    if alpha == 0 {
        return;
    }
    let keep = 255 - alpha;
    let part = |shift: u32, c: u32| div255(c * alpha + ((*pixel >> shift) & 255) * keep) << shift;
    *pixel = part(24, 255) | part(16, color.0 as u32) | part(8, color.1 as u32) | part(0, color.2 as u32);
}

impl Canvas<'_> {
    pub fn whole(&self) -> Stage {
        Stage::new(Rect { x: 0.0, y: 0.0, width: self.width as f64, height: self.height as f64 })
    }

    fn clip(&self, stage: &Stage) -> (i32, i32, i32, i32) {
        (stage.x0.max(0), stage.y0.max(0), stage.x1.min(self.width as i32), stage.y1.min(self.height as i32))
    }

    /// `coverage` 0..=1 for the middle of each pixel in `area`.
    fn shape(&mut self, area: Rect, fill: Paint, stage: &Stage, coverage: impl Fn(f64, f64) -> f64) {
        let (x0, y0, x1, y1) = self.clip(stage);
        let strength = fill.alpha.clamp(0.0, 1.0) * 255.0;
        for y in y0.max(area.y.floor() as i32)..y1.min(area.bottom().ceil() as i32) {
            for x in x0.max(area.x.floor() as i32)..x1.min(area.right().ceil() as i32) {
                let covered = coverage(x as f64 + 0.5, y as f64 + 0.5);
                if covered > 0.0 {
                    let alpha = (covered.min(1.0) * strength).round() as u32 * stage.row(y) * stage.column(x) / (255 * 255);
                    blend(&mut self.pixels[y as usize * self.width + x as usize], fill.color, alpha);
                }
            }
        }
    }

    pub fn round_rect(&mut self, rect: Rect, radius: f64, fill: Paint, stage: &Stage) {
        self.shape(rect, fill, stage, |x, y| 0.5 - distance(rect, radius, x, y));
    }

    /// From left to right.
    pub fn gradient(&mut self, rect: Rect, radius: f64, [from, middle, to]: [Rgb; 3], stage: &Stage) {
        for x in rect.x as i32..rect.right() as i32 {
            let at = (x as f64 - rect.x) / rect.width * 2.0;
            let color = if at < 1.0 { mix_colors(from, middle, at) } else { mix_colors(middle, to, at - 1.0) };
            let column = stage.within(Rect { x: x as f64, width: 1.0, ..rect });
            self.round_rect(rect, radius, paint(color, 1.0), &column);
        }
    }

    /// A line of this width along the inside of the border.
    pub fn frame(&mut self, rect: Rect, radius: f64, width: f64, line: Paint, stage: &Stage) {
        self.shape(rect, line, stage, |x, y| {
            let d = distance(rect, radius, x, y);
            (0.5 - d).min(1.0) - (0.5 - (d + width)).clamp(0.0, 1.0)
        });
    }

    pub fn dashed_frame(&mut self, rect: Rect, radius: f64, width: f64, dash: f64, line: Paint, stage: &Stage) {
        self.shape(rect, line, stage, |x, y| {
            let d = distance(rect, radius, x, y);
            let beside = (x - rect.x).min(rect.right() - x) < (y - rect.y).min(rect.bottom() - y);
            let along = if beside { y - rect.y } else { x - rect.x };
            if (along / dash) as i64 % 2 == 0 { (0.5 - d).min(1.0) - (0.5 - (d + width)).clamp(0.0, 1.0) } else { 0.0 }
        });
    }

    /// The letters (or their shadow) with the origin at `x`, `y`. `x` may lie between two pixels, so moving text does
    /// not jump.
    pub fn mask(&mut self, mask: &Mask, x: f64, y: f64, fill: Paint, stage: &Stage) {
        let (cx0, cy0, cx1, cy1) = self.clip(stage);
        let x = x + mask.left as f64;
        let left = x.floor() as i32;
        let shift = ((x - x.floor()) * 256.0) as u32; // how much of each column moves on to the next pixel
        let top = y.round() as i32 + mask.top;
        let strength = (fill.alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        if strength == 0 {
            return;
        }
        for ty in top.max(cy0)..(top + mask.height as i32).min(cy1) {
            let row = &mask.data[(ty - top) as usize * mask.width..][..mask.width];
            let strength = div255(strength * stage.row(ty));
            for tx in left.max(cx0)..(left + mask.width as i32 + 1).min(cx1) {
                let i = (tx - left) as usize;
                let here = row.get(i).copied().unwrap_or(0) as u32;
                let before = if i > 0 { row[i - 1] as u32 } else { 0 };
                let covered = (here * (256 - shift) + before * shift) >> 8;
                if covered > 0 {
                    let alpha = div255(div255(covered * strength) * stage.column(tx));
                    blend(&mut self.pixels[ty as usize * self.width + tx as usize], fill.color, alpha);
                }
            }
        }
    }

    /// Like `mask`, but larger or smaller, with (cx, cy) of the mask's own origin system staying in place.
    #[allow(clippy::too_many_arguments)]
    pub fn mask_scaled(&mut self, mask: &Mask, x: f64, y: f64, scale: f64, (cx, cy): (f64, f64), fill: Paint, stage: &Stage) {
        if (scale - 1.0).abs() < 0.001 {
            return self.mask(mask, x, y, fill, stage);
        }
        if mask.width == 0 || mask.height == 0 {
            return;
        }
        let strength = (fill.alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        if strength == 0 {
            return;
        }
        let area = scaled_area(mask, x, y, scale, (cx, cy));
        let (x0, y0, x1, y1) = self.clip(stage);
        let columns = x0.max(area.x.floor() as i32)..x1.min(area.right().ceil() as i32);
        // For the middle of a pixel: the pixel of the mask before it, and how far it is on the way to the next one
        let source = |at: i32, origin: f64, c: f64, first: i32| {
            let m = (at as f64 + 0.5 - origin - c) / scale + c - first as f64 - 0.5;
            (m.floor() as i64, ((m - m.floor()) * 256.0) as u32)
        };
        let across: Vec<(i64, u32)> = columns.clone().map(|tx| source(tx, x, cx, mask.left)).collect();
        let row_of = |my: i64| if (0..mask.height as i64).contains(&my) { &mask.data[my as usize * mask.width..][..mask.width] } else { &[] };
        for ty in y0.max(area.y.floor() as i32)..y1.min(area.bottom().ceil() as i32) {
            let (my, down) = source(ty, y, cy, mask.top);
            let (upper, lower) = (row_of(my), row_of(my + 1));
            let strength = div255(strength * stage.row(ty));
            for (tx, (mx, right)) in columns.clone().zip(&across) {
                // Before the first one is as empty as after the last one
                let get = |row: &[u8], mx: i64| row.get(mx as usize).copied().unwrap_or(0) as u32;
                let between = |row: &[u8]| get(row, *mx) * (256 - right) + get(row, mx + 1) * right;
                let covered = (between(upper) * (256 - down) + between(lower) * down) >> 16;
                if covered > 0 {
                    let alpha = div255(div255(covered * strength) * stage.column(tx));
                    blend(&mut self.pixels[ty as usize * self.width + tx as usize], fill.color, alpha);
                }
            }
        }
    }

    /// Two eighth notes over the whole square canvas: the icon of the program.
    pub fn note(&mut self, color: Paint) {
        let stage = self.whole();
        let k = self.width as f64 / 32.0;
        let mut part = |x: f64, y: f64, width: f64, height: f64, radius: f64| self.round_rect(Rect { x: x * k, y: y * k, width: width * k, height: height * k }, radius * k, color, &stage);
        part(5.5, 19.5, 8.5, 8.0, 4.0);
        part(18.5, 17.0, 8.5, 8.0, 4.0);
        part(11.0, 8.0, 3.0, 16.0, 0.0);
        part(24.0, 5.0, 3.0, 16.0, 0.0);
        for i in 0..16 {
            part(11.0 + i as f64, 8.0 - i as f64 * 0.2, 1.0, 4.0, 0.0);
        }
    }

    /// The soft shadow of a box, only outside of it.
    pub fn box_shadow(&mut self, rect: Rect, radius: f64, blur: f64, dy: f64, fill: Paint, stage: &Stage) {
        let mut shape = Mask::new(rect.width.round() as usize, rect.height.round() as usize);
        let own = Rect { x: 0.0, y: 0.0, ..rect };
        for y in 0..shape.height {
            for x in 0..shape.width {
                shape.data[y * shape.width + x] = ((0.5 - distance(own, radius, x as f64 + 0.5, y as f64 + 0.5)).clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
        let shadow = shape.blurred(blur);
        let (left, top) = (rect.x + shadow.left as f64, rect.y + dy + shadow.top as f64);
        let area = Rect { x: left, y: top, width: shadow.width as f64, height: shadow.height as f64 };
        self.shape(area, fill, stage, |x, y| {
            let covered = shadow.data.get((y - top) as usize * shadow.width + (x - left) as usize).map_or(0.0, |v| *v as f64 / 255.0);
            covered * (0.5 + distance(rect, radius, x, y)).clamp(0.0, 1.0)
        });
    }
}

/// Where `mask_scaled` draws at most.
pub fn scaled_area(mask: &Mask, x: f64, y: f64, scale: f64, (cx, cy): (f64, f64)) -> Rect {
    let at = |v: i32, c: f64, origin: f64| origin + c + (v as f64 - c) * scale;
    Rect { x: at(mask.left, cx, x), y: at(mask.top, cy, y), width: mask.width as f64 * scale, height: mask.height as f64 * scale }
}

/// From the border of a box with round corners, negative inside.
fn distance(rect: Rect, radius: f64, x: f64, y: f64) -> f64 {
    let radius = radius.min(rect.width / 2.0).min(rect.height / 2.0);
    let dx = (x - rect.x - rect.width / 2.0).abs() - rect.width / 2.0 + radius;
    let dy = (y - rect.y - rect.height / 2.0).abs() - rect.height / 2.0 + radius;
    dx.max(dy).min(0.0) + dx.max(0.0).hypot(dy.max(0.0)) - radius
}

/// The picture as a PNG file.
pub fn png(width: usize, height: usize, pixels: &[u32]) -> Vec<u8> {
    use flate2::{write::ZlibEncoder, Compression, Crc};
    use std::io::Write;
    let mut raw = Vec::with_capacity(height * (width * 4 + 1));
    for row in pixels.chunks_exact(width) {
        raw.push(0);
        for p in row {
            let a = p >> 24;
            let plain = |shift: u32| ((p >> shift & 255) * 255).checked_div(a).unwrap_or(0).min(255) as u8;
            raw.extend([plain(16), plain(8), plain(0), a as u8]);
        }
    }
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());
    let data = packed.write_all(&raw).and_then(|_| packed.finish()).expect("writing to memory");
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend((width as u32).to_be_bytes());
    header.extend((height as u32).to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    for (kind, body) in [(b"IHDR", header), (b"IDAT", data), (b"IEND", vec![])] {
        out.extend((body.len() as u32).to_be_bytes());
        let mut crc = Crc::new();
        crc.update(kind);
        crc.update(&body);
        out.extend(kind);
        out.extend(body);
        out.extend(crc.sum().to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Rgb = Rgb(255, 255, 255);
    const RED: Rgb = Rgb(255, 0, 0);

    fn canvas(pixels: &mut [u32], width: usize) -> Canvas<'_> {
        Canvas { width, height: pixels.len() / width, pixels }
    }
    fn alpha(p: u32) -> u32 {
        p >> 24
    }

    #[test]
    fn colours_are_blended_like_everybody_does() {
        let mut p = 0;
        blend(&mut p, RED, 128);
        assert_eq!(p, 0x80800000);
        blend(&mut p, WHITE, 255);
        assert_eq!(p, 0xffffffff);
        blend(&mut p, Rgb(0, 0, 0), 128);
        assert_eq!(p, 0xff7f7f7f);
        // Never more colour than alpha, or Windows shows garbage
        let mut random = crate::testing::random(7);
        let mut p = 0u32;
        for _ in 0..20_000 {
            let mut c = || random(255.99) as u8;
            blend(&mut p, Rgb(c(), c(), c()), random(255.99) as u32);
            assert!([16, 8, 0].iter().all(|s| (p >> s & 255) <= alpha(p)), "{p:08x}");
            if random(20.0) < 1.0 {
                p = 0;
            }
        }
    }

    #[test]
    fn boxes_have_round_corners_and_stay_inside_the_stage() {
        let mut pixels = vec![0; 40 * 20];
        let mut c = canvas(&mut pixels, 40);
        let rect = Rect { x: 0.0, y: 0.0, width: 40.0, height: 20.0 };
        let stage = Stage::new(Rect { x: 0.0, y: 0.0, width: 30.0, height: 40.0 });
        c.round_rect(rect, 10.0, paint(RED, 1.0), &stage);
        assert_eq!((alpha(pixels[0]), alpha(pixels[20 * 40 / 2 + 5]), alpha(pixels[5 * 40 + 35])), (0, 255, 0));
        let mut pixels = vec![0; 40 * 20];
        canvas(&mut pixels, 40).frame(rect, 0.0, 1.0, paint(RED, 1.0), &stage);
        assert_eq!(pixels.iter().filter(|p| **p != 0).count(), 30 + 30 + 18, "one pixel wide, without the cut off side");
    }

    #[test]
    fn letters_can_stand_between_two_pixels_and_nothing_is_lost() {
        let mask = Mask { width: 2, height: 1, data: vec![200, 100], left: -1, top: 0 };
        for x in [3.0, 3.25, 3.5, 3.99] {
            let mut pixels = vec![0; 10];
            let mut c = canvas(&mut pixels, 10);
            let stage = c.whole();
            c.mask(&mask, x, 0.0, paint(WHITE, 1.0), &stage);
            let sum: u32 = pixels.iter().map(|p| alpha(*p)).sum();
            assert!((297..=300).contains(&sum), "{x}: {sum}");
            let middle = pixels.iter().enumerate().map(|(i, p)| i as f64 * alpha(*p) as f64).sum::<f64>() / sum as f64;
            assert!((middle - (x - 1.0 + 1.0 / 3.0)).abs() < 0.02, "{x}: {middle}");
        }
        // Partly and completely outside
        let mut pixels = vec![0; 10];
        let mut c = canvas(&mut pixels, 10);
        let stage = c.whole();
        for (x, y) in [(-0.5, 0.0), (10.5, 0.0), (-1e9, 0.0), (1e9, 5.0), (3.0, -7.0)] {
            c.mask(&mask, x, y, paint(WHITE, 1.0), &stage);
            c.mask_scaled(&mask, x, y, 1.1, (1.0, 0.5), paint(WHITE, 1.0), &stage);
        }
    }

    #[test]
    fn a_blur_spreads_but_keeps_the_amount() {
        let mut mask = Mask::new(9, 9);
        mask.data.fill(255);
        let soft = mask.blurred(10.0);
        let sum = |m: &Mask| m.data.iter().map(|v| *v as f64).sum::<f64>();
        assert!((sum(&soft) / sum(&mask) - 1.0).abs() < 0.03, "{}", sum(&soft) / sum(&mask));
        let row = &soft.data[soft.height / 2 * soft.width..][..soft.width];
        assert!(row.windows(2).take(soft.width / 2).all(|w| w[0] <= w[1]) && row[0] <= 2, "{row:?}");
        assert_eq!((soft.left, soft.top), (-((soft.width as i32 - 9) / 2), soft.left));
        // Turned by 90 degrees it is the same
        assert!((0..soft.width).all(|x| soft.data[soft.width / 2 * soft.width + x].abs_diff(soft.data[x * soft.width + soft.width / 2]) <= 1));
    }

    #[test]
    fn a_scaled_mask_keeps_its_middle() {
        let mut mask = Mask::new(20, 10);
        mask.data.fill(255);
        for scale in [0.93, 1.0, 1.09, 2.0] {
            let mut pixels = vec![0; 60 * 40];
            let mut c = canvas(&mut pixels, 60);
            let stage = c.whole();
            c.mask_scaled(&mask, 20.0, 15.0, scale, (10.0, 5.0), paint(WHITE, 1.0), &stage);
            let sum: f64 = pixels.iter().map(|p| alpha(*p) as f64 / 255.0).sum();
            assert!((sum / (200.0 * scale * scale) - 1.0).abs() < 0.04, "{scale}: {sum}");
            let middle = pixels.iter().enumerate().map(|(i, p)| (i % 60) as f64 * alpha(*p) as f64 / 255.0).sum::<f64>() / sum;
            assert!((middle + 0.5 - 30.0).abs() < 0.1, "{middle}");
        }
    }

    #[test]
    fn the_borders_of_the_stage_fade_out() {
        let mut pixels = vec![0; 100 * 100];
        let mut c = canvas(&mut pixels, 100);
        let all = Rect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 };
        let stage = Stage::new(all).fading_sides(0.1).fading_ends(0.2);
        c.round_rect(all, 0.0, paint(WHITE, 1.0), &stage.within(Rect { x: 0.0, y: 0.0, width: 50.0, height: 100.0 }));
        let at = |x: usize, y: usize| alpha(pixels[y * 100 + x]);
        assert!(at(0, 50) < 20 && at(30, 0) < 20 && at(30, 50) == 255 && at(49, 50) == 255 && at(50, 50) == 0);
        assert!((120..140).contains(&at(30, 10)));
    }
}
