//! Where each panel is on screen, for ctrl-k + an arrow: the panel next to
//! the focused one in that direction gets the focus.
//!
//! Each panel records its bounds while it paints, with the frame's number
//! (the workspace starts a frame as it renders): a panel not painted in
//! the last frame (a hidden tab) is not a neighbor.

use std::collections::HashMap;

use gpui_kit::*;

#[derive(Default)]
struct Placed {
    frame: u64,
    panels: HashMap<EntityId, (Bounds<Pixels>, u64, FocusHandle)>,
}

impl Global for Placed {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A new frame: the panels painted from now on are the visible ones.
pub fn new_frame(cx: &mut App) {
    cx.default_global::<Placed>().frame += 1;
}

/// Panel `id` is at `bounds` in this frame.
pub fn record(id: EntityId, focus: FocusHandle, bounds: Bounds<Pixels>, cx: &mut App) {
    let placed = cx.default_global::<Placed>();
    let frame = placed.frame;
    placed.panels.insert(id, (bounds, frame, focus));
}

/// The visible panel next to the focused one in `direction`.
pub fn neighbor(direction: Direction, window: &Window, cx: &App) -> Option<FocusHandle> {
    let placed = cx.try_global::<Placed>()?;
    let visible: Vec<(Bounds<Pixels>, &FocusHandle)> = placed
        .panels
        .values()
        .filter(|(_, frame, _)| *frame + 1 >= placed.frame)
        .map(|(bounds, _, focus)| (*bounds, focus))
        .collect();
    let from = visible.iter().find(|(_, focus)| focus.contains_focused(window, cx))?.0;
    let boxes: Vec<[f32; 4]> = visible.iter().map(|(b, _)| corners(b)).collect();
    nearest(corners(&from), &boxes, direction).map(|ix| visible[ix].1.clone())
}

fn corners(b: &Bounds<Pixels>) -> [f32; 4] {
    let (x, y, w, h) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
    [x, y, x + w, y + h]
}

/// Among `boxes` ([left, top, right, bottom]), the closest one entirely on
/// the `direction` side of `from`; facing it (overlapping across) first.
fn nearest(from: [f32; 4], boxes: &[[f32; 4]], direction: Direction) -> Option<usize> {
    const SLACK: f32 = 2.;
    let gap = |a0: f32, a1: f32, b0: f32, b1: f32| if a1 < b0 { b0 - a1 } else if b1 < a0 { a0 - b1 } else { 0. };
    // Between boxes as near, the one facing the middle of `from` (from a
    // tall file list, the code beside its middle rather than the terminal).
    let off_middle = |middle: f32, b0: f32, b1: f32| gap(middle, middle, b0, b1);
    let (mid_x, mid_y) = ((from[0] + from[2]) / 2., (from[1] + from[3]) / 2.);
    boxes
        .iter()
        .enumerate()
        .filter_map(|(ix, b)| {
            let (along, across, off) = match direction {
                Direction::Left if b[2] <= from[0] + SLACK => (from[0] - b[2], gap(from[1], from[3], b[1], b[3]), off_middle(mid_y, b[1], b[3])),
                Direction::Right if b[0] >= from[2] - SLACK => (b[0] - from[2], gap(from[1], from[3], b[1], b[3]), off_middle(mid_y, b[1], b[3])),
                Direction::Up if b[3] <= from[1] + SLACK => (from[1] - b[3], gap(from[0], from[2], b[0], b[2]), off_middle(mid_x, b[0], b[2])),
                Direction::Down if b[1] >= from[3] - SLACK => (b[1] - from[3], gap(from[0], from[2], b[0], b[2]), off_middle(mid_x, b[0], b[2])),
                _ => return None,
            };
            Some((ix, along.max(0.) + across * 4. + off * 0.5))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(ix, _)| ix)
}

#[cfg(test)]
mod tests {
    use super::{Direction, nearest};

    #[test]
    fn the_neighbor_is_the_closest_box_facing_that_way() {
        // Files on the left, two code areas side by side, the terminal below them.
        let files = [0., 0., 200., 600.];
        let left_code = [200., 0., 600., 400.];
        let right_code = [600., 0., 1000., 400.];
        let terminal = [200., 400., 1000., 600.];
        let boxes = [files, left_code, right_code, terminal];
        assert_eq!(nearest(left_code, &boxes, Direction::Right), Some(2));
        assert_eq!(nearest(left_code, &boxes, Direction::Left), Some(0));
        assert_eq!(nearest(left_code, &boxes, Direction::Down), Some(3));
        assert_eq!(nearest(terminal, &boxes, Direction::Up), Some(1), "the code area above, the closest");
        assert_eq!(nearest(files, &boxes, Direction::Left), None, "nothing further left");
        assert_eq!(nearest(files, &boxes, Direction::Right), Some(1), "the code, facing the list's middle");
    }
}
