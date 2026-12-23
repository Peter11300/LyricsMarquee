//! Where the lyrics bar goes and how wide it is, without touching a window. All numbers are in 96-dpi units.

pub const MIN_OVERLAY_WIDTH: f64 = 360.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

pub fn clamp_overlay_width(width: f64, area_width: f64) -> f64 {
    width.min(area_width).max(MIN_OVERLAY_WIDTH).round()
}

/// New (x, width) while the user pulls one of the side handles to `edge_x`. Preset positions stay centred, so both
/// sides move together; a bar that was dragged somewhere only moves the pulled side.
pub fn resize_from_edge(bounds: Rect, edge: Edge, edge_x: f64, keep_centered: bool, area_width: f64) -> (f64, f64) {
    if keep_centered {
        let center = bounds.x + bounds.width / 2.0;
        let width = clamp_overlay_width(2.0 * (edge_x - center).abs(), area_width);
        return ((center - width / 2.0).round(), width);
    }
    match edge {
        Edge::Left => {
            let width = clamp_overlay_width(bounds.right() - edge_x, area_width);
            (bounds.right() - width, width)
        }
        Edge::Right => (bounds.x, clamp_overlay_width(edge_x - bounds.x, area_width)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Top,
    Center,
    Bottom,
    /// Dragged there by the user.
    Custom { x: f64, y: f64 },
}

#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub full_width: bool,
    /// `None` = lyrics on the whole screen
    pub lines: Option<u32>,
    pub font_size: f64,
    pub show_badge: bool,
    pub custom_width: Option<f64>,
}

fn overlay_height(shape: &Shape, lines: u32, area: Rect) -> f64 {
    let by_font = |large, medium, small| if shape.font_size >= 32.0 { large } else if shape.font_size >= 26.0 { medium } else { small };
    match lines {
        0 | 1 => by_font(84.0, 74.0, 62.0),
        2 => by_font(116.0, 98.0, 82.0),
        _ => {
            let header = if shape.show_badge { 38.0 } else { 12.0 };
            (header + 36.0 + lines as f64 * (shape.font_size * 1.72).round()).min(area.height - 24.0)
        }
    }
}

/// `area` is the primary work area, `screen_at` finds the screen nearest to a point: all of it, and its work area.
pub fn overlay_bounds(shape: &Shape, place: Place, area: Rect, screen_at: impl Fn(f64, f64) -> (Rect, Rect)) -> Rect {
    let Some(lines) = shape.lines else { return area };
    let size_in = |room: Rect| {
        let width = match shape.custom_width {
            _ if shape.full_width => area.width,
            Some(width) if width > 0.0 => clamp_overlay_width(width, room.width),
            _ if lines >= 3 => (area.width * 0.76).round().min(1080.0),
            _ => (area.width * 0.72).round().min(980.0),
        };
        (width.min(room.width), overlay_height(shape, lines, room))
    };
    let (width, height) = size_in(area);
    if let Place::Custom { x, y } = place {
        let (all, near) = screen_at(x + width / 2.0, y + height / 2.0);
        let (narrower, height) = size_in(near);
        // Nobody puts more than half of it beyond the edge: the screen it was on is gone
        let is_here = all.contains(x + width / 2.0, y + height / 2.0) && narrower == width;
        let width = narrower;
        let x = if is_here { x } else { x.min(near.right() - width).max(near.x) };
        return Rect { x: x.round(), y: y.round().min(near.bottom() - height).max(near.y), width, height };
    }
    let x = (area.x + (area.width - width) / 2.0).round();
    let gap = |size| if shape.full_width { 0.0 } else { size };
    let (x, y) = match place {
        Place::Top => (x, area.y + gap(12.0)),
        Place::Center => (x, area.y + ((area.height - height) / 2.0).round()),
        Place::Bottom | Place::Custom { .. } => (x, area.bottom() - height - gap(14.0)),
    };
    Rect { x, y, width, height }
}

/// A screen in real pixels, with how many of them make one unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub all: Rect,
    pub work: Rect,
    pub scale: f64,
}

/// All screens, the primary one (at 0, 0) first. Positions in the settings are in units; those of the Electron version
/// mean the same place.
#[derive(Clone, Debug, PartialEq)]
pub struct Screens(pub Vec<Screen>);

impl Screens {
    /// Where the screen begins in units: next to the primary one, however large each of them is.
    fn origin(&self, screen: &Screen) -> (f64, f64) {
        let primary = &self.0[0];
        // ponytail: right for up to one screen in each direction; further ones may leave a gap when their scales differ
        let along = |start: f64, size: f64, primary_size: f64| {
            if start >= primary_size {
                primary_size / primary.scale + (start - primary_size) / screen.scale
            } else if start + size <= 0.0 {
                start / screen.scale
            } else {
                start / primary.scale
            }
        };
        (along(screen.all.x, screen.all.width, primary.all.width), along(screen.all.y, screen.all.height, primary.all.height))
    }

    fn units(&self, screen: &Screen, pixels: Rect) -> Rect {
        let (x, y) = self.origin(screen);
        let s = screen.scale;
        Rect { x: x + (pixels.x - screen.all.x) / s, y: y + (pixels.y - screen.all.y) / s, width: pixels.width / s, height: pixels.height / s }
    }

    fn nearest(&self, x: f64, y: f64, rect: impl Fn(&Screen) -> Rect) -> &Screen {
        let distance = |s: &&Screen| {
            let r = rect(s);
            (r.x - x).max(x - r.right() + 1.0).max(0.0).hypot((r.y - y).max(y - r.bottom() + 1.0).max(0.0))
        };
        self.0.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).expect("there is always a screen")
    }

    /// Place and size of the bar in pixels, and the scale to draw it with.
    pub fn place_bar(&self, shape: &Shape, place: Place) -> (Rect, f64) {
        let at = |x, y| self.nearest(x, y, |s| self.units(s, s.all));
        let bounds = overlay_bounds(shape, place, self.units(&self.0[0], self.0[0].work), |x, y| { let s = at(x, y); (self.units(s, s.all), self.units(s, s.work)) });
        let screen = if let Place::Custom { .. } = place { at(bounds.x + bounds.width / 2.0, bounds.y + bounds.height / 2.0) } else { &self.0[0] };
        let (left, top) = self.origin(screen);
        let s = screen.scale;
        let rect = Rect { x: (screen.all.x + (bounds.x - left) * s).round(), y: (screen.all.y + (bounds.y - top) * s).round(), width: (bounds.width * s).round(), height: (bounds.height * s).round() };
        (rect, s)
    }

    /// The screen with the middle of `pixels` on it.
    pub fn around(&self, pixels: Rect) -> &Screen {
        self.nearest(pixels.x + pixels.width / 2.0, pixels.y + pixels.height / 2.0, |s| s.all)
    }

    /// Upper left corner in units, as it is kept in the settings.
    pub fn corner(&self, pixels: Rect) -> (f64, f64) {
        let r = self.units(self.around(pixels), pixels);
        (r.x, r.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0.0, y: 0.0, width: 1920.0, height: 1040.0 };
    const SHAPE: Shape = Shape { full_width: false, lines: Some(5), font_size: 21.0, show_badge: true, custom_width: None };

    fn bounds(shape: Shape, place: Place) -> Rect {
        overlay_bounds(&shape, place, AREA, |_, _| (Rect { height: 1080.0, ..AREA }, AREA))
    }

    #[test]
    fn preset_places() {
        let height = 38.0 + 36.0 + 5.0 * 36.0;
        assert_eq!(bounds(SHAPE, Place::Bottom), Rect { x: 420.0, y: 1040.0 - height - 14.0, width: 1080.0, height });
        assert_eq!(bounds(SHAPE, Place::Top).y, 12.0);
        assert_eq!(bounds(Shape { full_width: true, lines: Some(1), ..SHAPE }, Place::Bottom), Rect { x: 0.0, y: 978.0, width: 1920.0, height: 62.0 });
        assert_eq!(bounds(Shape { lines: None, ..SHAPE }, Place::Center), AREA);
        assert_eq!(bounds(Shape { lines: Some(2), font_size: 40.0, ..SHAPE }, Place::Center), Rect { x: 470.0, y: 462.0, width: 980.0, height: 116.0 });
    }

    #[test]
    fn a_dragged_bar_can_always_be_reached() {
        for (x, y) in [(-9000.0, -9000.0), (9000.0, 9000.0), (300.0, 200.0), (f64::MIN, f64::MAX)] {
            let b = bounds(SHAPE, Place::Custom { x, y });
            assert!(b.right() >= AREA.x + 120.0 && b.x <= AREA.right() - 120.0 && b.y >= AREA.y && b.bottom() <= AREA.bottom(), "{b:?}");
        }
        assert_eq!(bounds(SHAPE, Place::Custom { x: 300.0, y: 200.0 }).x, 300.0);
        // Partly beyond the edge, as somebody may want it
        let one = Shape { lines: Some(1), ..SHAPE };
        // Also when it was let go over the taskbar
        for (shape, y) in [(SHAPE, 200.0), (one, 1015.0), (one, 1040.0)] {
            assert_eq!([-480.0, 1300.0].map(|x| bounds(shape, Place::Custom { x, y }).x), [-480.0, 1300.0]);
        }
    }

    #[test]
    fn a_bar_whose_screen_is_gone_comes_back_as_a_whole() {
        let primary = screen(0.0, 0.0, 1920.0, 1080.0, 1.0);
        let shape = Shape { lines: Some(2), ..SHAPE };
        for (second, scale) in [((1920.0, 0.0), 1.0), ((-2560.0, 0.0), 1.0), ((1920.0, -500.0), 1.5), ((0.0, 1080.0), 1.0), ((0.0, -1440.0), 2.0)] {
            let both = Screens(vec![primary, screen(second.0, second.1, 2560.0, 1440.0, scale)]);
            for part in [0.1, 0.5, 0.9] {
                let s = &both.0[1];
                let there = Rect { x: (s.all.x + (s.all.width - 980.0 * scale) * part).round(), y: s.all.y + 300.0, width: 980.0 * scale, height: 82.0 * scale };
                let (x, y) = both.corner(there);
                let place = Place::Custom { x, y };
                let is_there = || {
                    let (bar, s) = both.place_bar(&shape, place);
                    s == scale && (bar.x - there.x).abs() <= scale && (bar.y - there.y).abs() <= scale && bar.width == there.width
                };
                assert!(is_there());
                let (bar, _) = Screens(vec![primary]).place_bar(&shape, place);
                assert!(bar.x >= 0.0 && bar.right() <= 1920.0 && bar.y >= 0.0 && bar.bottom() <= 1040.0, "{second:?} {part}: {bar:?}");
                // The place in the settings is still the old one, for when the screen is back
                assert!(is_there());
            }
        }
    }

    #[test]
    fn a_bar_fits_the_screen_it_was_dragged_to() {
        let small = screen(3840.0, 0.0, 1366.0, 768.0, 1.0);
        let screens = Screens(vec![screen(0.0, 0.0, 3840.0, 2160.0, 1.0), small]);
        let shape = Shape { lines: Some(11), font_size: 40.0, custom_width: Some(3000.0), ..SHAPE };
        let (bar, _) = screens.place_bar(&shape, Place::Custom { x: 3840.0, y: 100.0 });
        assert!(bar.x >= 3840.0 && bar.right() <= small.all.right() && bar.y >= 0.0 && bar.bottom() <= small.work.bottom(), "{bar:?}");
        // On the left: it becomes narrower, and nothing of it is left outside
        let small = screen(-1366.0, 0.0, 1366.0, 768.0, 1.0);
        let screens = Screens(vec![screen(0.0, 0.0, 3840.0, 2160.0, 1.0), small]);
        let (bar, _) = screens.place_bar(&shape, Place::Custom { x: -2000.0, y: 100.0 });
        assert!(bar.x >= -1366.0 && bar.right() <= 0.0, "{bar:?}");
    }

    #[test]
    fn pulling_a_handle() {
        let b = Rect { x: 400.0, y: 0.0, width: 1000.0, height: 80.0 };
        assert_eq!(resize_from_edge(b, Edge::Right, 1500.0, true, 1920.0), (300.0, 1200.0));
        assert_eq!(resize_from_edge(b, Edge::Left, 300.0, true, 1920.0), (300.0, 1200.0));
        assert_eq!(resize_from_edge(b, Edge::Left, 300.0, false, 1920.0), (300.0, 1100.0));
        assert_eq!(resize_from_edge(b, Edge::Right, 1500.0, false, 1920.0), (400.0, 1100.0));
        // The other side stays where it is when the smallest width is reached
        assert_eq!(resize_from_edge(b, Edge::Left, 1390.0, false, 1920.0), (1040.0, 360.0));
        assert_eq!(resize_from_edge(b, Edge::Right, 9000.0, false, 1920.0), (400.0, 1920.0));
    }

    fn screen(x: f64, y: f64, width: f64, height: f64, scale: f64) -> Screen {
        Screen { all: Rect { x, y, width, height }, work: Rect { x, y, width, height: height - 40.0 * scale }, scale }
    }

    #[test]
    fn a_place_is_the_same_after_going_through_the_settings() {
        let sets = [
            vec![screen(0.0, 0.0, 1920.0, 1080.0, 1.0)],
            vec![screen(0.0, 0.0, 2560.0, 1440.0, 1.5), screen(2560.0, 0.0, 1920.0, 1080.0, 1.0)],
            vec![screen(0.0, 0.0, 2560.0, 1440.0, 1.5), screen(-1920.0, 200.0, 1920.0, 1080.0, 1.0)],
            vec![screen(0.0, 0.0, 1920.0, 1080.0, 1.0), screen(100.0, -2160.0, 3840.0, 2160.0, 2.0)],
        ];
        for screens in sets.map(Screens) {
            for s in &screens.0 {
                let bar = Rect { x: s.all.x + 30.0 * s.scale, y: s.all.y + 60.0 * s.scale, width: 980.0 * s.scale, height: 62.0 * s.scale };
                let (x, y) = screens.corner(bar);
                let shape = Shape { lines: Some(1), custom_width: Some(980.0), ..SHAPE };
                assert_eq!(screens.place_bar(&shape, Place::Custom { x, y }), (bar, s.scale), "{screens:?}");
            }
            let (bar, scale) = screens.place_bar(&SHAPE, Place::Bottom);
            assert!(scale == screens.0[0].scale && screens.0[0].work.contains(bar.x, bar.y) && bar.bottom() <= screens.0[0].work.bottom());
        }
        // Screens of one size: the same as real pixels
        let screens = Screens(vec![screen(0.0, 0.0, 1920.0, 1080.0, 1.0), screen(-1920.0, 0.0, 1920.0, 1080.0, 1.0), screen(-3840.0, 0.0, 1920.0, 1080.0, 1.0)]);
        assert_eq!(screens.corner(Rect { x: -3000.0, y: 5.0, width: 400.0, height: 60.0 }), (-3000.0, 5.0));
    }
}
