//! The page a canvas's frames showed while its rows were in their places (docs/ARCHITECTURE.md §七 "弹簧滞后").
//!
//! A chat springs behind the finger: while it starts, turns or slows down, its bubbles sit away from their places by
//! different amounts, so a frame placed then shows a bubble a few rows from where the page has it. Where a frame whose
//! rows were in their places showed the page, a frame whose rows were not is a worse view of it than any clean one: the
//! vote ([`super::run`]) grades its cells there no better than veiled. Where only such frames showed the page, they keep
//! their grades, so content seen only while the thread moved is chosen as before.

use super::{Footprint, CELL};

/// One bit per world cell ([`CELL`] × [`CELL`] world pixels, world-aligned) of a canvas.
pub struct RestCells {
    cx0: i64,
    cy0: i64,
    cw: usize,
    ch: usize,
    bits: Vec<u64>,
}

impl RestCells {
    /// The cells covering a canvas's world rect, one more on each side for a rect that is not cell-aligned.
    pub fn covering(x: i64, y: i64, width: usize, height: usize) -> Self {
        let (cx0, cy0) = (x.div_euclid(CELL as i64), y.div_euclid(CELL as i64));
        let cx1 = (x + width as i64).div_euclid(CELL as i64) + 1;
        let cy1 = (y + height as i64).div_euclid(CELL as i64) + 1;
        let (cw, ch) = ((cx1 - cx0) as usize, (cy1 - cy0) as usize);
        RestCells {
            cx0,
            cy0,
            cw,
            ch,
            bits: vec![0; (cw * ch).div_ceil(64)],
        }
    }

    /// Bytes [`RestCells::covering`] takes for a canvas of `width × height`.
    pub fn bytes(width: usize, height: usize) -> usize {
        ((width / CELL + 2) * (height / CELL + 2)).div_ceil(64) * 8
    }

    /// Marks every world cell whose pixels the footprint shows, all of them, at `pose`.
    pub fn mark(&mut self, footprint: &Footprint<'_>, pose: (i64, i64)) {
        let c = CELL as i64;
        let wx0 = (footprint.x + pose.0).div_euclid(c);
        let wy0 = (footprint.y + pose.1).div_euclid(c);
        let wx1 = (footprint.x + footprint.width as i64 + pose.0).div_euclid(c);
        let wy1 = (footprint.y + footprint.height as i64 + pose.1).div_euclid(c);
        for cy in wy0.max(self.cy0)..=wy1.min(self.cy0 + self.ch as i64 - 1) {
            for cx in wx0.max(self.cx0)..=wx1.min(self.cx0 + self.cw as i64 - 1) {
                let whole = (0..c).all(|dy| {
                    (0..c).all(|dx| footprint.contains(cx * c + dx - pose.0, cy * c + dy - pose.1))
                });
                if whole {
                    let i = (cy - self.cy0) as usize * self.cw + (cx - self.cx0) as usize;
                    self.bits[i >> 6] |= 1 << (i & 63);
                }
            }
        }
    }

    /// Whether a frame with its rows in place showed the world cell holding world pixel (wx, wy).
    #[inline]
    pub fn seen(&self, wx: i64, wy: i64) -> bool {
        let (cx, cy) = (
            wx.div_euclid(CELL as i64) - self.cx0,
            wy.div_euclid(CELL as i64) - self.cy0,
        );
        if cx < 0 || cy < 0 || cx >= self.cw as i64 || cy >= self.ch as i64 {
            return false;
        }
        let i = cy as usize * self.cw + cx as usize;
        self.bits[i >> 6] & (1 << (i & 63)) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn footprint(mask: &[u8], width: usize, height: usize) -> Footprint<'_> {
        Footprint {
            x: 10,
            y: 20,
            width,
            height,
            mask,
        }
    }

    #[test]
    fn only_cells_the_footprint_shows_whole_are_marked() {
        // A 6 × 4 footprint at screen (10, 20) whose pixel (2, 1), screen (12, 21), is not the layer's.
        let mut mask = vec![1u8; 24];
        mask[6 + 2] = 0;
        let mut rest = RestCells::covering(0, 0, 100, 100);
        // An odd pose: the footprint shows world x 13..19, y 27..31, and its hidden pixel is world (15, 28).
        rest.mark(&footprint(&mask, 6, 4), (3, 7));
        // The one world cell all of whose pixels it shows: x 16..18, y 28..30.
        assert!(rest.seen(16, 28) && rest.seen(17, 29));
        // Cells it shows in part: the hidden pixel's (x 14..16, y 28..30), and cells reaching past its edges.
        assert!(!rest.seen(14, 28));
        assert!(!rest.seen(13, 27) && !rest.seen(18, 28) && !rest.seen(16, 30));
        assert!(!rest.seen(-5, 3) && !rest.seen(400, 3));
    }

    #[test]
    fn an_even_pose_marks_every_whole_cell_but_the_hidden_pixel_s() {
        let mut mask = vec![1u8; 24];
        mask[6 + 2] = 0;
        let mut rest = RestCells::covering(0, 0, 100, 100);
        // World x 10..16, y 27..31; the hidden pixel is world (12, 28).
        rest.mark(&footprint(&mask, 6, 4), (0, 7));
        assert!(rest.seen(10, 28) && rest.seen(14, 29));
        assert!(!rest.seen(12, 28) && !rest.seen(13, 29));
        assert!(!rest.seen(10, 30) && !rest.seen(10, 26));
    }

    #[test]
    fn a_canvas_away_from_the_origin_is_covered() {
        let mut rest = RestCells::covering(-31, 4001, 9, 9);
        let mask = vec![1u8; 9 * 9];
        rest.mark(
            &Footprint {
                x: 0,
                y: 0,
                width: 9,
                height: 9,
                mask: &mask,
            },
            (-31, 4001),
        );
        assert!(rest.seen(-30, 4002) && rest.seen(-24, 4008));
        assert!(!rest.seen(-32, 4002) && !rest.seen(-22, 4008));
        assert_eq!(RestCells::bytes(9, 9), 8);
    }
}
