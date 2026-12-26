//! Where the window opens: where it was the last time, as long as the person can still reach it
//! there. A screen can be gone, or have another size by now.

use serde::{Deserialize, Serialize};

/// Sizes here are in the unit of the screens, in which a letter is as big on every monitor.
pub const SMALLEST: Size = Size {
    width: 420.0,
    height: 480.0,
};
/// Wide enough for all three columns.
const USUAL: Size = Size {
    width: 1180.0,
    height: 820.0,
};
/// So much of the top of a window has to be on a screen, to be able to move it with the mouse.
const GRIP: Size = Size {
    width: 120.0,
    height: 24.0,
};
/// The usual window leaves something of the screen free.
const MARGIN: f64 = 24.0;
/// Room for the bar and the edges that the system draws around the window.
const FRAME: Size = Size {
    width: 16.0,
    height: 40.0,
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

/// Where the window is. The corner is counted in dots of the screen, as systems do it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub size: Size,
    pub is_maximized: bool,
}

/// The part of a monitor that windows can use, in dots.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// How many dots are one unit.
    pub scale: f64,
}

impl Screen {
    /// The size in units.
    fn size(&self) -> Size {
        let scale = if self.scale.is_finite() && self.scale > 0.0 {
            self.scale
        } else {
            1.0
        };
        Size {
            width: f64::from(self.width) / scale,
            height: f64::from(self.height) / scale,
        }
    }

    fn dots(&self, units: f64) -> f64 {
        let wide = self.size().width;
        if wide > 0.0 {
            units * f64::from(self.width) / wide
        } else {
            units
        }
    }

    /// Whether a window with this corner can be moved with the mouse on this screen.
    fn has_grip(&self, window: &Bounds) -> bool {
        let left = f64::from(window.x) - f64::from(self.x);
        let top = f64::from(window.y) - f64::from(self.y);
        let right = left + self.dots(window.size.width);
        let seen = right.min(f64::from(self.width)) - left.max(0.0);
        // The edge of a window that fills half of the screen lies a little outside of it.
        let edge = self.dots(FRAME.width);
        seen >= self.dots(GRIP.width)
            && top >= -edge
            && top + self.dots(GRIP.height) <= f64::from(self.height)
    }
}

/// Where the window opens. The first of the screens is the main one. `None` if there is nothing
/// to go by, then the system chooses.
pub fn choose(last: Option<Bounds>, screens: &[Screen]) -> Option<Bounds> {
    let last = last.filter(|b| b.size.width.is_finite() && b.size.height.is_finite());
    let known = last.and_then(|b| Some((b, screens.iter().find(|s| s.has_grip(&b))?)));
    if let Some((last, screen)) = known {
        return Some(Bounds {
            size: limit(last.size, screen, 0.0),
            ..last
        });
    }
    let screen = screens.first()?;
    let size = limit(last.map_or(USUAL, |b| b.size), screen, MARGIN);
    let start = |from: i32, all: u32, part: f64| {
        let free = (f64::from(all) - screen.dots(part)).max(0.0);
        // Half of a u32 always fits, and `as` stops at the largest number.
        from.saturating_add((free / 2.0) as i32)
    };
    Some(Bounds {
        x: start(screen.x, screen.width, size.width + FRAME.width),
        y: start(screen.y, screen.height, size.height + FRAME.height),
        size,
        is_maximized: last.is_some_and(|b| b.is_maximized),
    })
}

/// Not larger than the screen, and not smaller than the screens can be used.
fn limit(size: Size, screen: &Screen, margin: f64) -> Size {
    let all = screen.size();
    let most = |all: f64, frame: f64, least: f64| (all - frame - margin * 2.0).max(least);
    Size {
        width: size
            .width
            .clamp(SMALLEST.width, most(all.width, FRAME.width, SMALLEST.width)),
        height: size.height.clamp(
            SMALLEST.height,
            most(all.height, FRAME.height, SMALLEST.height),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: Screen = Screen {
        x: 0,
        y: 0,
        width: 1920,
        height: 1032,
        scale: 1.0,
    };
    /// To the left of the laptop, and twice as sharp.
    const SHARP: Screen = Screen {
        x: -3840,
        y: -200,
        width: 3840,
        height: 2064,
        scale: 2.0,
    };

    fn at(x: i32, y: i32, width: f64, height: f64) -> Bounds {
        Bounds {
            x,
            y,
            size: Size { width, height },
            is_maximized: false,
        }
    }

    #[test]
    fn opens_in_the_middle_of_the_main_screen_the_first_time() {
        let window = choose(None, &[LAPTOP, SHARP]).unwrap();
        assert_eq!(window.size, USUAL);
        assert_eq!((window.x, window.y), (362, 86));
        assert!(!window.is_maximized);
    }

    #[test]
    fn is_smaller_on_a_small_screen_and_still_fits() {
        let small = Screen {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
            scale: 1.25,
        };
        let window = choose(None, &[small]).unwrap();
        assert!(window.size.width + FRAME.width <= 1366.0 / 1.25);
        assert!(window.size.height + FRAME.height <= 728.0 / 1.25);
        assert!(window.x >= 0 && window.y >= 0);
    }

    #[test]
    fn opens_where_it_was() {
        for last in [
            at(40, 60, 900.0, 700.0),
            at(-3000, 100, 1200.0, 800.0),
            // Fills the left half of the screen. Its edges are a little outside.
            at(-7, 0, 960.0, 990.0),
            // Half of it is outside on the right.
            at(1500, 300, 900.0, 700.0),
        ] {
            assert_eq!(choose(Some(last), &[LAPTOP, SHARP]), Some(last), "{last:?}");
        }
        let last = Bounds {
            is_maximized: true,
            ..at(40, 60, 900.0, 700.0)
        };
        assert_eq!(choose(Some(last), &[LAPTOP]), Some(last));
    }

    #[test]
    fn comes_back_if_its_screen_is_gone() {
        for last in [
            at(-3000, 100, 1000.0, 700.0),
            at(1900, 100, 1000.0, 700.0),
            at(100, 1020, 1000.0, 700.0),
            // The bar at its top would be above the screen.
            at(100, -100, 1000.0, 700.0),
            at(i32::MIN, i32::MIN, 1000.0, 700.0),
            at(i32::MAX, i32::MAX, 1000.0, 700.0),
        ] {
            let window = choose(Some(last), &[LAPTOP]).unwrap();
            assert_eq!(window.size, last.size);
            assert!(LAPTOP.has_grip(&window), "{last:?} became {window:?}");
        }
    }

    #[test]
    fn has_a_sensible_size_whatever_was_written_down() {
        let strange = [f64::MAX, f64::MIN, -1.0, 0.0, 1e-300];
        for width in strange {
            for height in strange {
                let window = choose(Some(at(10, 10, width, height)), &[LAPTOP]).unwrap();
                assert!(window.size.width >= SMALLEST.width && window.size.width <= 1920.0);
                assert!(window.size.height >= SMALLEST.height && window.size.height <= 1032.0);
            }
        }
        for broken in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let window = choose(Some(at(10, 10, broken, 700.0)), &[LAPTOP]).unwrap();
            assert_eq!(window.size, USUAL);
        }
    }

    #[test]
    fn lives_with_strange_screens() {
        assert_eq!(choose(None, &[]), None);
        assert_eq!(choose(Some(at(1, 1, 500.0, 500.0)), &[]), None);
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e-300, 1e300] {
            for (width, height) in [(0, 0), (1, 1), (u32::MAX, u32::MAX)] {
                let screen = Screen {
                    x: i32::MAX,
                    y: i32::MIN,
                    width,
                    height,
                    scale,
                };
                let window = choose(None, &[screen]).unwrap();
                assert!(window.size.width >= SMALLEST.width, "{screen:?}");
            }
        }
    }
}
