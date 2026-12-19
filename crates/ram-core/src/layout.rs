//! Pure-Rust window tiling rectangle math, testable on Linux and reused by `ram-win32`.

use serde::{Deserialize, Serialize};

use crate::models::TileLayout;

/// Axis-aligned screen rectangle in physical monitor coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// Create a rectangle from top-left origin and dimensions.
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Exclusive right edge coordinate (`x + width`, saturating).
    pub const fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }

    /// Exclusive bottom edge coordinate (`y + height`, saturating).
    pub const fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height)
    }

    /// Returns `true` when width and height are strictly positive.
    pub const fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0
    }

    /// Returns `true` if `other` fits completely inside `self`.
    pub const fn contains_rect(&self, other: Rect) -> bool {
        other.is_valid()
            && other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }
}

/// Compute target window rectangles inside `monitor_work_area` for `count` windows.
///
/// Behavior:
/// - Returns an empty `Vec` if `count == 0` or `monitor_work_area` has non-positive dimensions.
/// - Clamps negative `gap` to `0`.
/// - Guarantees every returned rectangle has strictly positive dimensions and stays within
///   `monitor_work_area`.
/// - `Horizontal` places windows side-by-side in equal columns; `Vertical` stacks them in rows.
/// - `Grid` uses `cols = ceil(sqrt(count))` and `rows = ceil(count / cols)`, distributing
///   remainder pixels so edges align cleanly.
/// - `Cascade` overlaps windows offset by a bounded step size, wrapping if needed so windows
///   never leave `monitor_work_area`.
pub fn compute_tile_rects(
    monitor_work_area: Rect,
    count: usize,
    layout: TileLayout,
    gap: i32,
) -> Vec<Rect> {
    if count == 0 || !monitor_work_area.is_valid() {
        return Vec::new();
    }

    if count == 1 {
        return vec![monitor_work_area];
    }

    let gap = gap.max(0);

    match layout {
        TileLayout::Horizontal => compute_grid(monitor_work_area, count, count, 1, gap),
        TileLayout::Vertical => compute_grid(monitor_work_area, count, 1, count, gap),
        TileLayout::Grid => {
            let cols = integer_ceil_sqrt(count);
            let rows = count.div_ceil(cols);
            compute_grid(monitor_work_area, count, cols, rows, gap)
        }
        TileLayout::Cascade => compute_cascade(monitor_work_area, count, gap),
    }
}

fn integer_ceil_sqrt(n: usize) -> usize {
    let mut root = (n as f64).sqrt() as usize;
    while root.saturating_mul(root) < n {
        root += 1;
    }
    while root > 0 && (root - 1).saturating_mul(root - 1) >= n {
        root -= 1;
    }
    root.max(1)
}

/// Split `total` pixels into `parts` segments separated by `gap`, ensuring every segment
/// is at least 1 pixel wide/tall by shrinking the effective gap when needed.
fn split_span(origin: i32, total: i32, parts: usize, gap: i32) -> Vec<(i32, i32)> {
    let parts_i32 = i32::try_from(parts).unwrap_or(i32::MAX);
    let max_total_gap = (total - parts_i32).max(0);
    let num_gaps = (parts_i32 - 1).max(0);
    let effective_gap = if num_gaps == 0 {
        0
    } else {
        gap.min(max_total_gap / num_gaps)
    };

    let available = (total - effective_gap.saturating_mul(num_gaps)).max(parts_i32);
    let base = (available / parts_i32).max(1);
    let remainder = (available - base.saturating_mul(parts_i32)).max(0);

    let mut result = Vec::with_capacity(parts);
    let mut cursor = origin;
    for i in 0..parts_i32 {
        let extra = i32::from(i < remainder);
        let size = base + extra;
        result.push((cursor, size));
        cursor = cursor.saturating_add(size).saturating_add(effective_gap);
    }
    result
}

fn compute_grid(area: Rect, count: usize, cols: usize, rows: usize, gap: i32) -> Vec<Rect> {
    let col_spans = split_span(area.x, area.width, cols, gap);
    let row_spans = split_span(area.y, area.height, rows, gap);

    let mut rects = Vec::with_capacity(count);
    for idx in 0..count {
        let row = idx / cols;
        let col = idx % cols;
        let (x, width) = col_spans[col];
        let (y, height) = row_spans[row];
        rects.push(Rect::new(x, y, width, height));
    }
    rects
}

fn compute_cascade(area: Rect, count: usize, gap: i32) -> Vec<Rect> {
    const DEFAULT_STEP: i32 = 32;
    const MIN_RATIO_NUM: i32 = 3;
    const MIN_RATIO_DEN: i32 = 4;

    let step = if gap > 0 {
        DEFAULT_STEP.max(gap)
    } else {
        DEFAULT_STEP
    };

    // Reserve roughly 75% of the monitor for each cascaded window when space permits.
    let base_width = ((i64::from(area.width) * i64::from(MIN_RATIO_NUM))
        / i64::from(MIN_RATIO_DEN))
    .max(1) as i32;
    let base_height = ((i64::from(area.height) * i64::from(MIN_RATIO_NUM))
        / i64::from(MIN_RATIO_DEN))
    .max(1) as i32;

    let max_dx = (area.width - base_width).max(0);
    let max_dy = (area.height - base_height).max(0);

    let max_steps_x = if max_dx > 0 {
        (max_dx / step).max(0) as usize
    } else {
        0
    };
    let max_steps_y = if max_dy > 0 {
        (max_dy / step).max(0) as usize
    } else {
        0
    };
    let cycle = max_steps_x.min(max_steps_y).saturating_add(1);

    let mut rects = Vec::with_capacity(count);
    for idx in 0..count {
        let slot = (idx % cycle) as i32;
        let dx = (slot.saturating_mul(step)).min(max_dx);
        let dy = (slot.saturating_mul(step)).min(max_dy);
        let x = area.x.saturating_add(dx);
        let y = area.y.saturating_add(dy);
        let width = base_width.min(area.right() - x).max(1);
        let height = base_height.min(area.bottom() - y).max(1);
        rects.push(Rect::new(x, y, width, height));
    }
    rects
}
