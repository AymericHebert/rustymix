//! Where the window opens, beside the notification area, and what a click on the icon there does to it. Only the numbers: the
//! rest is in `main.rs` and `platform.rs`.

/// A part of the screen in Windows' own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    fn width(&self) -> i32 {
        self.right - self.left
    }
    fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// The window's width and height at 100 %.
pub const SIZE: [f32; 2] = [500., 496.];
/// How far it stays from the taskbar and the edge of the screen.
const GAP: f32 = 12.;

/// Where the window goes. `work` is the part of `screen` without the taskbar, `scale` 1.25 at 125 %. Without an icon it goes to
/// the end of the taskbar, where the clock is.
pub fn place(icon: Option<Area>, screen: Area, work: Area, scale: f32) -> Area {
    let gap = (GAP * scale).round() as i32;
    // what the taskbar takes at the bottom, the top, the left and the right
    let mut taken = [screen.bottom - work.bottom, work.top - screen.top, work.left - screen.left, screen.right - work.right];
    // A taskbar that hides itself takes nothing, but then the icon lies right at an edge. (Not one in the panel under `^`.)
    if let Some(i) = icon.filter(|_| taken == [0; 4]) {
        let off = [screen.bottom - i.bottom, i.top - screen.top, i.left - screen.left, screen.right - i.right];
        let deep = [i.height(), i.height(), i.width(), i.width()];
        if let Some(side) = (0..4).filter(|s| off[*s] < deep[*s]).min_by_key(|s| off[*s]) {
            taken[side] = off[side] + deep[side];
        }
    }
    let [bottom, top, left, right] = taken;
    let free = Area { left: screen.left + left, top: screen.top + top, right: screen.right - right, bottom: screen.bottom - bottom };
    let beside = icon.map(|i| [i.top >= free.bottom, i.bottom <= free.top, i.right <= free.left, i.left >= free.right]);
    let side = beside.and_then(|b| b.iter().position(|x| *x)).or_else(|| taken.iter().position(|t| *t > 0)).unwrap_or(0);

    // (on a small screen the window is lower and its pages scroll)
    let [w, h] = SIZE.map(|v| (v * scale).round() as i32);
    let (w, h) = (w.min(free.width() - gap * 2), h.min(free.height() - gap * 2));
    let (lowest, furthest) = ([free.left + gap, free.top + gap], [free.right - gap - w, free.bottom - gap - h]);
    let along = |axis: usize, middle: Option<i32>, size: i32| {
        middle.map_or(furthest[axis], |m| (m - size / 2).clamp(lowest[axis], furthest[axis].max(lowest[axis])))
    };
    let (x, y) = match side {
        0 => (along(0, icon.map(|i| (i.left + i.right) / 2), w), furthest[1]),
        1 => (along(0, icon.map(|i| (i.left + i.right) / 2), w), lowest[1]),
        2 => (lowest[0], along(1, icon.map(|i| (i.top + i.bottom) / 2), h)),
        _ => (furthest[0], along(1, icon.map(|i| (i.top + i.bottom) / 2), h)),
    };
    Area { left: x, top: y, right: x + w, bottom: y + h }
}

/// What Windows says about the left button on the icon. A double click is Down, Up, Double, Up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Down,
    Up,
    Double,
}

/// Turns presses into opening and closing.
#[derive(Debug, Default)]
pub struct Clicks {
    was_open: Option<bool>,
    second: bool,
}

impl Clicks {
    /// `open` is whether the window is up, or has just gone because this very press took the focus from it. Gives `true` to open
    /// it and `false` to close it.
    pub fn turn(&mut self, press: Press, open: bool) -> Option<bool> {
        match press {
            Press::Down => {
                self.was_open = Some(open);
                self.second = false;
                None
            }
            // the second half of a double click changes nothing more
            Press::Double => {
                self.second = true;
                None
            }
            Press::Up if std::mem::take(&mut self.second) => None,
            Press::Up => Some(!self.was_open.take().unwrap_or(open)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area { left, top, right, bottom }
    }
    const SCREEN: Area = area(0, 0, 1920, 1080);

    #[test]
    fn it_opens_just_above_the_clock() {
        let (work, icon) = (area(0, 0, 1920, 1032), area(1600, 1032, 1624, 1080));
        assert_eq!(place(Some(icon), SCREEN, work, 1.), area(1362, 524, 1862, 1020));
        // near the corner it stays on the screen
        assert_eq!(place(Some(area(1800, 1032, 1824, 1080)), SCREEN, work, 1.), area(1408, 524, 1908, 1020));
        assert_eq!(place(None, SCREEN, work, 1.), area(1408, 524, 1908, 1020));
        // an icon in the panel under `^`, which lies above the taskbar
        assert_eq!(place(Some(area(1500, 940, 1532, 972)), SCREEN, work, 1.), area(1266, 524, 1766, 1020));
    }

    #[test]
    fn it_grows_with_windows_scale() {
        for (scale, w, h) in [(1.25, 625, 620), (1.5, 750, 744)] {
            let bar = (48. * scale) as i32;
            let p = place(Some(area(1700, 1080 - bar, 1730, 1080)), SCREEN, area(0, 0, 1920, 1080 - bar), scale);
            assert_eq!((p.width(), p.height()), (w, h));
            let gap = (12. * scale) as i32;
            assert_eq!((p.right, p.bottom), (1920 - gap, 1080 - bar - gap));
        }
    }

    #[test]
    fn it_follows_the_taskbar_to_another_side_or_screen() {
        // a second screen to the left of the first
        let second = area(-2560, 0, 0, 1440);
        let p = place(Some(area(-300, 1392, -276, 1440)), second, area(-2560, 0, 0, 1392), 1.);
        assert_eq!(p, area(-538, 884, -38, 1380));
        // at the top
        let p = place(Some(area(1800, 0, 1824, 48)), SCREEN, area(0, 48, 1920, 1080), 1.);
        assert_eq!((p.right, p.top), (1908, 60));
        // at the left and at the right
        let p = place(Some(area(0, 1000, 48, 1024)), SCREEN, area(48, 0, 1920, 1080), 1.);
        assert_eq!((p.left, p.bottom), (60, 1068));
        let p = place(Some(area(1872, 500, 1920, 524)), SCREEN, area(0, 0, 1872, 1080), 1.);
        assert_eq!((p.right, p.top), (1860, 264));
    }

    #[test]
    fn it_stays_clear_of_a_taskbar_that_hides_itself() {
        let p = place(Some(area(1700, 1044, 1724, 1068)), SCREEN, SCREEN, 1.);
        assert_eq!(p.bottom, 1044 - 12);
        // the icon in the panel under `^`: only the edge of the screen is known
        assert_eq!(place(Some(area(1500, 940, 1532, 972)), SCREEN, SCREEN, 1.).bottom, 1068);
    }

    #[test]
    fn it_fits_on_a_small_screen() {
        // 1366 × 768 at 150 %
        let work = area(0, 0, 1366, 696);
        let p = place(None, area(0, 0, 1366, 768), work, 1.5);
        assert_eq!((p.top, p.bottom, p.width()), (18, 678, 750));
    }

    #[test]
    fn a_click_on_the_icon_opens_and_closes() {
        use Press::*;
        let run = |open: bool, presses: &[Press]| {
            let mut clicks = Clicks::default();
            let mut now = open;
            for p in presses {
                // (the first press takes the focus away, which closes the window by itself)
                let seen = now;
                if *p == Down {
                    now = false;
                }
                if let Some(to) = clicks.turn(*p, seen) {
                    now = to
                }
            }
            now
        };
        assert!(run(false, &[Down, Up]));
        assert!(!run(true, &[Down, Up]));
        assert!(run(false, &[Down, Up, Double, Up]));
        assert!(!run(true, &[Down, Up, Double, Up]));
        assert!(run(false, &[Down, Up, Down, Up, Down, Up]));
        assert!(run(false, &[Up]));
    }
}
