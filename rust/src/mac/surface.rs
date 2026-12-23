//! Brings drawn pixels to the screen, through memory the window server reads as well.

use crate::paint::Area;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{kCGColorSpaceSRGB, CGColorSpace};
use objc2_io_surface::*;
use objc2_quartz_core::{CALayer, CATransaction};

const BGRA: i32 = i32::from_be_bytes(*b"BGRA"); // a u32 of 0xAARRGGBB, as it is in memory
/// One on the screen, one on its way there, one to write to.
const MOST: usize = 3;

pub struct Surface {
    /// Kept between two pictures, as only what has changed is drawn again.
    pub pixels: Vec<u32>,
    pub width: usize,
    pub height: usize,
    /// Each with the part that is not up to date in it.
    shared: Vec<(CFRetained<IOSurfaceRef>, Option<Area>)>,
    /// Which one of `shared` was shown last.
    shown: usize,
}

fn new_shared(width: usize, height: usize) -> Option<CFRetained<IOSurfaceRef>> {
    let [w, h, bytes, format] = [width as i32, height as i32, 4, BGRA].map(CFNumber::new_i32);
    // SAFETY: names of the system, with the numbers they ask for
    unsafe {
        let keys = [kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement, kIOSurfacePixelFormat];
        let properties = CFDictionary::<CFString, CFNumber>::from_slices(&keys, &[&w, &h, &bytes, &format]);
        let surface = IOSurfaceRef::new(properties.as_opaque())?;
        // Without it the colours would be too bright on a screen that can show more of them
        let colors = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).and_then(|space| space.property_list());
        if let Some(colors) = colors {
            surface.set_value(kIOSurfaceColorSpace, AsRef::<CFType>::as_ref(&*colors));
        }
        Some(surface)
    }
}

impl Surface {
    pub fn new(width: usize, height: usize) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        Self { pixels: vec![0; width * height], width, height, shared: vec![], shown: 0 }
    }

    pub fn whole(&self) -> Area {
        Area { x0: 0, y0: 0, x1: self.width, y1: self.height }
    }

    /// One the window server is not reading right now.
    fn free(&mut self) -> Option<usize> {
        let free = (0..self.shared.len()).find(|i| *i != self.shown && !self.shared[*i].0.is_in_use());
        if free.is_some() {
            return free;
        }
        if self.shared.len() < MOST {
            self.shared.push((new_shared(self.width, self.height)?, Some(self.whole())));
            return Some(self.shared.len() - 1);
        }
        // All are taken: a picture that is half new is better than none
        Some((self.shown + 1) % MOST)
    }

    /// `changed`: what is new in `pixels` since the last time.
    pub fn show_in(&mut self, layer: &CALayer, changed: Area) {
        for (_, old) in &mut self.shared {
            *old = Some(old.map_or(changed, |old| old.with(changed)));
        }
        let Some(index) = self.free() else { return };
        let (surface, old) = &mut self.shared[index];
        let area = old.unwrap_or(changed);
        let row = surface.bytes_per_row() / 4;
        // SAFETY: between lock and unlock the memory is ours: `height` rows of `row` pixels, each at least `width` long
        unsafe {
            if surface.lock(IOSurfaceLockOptions::empty(), std::ptr::null_mut()) != 0 {
                return;
            }
            let start = surface.base_address().cast::<u32>().as_ptr();
            for (y, from) in (area.y0..area.y1).zip(area.rows(self.width)) {
                let from = &self.pixels[from];
                std::ptr::copy_nonoverlapping(from.as_ptr(), start.add(y * row + area.x0), from.len());
            }
            surface.unlock(IOSurfaceLockOptions::empty(), std::ptr::null_mut());
        }
        *old = None;
        let contents: *const IOSurfaceRef = &**surface;
        at_once(|| {
            // SAFETY: a layer takes such a surface as its contents, and keeps it as long as it needs it
            unsafe { layer.setContents(Some(&*contents.cast::<AnyObject>())) };
        });
        self.shown = index;
    }
}

/// Without the soft transition layers make by themselves.
pub fn at_once(change: impl FnOnce()) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    change();
    CATransaction::commit();
}
