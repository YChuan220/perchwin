//! Where the card sits: beside the taskbar's right end, where Windows shows its own notifications.
//!
//! With the taskbar at the top, that is the top-right corner just below it; anywhere else (bottom, or a side), the
//! bottom-right corner of the space the taskbar leaves free, as Windows does. Perch sits in the notch instead; a PC has
//! none, and this is where people already look for something that wants them.

/// A rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taskbar {
    Top,
    Bottom,
    Left,
    Right,
    /// Auto-hidden, or on another display.
    Hidden,
}

/// Which edge the taskbar takes: the side where the work area stops short of the screen.
pub fn taskbar(screen: Rect, work: Rect) -> Taskbar {
    if work.y > screen.y {
        Taskbar::Top
    } else if work.bottom() < screen.bottom() {
        Taskbar::Bottom
    } else if work.x > screen.x {
        Taskbar::Left
    } else if work.right() < screen.right() {
        Taskbar::Right
    } else {
        Taskbar::Hidden
    }
}

/// The card's top-left corner, for a card `w` by `h` with `margin` around it.
pub fn corner(screen: Rect, work: Rect, w: i32, h: i32, margin: i32) -> (i32, i32) {
    let x = work.right() - w - margin;
    let y = match taskbar(screen, work) {
        Taskbar::Top => work.y + margin,
        _ => work.bottom() - h - margin,
    };
    (x.max(work.x), y.max(work.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { x: 0, y: 0, w: 1920, h: 1080 };

    #[test]
    fn below_a_taskbar_at_the_top() {
        let work = Rect { x: 0, y: 48, w: 1920, h: 1032 };
        assert_eq!(taskbar(SCREEN, work), Taskbar::Top);
        assert_eq!(corner(SCREEN, work, 400, 150, 12), (1920 - 400 - 12, 48 + 12));
    }

    #[test]
    fn above_a_taskbar_at_the_bottom() {
        let work = Rect { x: 0, y: 0, w: 1920, h: 1032 };
        assert_eq!(taskbar(SCREEN, work), Taskbar::Bottom);
        assert_eq!(corner(SCREEN, work, 400, 150, 12), (1508, 1032 - 150 - 12));
    }

    #[test]
    fn bottom_right_beside_a_side_taskbar_or_none() {
        let right = Rect { x: 0, y: 0, w: 1860, h: 1080 };
        assert_eq!(taskbar(SCREEN, right), Taskbar::Right);
        assert_eq!(corner(SCREEN, right, 400, 150, 12), (1860 - 412, 1080 - 162));
        assert_eq!(taskbar(SCREEN, SCREEN), Taskbar::Hidden);
        assert_eq!(corner(SCREEN, SCREEN, 400, 150, 12), (1508, 918));
    }

    #[test]
    fn a_second_display_left_of_the_main_one() {
        let screen = Rect { x: -2560, y: 0, w: 2560, h: 1440 };
        let work = Rect { x: -2560, y: 60, w: 2560, h: 1380 };
        assert_eq!(corner(screen, work, 600, 200, 18), (-618, 78));
    }

    #[test]
    fn a_card_taller_than_the_screen_stays_on_it() {
        let work = Rect { x: 0, y: 0, w: 1920, h: 1032 };
        assert_eq!(corner(SCREEN, work, 400, 2000, 12).1, 0);
    }
}
