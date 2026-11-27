//! The view: which part of the sheet is on screen, and how large.
//!
//! The sheet is measured in grid units and the screen in pixels. The view
//! is a zoom, in pixels per grid unit, and the sheet point at the top left
//! of the screen.

/// A rectangle on the sheet, in grid units.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    /// The smallest rectangle around some points; `None` for no points.
    pub fn around(points: impl IntoIterator<Item = (f64, f64)>) -> Option<Rect> {
        points.into_iter().fold(None, |rect: Option<Rect>, (x, y)| {
            Some(match rect {
                None => Rect {
                    x0: x,
                    y0: y,
                    x1: x,
                    y1: y,
                },
                Some(rect) => Rect {
                    x0: rect.x0.min(x),
                    y0: rect.y0.min(y),
                    x1: rect.x1.max(x),
                    y1: rect.y1.max(y),
                },
            })
        })
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x0 <= other.x1 && other.x0 <= self.x1 && self.y0 <= other.y1 && other.y0 <= self.y1
    }

    pub fn contains(&self, (x, y): (f64, f64)) -> bool {
        self.x0 <= x && x <= self.x1 && self.y0 <= y && y <= self.y1
    }

    /// The rectangle grown by `by` on every side.
    pub fn grown(&self, by: f64) -> Rect {
        Rect {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }

    pub fn union(&self, other: &Rect) -> Rect {
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

/// The fewest and the most pixels a grid unit may take.
pub const MIN_ZOOM: f64 = 0.5;
pub const MAX_ZOOM: f64 = 200.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    /// The sheet point at the top left of the screen.
    pub origin: (f64, f64),
    /// Pixels per grid unit.
    pub zoom: f64,
    /// The size of the screen, in pixels.
    pub size: (f64, f64),
}

impl View {
    /// A view of the sheet's origin at a comfortable size.
    pub fn new(width: f64, height: f64) -> View {
        View {
            origin: (0.0, 0.0),
            zoom: 16.0,
            size: (width, height),
        }
    }

    pub fn to_screen(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            (x - self.origin.0) * self.zoom,
            (y - self.origin.1) * self.zoom,
        )
    }

    pub fn to_sheet(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (self.origin.0 + x / self.zoom, self.origin.1 + y / self.zoom)
    }

    /// The part of the sheet that is on screen.
    pub fn visible(&self) -> Rect {
        let (x1, y1) = self.to_sheet(self.size);
        Rect {
            x0: self.origin.0,
            y0: self.origin.1,
            x1,
            y1,
        }
    }

    /// Moves the sheet under the screen by a number of pixels, as a drag
    /// does: the sheet follows the pointer.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.origin.0 -= dx / self.zoom;
        self.origin.1 -= dy / self.zoom;
    }

    /// Zooms by `factor`, keeping the sheet point under the screen point
    /// `at` where it is, as a wheel over the pointer does.
    pub fn zoom_at(&mut self, at: (f64, f64), factor: f64) {
        let fixed = self.to_sheet(at);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.origin = (fixed.0 - at.0 / self.zoom, fixed.1 - at.1 / self.zoom);
    }

    /// Shows all of `bounds`, centered, with a margin of a tenth of the
    /// screen, no larger than is comfortable.
    pub fn fit(&mut self, bounds: Rect) {
        let (width, height) = (
            (bounds.x1 - bounds.x0).max(1.0),
            (bounds.y1 - bounds.y0).max(1.0),
        );
        let zoom = (self.size.0 * 0.8 / width).min(self.size.1 * 0.8 / height);
        self.zoom = zoom.clamp(MIN_ZOOM, 32.0);
        let center = ((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        self.origin = (
            center.0 - self.size.0 / self.zoom / 2.0,
            center.1 - self.size.1 / self.zoom / 2.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn screen_and_sheet_are_inverses() {
        let view = View {
            origin: (-3.5, 12.25),
            zoom: 7.0,
            size: (640.0, 400.0),
        };
        for point in [(0.0, 0.0), (10.0, -4.0), (123.5, 77.25)] {
            assert!(close(view.to_sheet(view.to_screen(point)), point));
        }
        assert!(close(view.to_screen(view.origin), (0.0, 0.0)));
        let visible = view.visible();
        assert!(close(
            (visible.x1, visible.y1),
            (-3.5 + 640.0 / 7.0, 12.25 + 400.0 / 7.0)
        ));
    }

    #[test]
    fn panning_follows_the_pointer() {
        let mut view = View::new(640.0, 400.0);
        let under = view.to_sheet((100.0, 100.0));
        view.pan(30.0, -20.0);
        assert!(close(view.to_sheet((130.0, 80.0)), under));
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut view = View {
            origin: (5.0, 5.0),
            zoom: 10.0,
            size: (640.0, 400.0),
        };
        let at = (321.0, 123.0);
        let under = view.to_sheet(at);
        for factor in [1.25, 1.25, 0.5, 3.0, 0.1] {
            view.zoom_at(at, factor);
            assert!(close(view.to_sheet(at), under), "after {factor}");
        }
        // The zoom stops at its limits, and still holds the point.
        for _ in 0..40 {
            view.zoom_at(at, 0.5);
        }
        assert_eq!(view.zoom, MIN_ZOOM);
        for _ in 0..40 {
            view.zoom_at(at, 2.0);
        }
        assert_eq!(view.zoom, MAX_ZOOM);
        assert!(close(view.to_sheet(at), under));
    }

    #[test]
    fn fitting_shows_everything_centered() {
        let mut view = View::new(640.0, 400.0);
        let bounds = Rect {
            x0: 2.0,
            y0: 4.0,
            x1: 44.0,
            y1: 17.0,
        };
        view.fit(bounds);
        let visible = view.visible();
        assert!(
            visible.contains((bounds.x0, bounds.y0)) && visible.contains((bounds.x1, bounds.y1))
        );
        let center = view.to_sheet((320.0, 200.0));
        assert!(close(center, (23.0, 10.5)));
        // 42 units across 80% of 640 pixels.
        assert!((view.zoom - 640.0 * 0.8 / 42.0).abs() < 1e-9);
        // Something tiny is not blown up to fill the screen.
        view.fit(Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 1.0,
            y1: 1.0,
        });
        assert_eq!(view.zoom, 32.0);
    }

    #[test]
    fn rectangles() {
        let rect = Rect::around([(1.0, 5.0), (-2.0, 3.0), (4.0, 4.0)]).unwrap();
        assert_eq!(
            rect,
            Rect {
                x0: -2.0,
                y0: 3.0,
                x1: 4.0,
                y1: 5.0
            }
        );
        assert_eq!(Rect::around([]), None);
        assert!(
            rect.intersects(&Rect {
                x0: 4.0,
                y0: 5.0,
                x1: 9.0,
                y1: 9.0
            }),
            "touching counts"
        );
        assert!(!rect.intersects(&Rect {
            x0: 4.1,
            y0: 0.0,
            x1: 9.0,
            y1: 9.0
        }));
        assert!(rect.grown(1.0).contains((-3.0, 6.0)) && !rect.contains((-3.0, 6.0)));
    }
}
