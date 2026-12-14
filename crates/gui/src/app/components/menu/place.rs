//! Where a floating menu sits: below or above its anchor, held inside the window.

use iced::{Point, Size};

use super::{MAX_MENU_HEIGHT, SCREEN_MARGIN};

/// Where the menu attaches, in window space: a trigger's top-left corner and height, or a bare
/// point with no height (the pointer, for a context menu).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Anchor {
    /// Top-left of the trigger, or the point the menu opens at.
    pub(crate) origin: Point,
    pub(crate) trigger_height: f32,
    pub(crate) width: f32,
    /// Space between the anchor and the menu: [`GAP`] for a trigger, none at the pointer.
    pub(crate) gap: f32,
}

/// Where a floating menu sits: its top-left corner, its size, and whether it opened below its
/// anchor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    pub(crate) position: Point,
    pub(crate) size: Size,
    pub(crate) below: bool,
}

/// Places a menu `content` pixels tall against `anchor` in a `window`, keeping it off every edge. The
/// menu opens below the anchor when it fits there, otherwise above when it fits there, and otherwise
/// on the side with more room, where it is capped and scrolls. It is held to the window's width and
/// shifts left or right to stay a margin inside the window, so it keeps its width.
pub(crate) fn place(anchor: Anchor, window: Size, content: f32) -> Placement {
    let origin = anchor.origin;
    let bottom = origin.y + anchor.trigger_height;
    let space_below = window.height - bottom - anchor.gap - SCREEN_MARGIN;
    let space_above = origin.y - anchor.gap - SCREEN_MARGIN;
    let wanted = content.min(MAX_MENU_HEIGHT);
    let below = space_below >= wanted || (space_above < wanted && space_below >= space_above);
    let available = if below { space_below } else { space_above };

    let height = content.min(available).clamp(0.0, MAX_MENU_HEIGHT);
    let width = anchor.width.min(window.width - SCREEN_MARGIN * 2.0).max(0.0);
    let x = origin.x.min(window.width - SCREEN_MARGIN - width).max(SCREEN_MARGIN);
    let y = if below { bottom + anchor.gap } else { origin.y - height - anchor.gap };
    Placement {
        position: Point::new(x, y),
        size: Size::new(width, height),
        below,
    }
}
