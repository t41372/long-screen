//! A bouncing window can carry a footer into the moving layer. Test the
//! overhang at the settled observation's *world coordinates* before joining
//! the photograph there. The moving canvas itself retains all its evidence.

use super::edges::Edge;
use crate::engine::tiles::{Tile, QUALITY_BLOCK};
use crate::kernels::framing::BACKGROUND_TOLERANCE;
use crate::kernels::geometry::Rect;
use std::ops::Range;

pub(super) struct Overlap {
    xs: Range<i64>,
    ys: Range<i64>,
    /// Screen coordinates (within the unguarded strip) corresponding to world (0,0).
    dx: i64,
    dy: i64,
    tiles: Vec<(i32, i32)>,
    pub waiting: bool,
    pub structured: bool,
}

/// The canvas past a settled observation's view on `edge`, in world coordinates: the columns it spans and the rows
/// beyond the moving pane, when the observation spans the canvas's width, its pane abuts the strip, and what remains
/// still fills a pane.
fn beyond(
    edge: Edge,
    pose: (i64, i64),
    bounds: Rect,
    pane: Rect,
    height: usize,
    rows: usize,
) -> Option<(Range<i64>, Range<i64>)> {
    let (px, py) = pose;
    let xs = bounds.x as i64..(bounds.x + bounds.width) as i64;
    if xs.is_empty() || xs.start < px + pane.x as i64 || xs.end > px + (pane.x + pane.width) as i64
    {
        return None;
    }
    let strip_top = edge.start(height, rows) as i64;
    let ys = match edge {
        Edge::Top if pane.y == rows as f64 => bounds.y as i64..py + rows as i64,
        Edge::Bottom if pane.y + pane.height == strip_top as f64 => {
            py + strip_top..(bounds.y + bounds.height) as i64
        }
        _ => return None,
    };
    let depth = ys.end - ys.start;
    (depth > 0 && bounds.height - (depth as f64) >= pane.height).then_some((xs, ys))
}

/// How many canvas rows lie past a settled observation that is where the page ends: all of them were seen only while
/// the page was pulled past its end, and at rest the bar on that side covers the page there.
pub(super) fn past_the_end(
    edge: Edge,
    pose: (i64, i64),
    bounds: Rect,
    pane: Rect,
    height: usize,
    rows: usize,
) -> Option<usize> {
    beyond(edge, pose, bounds, pane, height, rows).map(|(_, ys)| (ys.end - ys.start) as usize)
}

impl Overlap {
    /// Only a cross-section completely within this observation can be verified.
    /// A gap, an overhang deeper than the strip, or an epoch where the moving
    /// pane does not abut it leaves the presentation's extent alone.
    pub fn new(
        edge: Edge,
        pose: (i64, i64),
        bounds: Rect,
        pane: Rect,
        height: usize,
        rows: usize,
        size: usize,
    ) -> Option<Self> {
        let (xs, ys) = beyond(edge, pose, bounds, pane, height, rows)?;
        if ys.end - ys.start > rows as i64 {
            return None;
        }
        let (px, py) = pose;
        let strip_top = edge.start(height, rows) as i64;
        let side = size as i64;
        let mut tiles = Vec::new();
        for ty in ys.start.div_euclid(side)..=(ys.end - 1).div_euclid(side) {
            for tx in xs.start.div_euclid(side)..=(xs.end - 1).div_euclid(side) {
                tiles.push((tx as i32, ty as i32));
            }
        }
        tiles.reverse();
        Some(Self {
            xs,
            ys,
            dx: -px,
            dy: -py - strip_top,
            tiles,
            waiting: false,
            structured: false,
        })
    }

    pub fn next(&self) -> Option<(i32, i32)> {
        self.tiles.last().copied()
    }
    pub fn depth(&self) -> usize {
        (self.ys.end - self.ys.start) as usize
    }

    /// Every pixel must have been observed. In *each* quality block at least
    /// 95% of pixels must agree within decode tolerance, including partial
    /// blocks. A matched block must also contain distinguishable colours;
    /// uniform page and uniform chrome cannot establish a repeated control.
    pub fn matches(&mut self, tile: &Tile, size: usize, strip: &[u8], width: usize) -> bool {
        let (tx, ty) = self.tiles.pop().unwrap();
        let (ox, oy) = (i64::from(tx) * size as i64, i64::from(ty) * size as i64);
        let right = self.xs.end.min(ox + size as i64);
        let bottom = self.ys.end.min(oy + size as i64);
        let block = QUALITY_BLOCK as i64;
        for by in self.ys.start.max(oy).div_euclid(block)..=(bottom - 1).div_euclid(block) {
            for bx in self.xs.start.max(ox).div_euclid(block)..=(right - 1).div_euclid(block) {
                let (mut total, mut agree) = (0, 0);
                let (mut lo, mut hi) = ([u8::MAX; 3], [0; 3]);
                for y in self.ys.start.max(by * block)..bottom.min((by + 1) * block) {
                    for x in self.xs.start.max(bx * block)..right.min((bx + 1) * block) {
                        let i = (y - oy) as usize * size + (x - ox) as usize;
                        if tile.coverage[i / 8] & (1 << (i % 8)) == 0 {
                            return false;
                        }
                        let at = ((y + self.dy) as usize * width + (x + self.dx) as usize) * 4;
                        if tile.pixels[i * 4 + 3] != strip[at + 3] {
                            return false;
                        }
                        total += 1;
                        if (0..3).all(|c| {
                            tile.pixels[i * 4 + c].abs_diff(strip[at + c]) <= BACKGROUND_TOLERANCE
                        }) {
                            agree += 1;
                            for c in 0..3 {
                                lo[c] = lo[c].min(strip[at + c]);
                                hi[c] = hi[c].max(strip[at + c]);
                            }
                        }
                    }
                }
                if agree * 20 < total * 19 {
                    return false;
                }
                self.structured |=
                    (0..3).any(|c| hi[c].saturating_sub(lo[c]) > 2 * BACKGROUND_TOLERANCE);
            }
        }
        true
    }
}
