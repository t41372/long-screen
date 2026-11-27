//! Verify an adjacent step when rows of the body moved by different vertical offsets.
//!
//! The claim checked here is that every row of the body translated by its own vertical offset while all rows shared
//! one horizontal offset, as the rows of a chat do when they spring behind the finger. Each piece of the evidence is
//! held to the bar a rigid step on the same cost already meets ([`super::odometry::measured_between_pixels`]), and the
//! pieces that moved must explain more than half of the points compared, the majority the screen-fixed split asks of
//! the part that moved. A slow zoom about a point inside the region fails that majority, because the rows near the
//! point stand still; a slow zoom while every row moves passes as a lag, since only the horizontal axis would tell them
//! apart.

use super::odometry::{clear_of, measured_between_pixels};
use super::OdometryInputs;
use crate::kernels::geometry::js_round;
use crate::kernels::motion::{SplitCosts, SplitSum};
use std::ops::Range;

/// Points a piece needs before it is measured: room for the native minimum of 12 valid shifted pairs after mask and
/// boundary clipping.
const MIN_POINTS: usize = 24;
/// Offsets within this many native pixels are one translation, as for the runner-ups of every native measurement.
const SEPARATE: i32 = 2;

pub(super) struct BandStep {
    pub delta: (i32, i32),
    pub reference_row: f64,
    pub vertical_range: (i32, i32),
}

/// A run of points, consecutive in row order, measured at one vertical offset.
struct Piece {
    points: Range<usize>,
    dy: i32,
    error: f64,
    at: SplitSum,
    /// The mean row of the points compared at `dy`.
    row: f64,
    /// The offset clears the bar. A piece measured at zero stood still.
    measured: bool,
}

impl Piece {
    fn moved(&self, dx: i32) -> bool {
        self.measured && (dx, self.dy) != (0, 0)
    }
}

struct Measure<'a> {
    costs: SplitCosts<'a>,
    points: &'a [i64],
    width: i64,
    dx: i32,
    range: i32,
}

impl Measure<'_> {
    fn x(&self, k: usize) -> f64 {
        (self.points[k] % self.width) as f64
    }

    fn y(&self, k: usize) -> f64 {
        (self.points[k] / self.width) as f64
    }

    /// The best vertical offset for `points` within `range` of `guess`, at the shared horizontal offset.
    fn piece(&self, points: Range<usize>, guess: i32) -> Piece {
        let dx = self.dx;
        let trials: Vec<(i32, SplitSum)> = (guess - self.range..=guess + self.range)
            .map(|dy| (dy, self.costs.sum(points.clone(), |_| (dx, dy))))
            .collect();
        let (dy, at) = trials
            .iter()
            .min_by(|a, b| {
                a.1.insensitive_mean()
                    .total_cmp(&b.1.insensitive_mean())
                    .then_with(|| a.0.abs_diff(guess).cmp(&b.0.abs_diff(guess)))
            })
            .copied()
            .expect("the window holds the guess");
        let runner_up = trials
            .iter()
            .filter(|(other, _)| other.abs_diff(dy) > SEPARATE as u32)
            .map(|(_, sum)| sum.insensitive_mean())
            .fold(f64::INFINITY, f64::min);
        let error = at.insensitive_mean();
        let (mut rows, mut compared) = (0.0, 0u32);
        for k in points.clone() {
            if self.costs.sum([k], |_| (dx, dy)).n > 0 {
                rows += self.y(k);
                compared += 1;
            }
        }
        Piece {
            measured: points.len() >= MIN_POINTS && measured_between_pixels(error, runner_up),
            row: if compared > 0 {
                rows / compared as f64
            } else {
                f64::NAN
            },
            points,
            dy,
            error,
            at,
        }
    }

    /// Splits the points at their median row, so the measurement is as local as the evidence allows: an unmeasured
    /// piece is split until it is too small to measure, and a measured one while both halves are measured too, since
    /// a piece can clear the bar at an offset between those of its rows. Each half searches around its parent's best
    /// offset, so the window does not bound the deformation across the region.
    fn split(&self, points: Range<usize>, guess: i32, out: &mut Vec<Piece>) {
        let piece = self.piece(points.clone(), guess);
        let Some(cut) = self.cut(&points) else {
            out.push(piece);
            return;
        };
        if piece.measured {
            let halves = [
                self.piece(points.start..cut, piece.dy),
                self.piece(cut..points.end, piece.dy),
            ];
            if !halves.iter().all(|half| half.measured) {
                out.push(piece);
                return;
            }
        }
        self.split(points.start..cut, piece.dy, out);
        self.split(cut..points.end, piece.dy, out);
    }

    /// Where to split `points` at their median row, keeping each row on one side; None when a half would hold fewer
    /// than [`MIN_POINTS`].
    fn cut(&self, points: &Range<usize>) -> Option<usize> {
        let rows = &self.points[points.clone()];
        let median = rows[rows.len() / 2] / self.width;
        let mut cut = rows.partition_point(|&p| p / self.width < median);
        if cut == 0 {
            cut = rows.partition_point(|&p| p / self.width <= median);
        }
        (cut >= MIN_POINTS && rows.len() - cut >= MIN_POINTS).then_some(points.start + cut)
    }

    /// Whether the left or the right half of a piece mostly stayed where it was on screen: a pane beside the body,
    /// not a control inside it.
    fn side_stood_still(&self, piece: &Piece, center_x: f64) -> bool {
        let (left, right): (Vec<usize>, Vec<usize>) =
            piece.points.clone().partition(|&k| self.x(k) < center_x);
        [left, right].into_iter().any(|side| {
            let sum = self.costs.sum(side, |_| (self.dx, piece.dy));
            sum.stayed > sum.moved
        })
    }

    /// Whether another broad proposal explains a piece as well: the same alias shift applied to the piece's own
    /// offset reaches a cost the piece's offset does not clear.
    fn ambiguous(&self, piece: &Piece, seed: (i32, i32), other: (i32, i32)) -> bool {
        let alias = piece.dy + other.1 - seed.1;
        let dx = other.0;
        (alias - self.range..=alias + self.range)
            .filter(|&dy| {
                dx.abs_diff(self.dx) > SEPARATE as u32 || dy.abs_diff(piece.dy) > SEPARATE as u32
            })
            .any(|dy| {
                let rival = self.costs.sum(piece.points.clone(), |_| (dx, dy));
                !clear_of(piece.error, rival.insensitive_mean())
            })
    }
}

pub(super) fn measure_bands(
    inputs: OdometryInputs<'_>,
    points: &[i64],
    seed: (i32, i32),
    competitors: &[(i32, i32)],
) -> Option<BandStep> {
    let width = inputs.image_width as i64;
    let mut ordered: Vec<i64> = points
        .iter()
        .copied()
        .filter(|&p| {
            let row = (p / width) as f64 - inputs.rect.y;
            row >= 0.0 && row < inputs.rect.height
        })
        .collect();
    ordered.sort_by_key(|&p| p / width);
    if ordered.len() < MIN_POINTS {
        return None;
    }
    let measure = Measure {
        costs: SplitCosts::new(
            inputs.previous,
            inputs.current,
            inputs.image_width as usize,
            inputs.image_height as usize,
            inputs.reference.or(inputs.mask),
            &ordered,
        ),
        points: &ordered,
        width,
        dx: seed.0,
        range: js_round(4.0 * inputs.f),
    };
    let mut pieces = Vec::new();
    measure.split(0..ordered.len(), seed.1, &mut pieces);

    let center_x = inputs.rect.x + inputs.rect.width / 2.0;
    let bands: Vec<&Piece> = pieces
        .iter()
        .filter(|piece| {
            piece.moved(seed.0)
                && !measure.side_stood_still(piece, center_x)
                && !competitors
                    .iter()
                    .any(|&other| measure.ambiguous(piece, seed, other))
        })
        .collect();
    // The points the claim explains must outnumber the rest of the points compared: those that stayed, changed, fit
    // no offset or fit another proposal as well.
    let explained: u32 = bands.iter().map(|piece| piece.at.moved).sum();
    let compared: u32 = pieces.iter().map(|piece| piece.at.n).sum();
    if bands.is_empty() || 2 * explained <= compared {
        return None;
    }
    let vertical_range = bands
        .iter()
        .fold((bands[0].dy, bands[0].dy), |(low, high), band| {
            (low.min(band.dy), high.max(band.dy))
        });
    // A one-pixel difference can come from choosing a different nearest pixel.
    if vertical_range.0.abs_diff(vertical_range.1) < SEPARATE as u32 {
        return None;
    }

    let center = inputs.rect.height / 2.0;
    let position = |band: &Piece, shift: f64| band.row - inputs.rect.y + band.dy as f64 * shift;
    let nearest = |row, shift| {
        let upper = bands
            .iter()
            .filter(|band| position(band, shift) <= row)
            .max_by(|a, b| position(a, shift).total_cmp(&position(b, shift)))?;
        let lower = bands
            .iter()
            .filter(|band| position(band, shift) >= row)
            .min_by(|a, b| position(a, shift).total_cmp(&position(b, shift)))?;
        // Pieces can move in discrete steps. Use a measured offset near the reference row without averaging
        // different translations.
        if row - position(upper, shift) <= position(lower, shift) - row {
            Some(upper.dy)
        } else {
            Some(lower.dy)
        }
    };

    // Follow a material row through the overlap instead of picking a new collection of screen rows each frame.
    // Otherwise changes in deformation at different rows accumulate even after the page returns to its original
    // shape. When the row leaves the verified overlap, restart halfway between the observations at the window center.
    let (dy, reference_row) = if let Some((row, dy)) = inputs
        .band_reference
        .and_then(|row| nearest(row - inputs.rect.y, 1.0).map(|dy| (row, dy)))
    {
        (dy, row)
    } else {
        let dy = nearest(center, 0.5)?;
        (dy, inputs.rect.y + center + dy as f64 / 2.0)
    };
    (seed.0 != 0 || dy != 0).then_some(BandStep {
        delta: (seed.0, dy),
        vertical_range,
        reference_row,
    })
}
