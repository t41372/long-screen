//! Readable page ink can appear under a floating control and leave again on a
//! reversal. Keep camera offsets and only the simultaneous stroke samples
//! needed for a veto, without retaining native frames or changing placements.

use std::collections::BTreeMap;
use std::ops::Range;

use super::bands::FIXED_ROW_SAMPLES;
use super::footer::INK_CONTRAST;
use crate::kernels::framing::BACKGROUND_TOLERANCE;
use crate::kernels::layers::wins_pixel_vote;

#[derive(Default)]
pub(super) struct MarginInk {
    sweeps: Vec<Sweep>,
    interrupted: bool,
}

struct InkRow {
    world_y: i64,
    /// Both views must see the strokes below the eventual lower rim.
    shallower_row: usize,
    samples: Range<usize>,
}

#[derive(Default)]
struct Sweep {
    x: i64,
    y: i64,
    /// Registered (y, x) origins; only actual views can establish exposure.
    views: Vec<(i64, i64)>,
    rows: Vec<InkRow>,
    /// World x of each corroborated stroke. All samples in one row come from one pair.
    columns: Vec<i64>,
}

impl MarginInk {
    pub fn observe(
        &mut self,
        previous: &[u8],
        current: &[u8],
        width: usize,
        height: usize,
        cell: usize,
        step: Option<(i32, i32)>,
    ) {
        let Some((dx, dy)) = step else {
            self.interrupted = true;
            return;
        };
        if self.interrupted || self.sweeps.is_empty() {
            if self.sweeps.last().is_some_and(|s| s.rows.is_empty()) {
                self.sweeps.pop();
            }
            self.sweeps.push(Sweep::default());
            self.interrupted = false;
        }
        let sweep = self.sweeps.last_mut().unwrap();
        if sweep.views.is_empty() {
            sweep.views.push((0, 0));
        }
        sweep.x += i64::from(dx);
        sweep.y += i64::from(dy);
        sweep.views.push((sweep.y, sweep.x));
        let first = height.saturating_sub(cell);
        for y in first.max(2)..height.saturating_sub(2) {
            let py = y as i64 + i64::from(dy);
            if py < first.max(1) as i64 || py >= height as i64 - 1 {
                continue;
            }
            let start = sweep.columns.len();
            for x in (2..width.saturating_sub(2)).step_by(4) {
                let px = x as i64 + i64::from(dx);
                if px < 2 || px >= width as i64 - 2 {
                    continue;
                }
                let a = y * width + x;
                let b = py as usize * width + px as usize;
                let still = (i32::from(current[a]) - i32::from(previous[a])).abs();
                let moved = (i32::from(current[a]) - i32::from(previous[b])).abs();
                if wins_pixel_vote(moved, still)
                    && matching_stroke(&current[a - 2..=a + 2], &previous[b - 2..=b + 2])
                {
                    sweep.columns.push(sweep.x + x as i64);
                }
            }
            if sweep.columns.len() - start >= FIXED_ROW_SAMPLES {
                sweep.rows.push(InkRow {
                    world_y: sweep.y + y as i64,
                    shallower_row: y.min(py as usize),
                    samples: start..sweep.columns.len(),
                });
            } else {
                sweep.columns.truncate(start);
            }
        }
    }

    pub fn unrevealed(&self, margin: usize, top: usize, width: usize, height: usize) -> bool {
        self.sweeps
            .iter()
            .any(|s| s.unrevealed(margin, top, width, height))
    }
}

/// A high-contrast stroke returns toward its backdrop on both sides. A single
/// edge of a photograph can span several vote samples. Verify all five gray
/// values at the measured translation before treating the mark as page ink.
fn matching_stroke(current: &[u8], previous: &[u8]) -> bool {
    let center = i32::from(current[2]);
    current[..2].iter().any(|&l| {
        current[3..].iter().any(|&r| {
            let (left, right) = (i32::from(l) - center, i32::from(r) - center);
            left.signum() == right.signum()
                && left.abs().min(right.abs()) >= i32::from(INK_CONTRAST)
        })
    }) && current
        .iter()
        .zip(previous)
        .all(|(&a, &b)| a.abs_diff(b) <= BACKGROUND_TOLERANCE)
}

impl Sweep {
    fn unrevealed(&self, margin: usize, top: usize, width: usize, height: usize) -> bool {
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.shallower_row >= margin)
            .collect();
        if rows.is_empty() {
            return false;
        }
        rows.sort_unstable_by_key(|r| r.world_y);
        let mut views = self.views.clone();
        views.sort_unstable();
        views.dedup();
        // Above the footer and below the 45% upper-band search limit lies
        // unobscured page. Sweep the actual views; gaps between jumps or a
        // sideways pan must not invent exposure of a world-space stroke.
        let upper = (height * 45 / 100) as i64;
        let (mut enter, mut leave) = (0, 0);
        let mut active = BTreeMap::<i64, usize>::new();
        for row in rows {
            while enter < views.len() && views[enter].0 + upper <= row.world_y {
                *active.entry(views[enter].1).or_default() += 1;
                enter += 1;
            }
            while leave < enter && views[leave].0 + top as i64 <= row.world_y {
                let x = views[leave].1;
                let n = active.get_mut(&x).unwrap();
                *n -= 1;
                if *n == 0 {
                    active.remove(&x);
                }
                leave += 1;
            }
            let missing = self.columns[row.samples.clone()].iter().filter(|&&x| {
                // The full +/-2 footprint was inside a view at these x origins.
                active.range(x - width as i64 + 3..=x - 2).next().is_none()
            });
            if missing.take(FIXED_ROW_SAMPLES).count() == FIXED_ROW_SAMPLES {
                return true;
            }
        }
        false
    }
}
