//! Grid view state of a tab: scroll position, Follow tail syncing, column
//! autosize and wrapping of the last column.

use super::Tab;

/// Grid view state of a tab. Only the UI uses it.
pub struct GridView {
    /// Jump to the end in the next frame.
    pub scroll_to_bottom_req: bool,
    /// Visible row to bring into view (centered) in the next frame.
    pub scroll_to_pos: Option<usize>,
    /// Vertical scroll offset in the previous frame, to know whether the
    /// scroll moved (see `Tab::sync_follow_tail`).
    pub last_scroll_y: f32,
    /// The scroll moved while dragging: on release `follow_tail` is synced
    /// with the final position.
    pub scroll_dragged: bool,
    /// During that drag the view went up (the user moved away from the end).
    pub scroll_dragged_up: bool,
    /// The grid view was at the end in the last frame.
    pub at_bottom: bool,
    /// Frames left in which the scroll counts as the user's (after turning
    /// the wheel it keeps moving for a few frames because of smooth scrolling).
    pub user_scroll_frames: u8,
    /// Column (table index, 0 = `#`) being autosized and frames left: egui
    /// needs one to measure and another one to apply. (`usize::MAX` = every
    /// column.)
    pub autosize: Option<(usize, u8)>,
    /// Autofit every column as soon as there are rows (on open).
    pub pending_autofit: bool,
    /// Wrapping of the last column: lines taken by each row (by store index)
    /// with the width and font of `wrap_key`.
    pub wrap_lines: Vec<u16>,
    pub wrap_key: Option<(u32, u32, bool, u64, usize)>,
    /// Character limit per line (Preferences): lines each row takes once its
    /// long lines are split (the tallest of its visible cells), by store
    /// index, for `cell_lines_key`.
    pub cell_lines: Vec<u16>,
    pub cell_lines_key: Option<(u64, usize, usize, Vec<usize>)>,
    /// Some row of `cell_lines` takes more than one line.
    pub cell_lines_tall: bool,
    /// Width of the last column in the last frame (for wrapping).
    pub last_col_width: f32,
    /// First and last visible positions drawn by the grid in the last
    /// frame (the rows on screen, for the minimap).
    pub on_screen: Option<(usize, usize)>,
}

impl Default for GridView {
    fn default() -> Self {
        Self {
            scroll_to_bottom_req: false,
            scroll_to_pos: None,
            last_scroll_y: 0.0,
            scroll_dragged: false,
            scroll_dragged_up: false,
            at_bottom: true,
            user_scroll_frames: 0,
            autosize: None,
            pending_autofit: false,
            wrap_lines: Vec::new(),
            wrap_key: None,
            cell_lines: Vec::new(),
            cell_lines_key: None,
            cell_lines_tall: false,
            last_col_width: 0.0,
            on_screen: None,
        }
    }
}

impl Tab {
    /// Syncs Follow tail with the scroll position after drawing the grid,
    /// but only when the user moves it (wheel, or dragging the scroll bar,
    /// on release): going up unchecks it; going back to the end checks it
    /// again. The app's own movements (jumping to the end, sticking to the
    /// bottom as lines arrive) don't touch it: before, halfway through the
    /// animated jump the view wasn't at the end yet and Follow tail got
    /// unchecked by itself.
    pub fn sync_follow_tail(
        &mut self,
        offset_y: f32,
        at_bottom: bool,
        user_scrolling: bool,
        dragging: bool,
    ) {
        let v = &mut self.view;
        let moved = (offset_y - v.last_scroll_y).abs() > 0.5;
        let drag_released = !dragging && v.scroll_dragged;
        if user_scrolling && moved {
            self.follow_tail = at_bottom;
        } else if drag_released {
            // On release: if it went up, the position rules; if it only went
            // down (e.g. the animated jump to the end still running), it can
            // only turn it back on when reaching the end.
            if v.scroll_dragged_up {
                self.follow_tail = at_bottom;
            } else if at_bottom {
                self.follow_tail = true;
            }
        }
        v.at_bottom = at_bottom;
        let moved_up = offset_y < v.last_scroll_y - 0.5;
        v.scroll_dragged_up = dragging && (moved_up || v.scroll_dragged_up);
        v.scroll_dragged = dragging && (moved || v.scroll_dragged);
        v.user_scroll_frames = v.user_scroll_frames.saturating_sub(1);
        v.last_scroll_y = offset_y;
    }
}
