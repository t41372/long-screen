//! Strips of a moving region that moved by different vertical offsets between two frames (docs/ARCHITECTURE.md §七
//! "弹簧滞后"): the bubbles of a chat springing behind the finger. A chat's bubble moves as a whole, but the distances
//! between bubbles stretch while the thread starts, turns or slows down, so no one translation explains the step.
//!
//! The region is cut into strips of equal height, each matched on its own against the previous frame at the poses'
//! step and, where that fails, at every vertical offset within a search range. A strip straddling two bubbles that
//! moved apart matches at neither offset and is left unmeasured; a strip inside one bubble measures that bubble's
//! offset. Strips are not cut at flat rows: a narrow column (a scroll indicator, an avatar) makes every row of a thread
//! non-flat (im_1130_a frame 138: every full-width row from 666 to 2613).

use crate::kernels::geometry::Rect;

/// Offsets within this many rows of a strip's best are the same measurement (the nearest pixel chosen differently);
/// offsets further away are rivals.
pub const SEPARATE: i32 = 2;
/// Samples a strip needs before it is measured.
const MIN_SAMPLES: usize = 64;
/// Consecutive strips that make one rigid piece of the page: three 64ths of the region's height, the height of the
/// smallest bubble of a chat (a one-line message on an iPhone is about 105 native rows of a 2,223-row thread).
pub const PIECE: usize = 3;

/// Two consecutive frames of one region and the step their poses imply.
pub struct Pair<'a> {
    pub previous: &'a [u8],
    pub current: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// The atlas label plane and the region's code in it; code 0 means the whole rectangle is the region's.
    pub labels: &'a [u8],
    pub code: u8,
    pub region: Rect,
    pub previous_occlusions: &'a [Rect],
    pub current_occlusions: &'a [Rect],
    /// Where the poses put the content of current screen pixel (x, y) in the previous frame: (x + step.0, y + step.1).
    pub step: (i64, i64),
    /// The source's decode noise (`MediaInfo.noise`): 10 for decoded video, 0 for lossless sources.
    pub noise: f64,
    /// Strips, by index (bit `i` for strip `i`), not to search: the previous step searched them and found no offset
    /// ([`Springs::failed`]).
    pub skip: u128,
}

/// One strip of the region's rows on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub top: i64,
    pub rows: i64,
    /// The strip has enough samples, and enough contrast among them, to be matched at all.
    pub structured: bool,
    /// The vertical offset beyond the poses' step at which the strip shows what the previous frame showed. `None` when
    /// the strip has too little structure or too few of its rows were in the previous frame, when no offset matches,
    /// when another offset matches as well, and when the strip stood still on screen while the poses moved (a part that
    /// does not scroll with the region).
    pub dy: Option<i32>,
    /// The strip was searched over the offsets, having failed the comparison at the step.
    pub searched: bool,
}

/// Rows of one strip: a 64th of the region's height, at least 8.
pub fn strip_rows(region_height: f64) -> i64 {
    ((region_height / 64.0).round() as i64).max(8)
}

/// How far from the poses' step a strip is looked for: a 24th of the region's height, at least 8 rows. The largest
/// offset a piece of a springing thread measured from its step was 60 rows of a 2,223-row region, a 37th
/// (im_1130_a; test-results/quality-1127/1130/lagprobe/).
pub fn search_rows(region_height: f64) -> i32 {
    ((region_height / 24.0).round() as i32).max(8)
}

#[inline]
fn luma(rgba: &[u8], i: usize) -> i16 {
    ((rgba[i * 4] as i32 * 77 + rgba[i * 4 + 1] as i32 * 150 + rgba[i * 4 + 2] as i32 * 29) >> 8)
        as i16
}

/// The region's pixels of one frame on its even sample columns (`x0 + phase + 2k`), luma or -1 where the region does
/// not own the pixel or it is occluded. A row a search reads at many offsets is converted whole the first time
/// ([`Rows::at`]); the sparse comparison at the step reads its few pixels directly ([`Rows::peek`]), which keeps a
/// rigid step at a small share of the render's time.
struct Rows<'a> {
    pair: &'a Pair<'a>,
    rgba: &'a [u8],
    occlusions: &'a [Rect],
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    phase: i64,
    columns: usize,
    rows: Vec<Option<Box<[i16]>>>,
}

impl<'a> Rows<'a> {
    fn new(pair: &'a Pair<'a>, rgba: &'a [u8], occlusions: &'a [Rect], phase: i64) -> Self {
        let r = pair.region;
        let x0 = (r.x.ceil() as i64).max(0);
        let y0 = (r.y.ceil() as i64).max(0);
        let x1 = ((r.x + r.width).floor() as i64)
            .min(pair.width as i64)
            .max(x0);
        let y1 = ((r.y + r.height).floor() as i64)
            .min(pair.height as i64)
            .max(y0);
        Rows {
            pair,
            rgba,
            occlusions,
            x0,
            y0,
            x1,
            y1,
            phase,
            columns: ((x1 - x0) as usize).div_ceil(2),
            rows: vec![None; (y1 - y0) as usize],
        }
    }

    /// Sample column `k` of screen row `y`, given that row `y` lies in the region, among `covering`, the occlusions
    /// that cover some of the row.
    fn pixel(&self, k: usize, y: i64, covering: &[&Rect]) -> i16 {
        let x = self.x0 + self.phase + 2 * k as i64;
        if x < self.x0 || x >= self.x1 {
            return -1;
        }
        let (pair, i) = (self.pair, y as usize * self.pair.width + x as usize);
        let owned = pair.code == 0 || pair.labels[i] == pair.code;
        if !owned || covering.iter().any(|o| o.contains(x as f64, y as f64)) {
            return -1;
        }
        luma(self.rgba, i)
    }

    fn covering(&self, y: i64) -> Vec<&'a Rect> {
        let sy = y as f64;
        self.occlusions
            .iter()
            .filter(|o| sy >= o.y && sy < o.y + o.height)
            .collect()
    }

    /// Screen row `y`'s samples, the whole row converted the first time it is read; `None` outside the region.
    fn row(&mut self, y: i64) -> Option<&[i16]> {
        if y < self.y0 || y >= self.y1 {
            return None;
        }
        let row = (y - self.y0) as usize;
        if self.rows[row].is_none() {
            let covering = self.covering(y);
            let line = (0..self.columns)
                .map(|k| self.pixel(k, y, &covering))
                .collect();
            self.rows[row] = Some(line);
        }
        self.rows[row].as_deref()
    }

    /// Sample column `k` of screen row `y`, from the converted row if there is one.
    fn peek(&self, k: usize, y: i64) -> i16 {
        if y < self.y0 || y >= self.y1 || k >= self.columns {
            return -1;
        }
        match &self.rows[(y - self.y0) as usize] {
            Some(line) => line[k],
            None => {
                let x = self.x0 + self.phase + 2 * k as i64;
                if x < self.x0 || x >= self.x1 {
                    return -1;
                }
                let (pair, i) = (self.pair, y as usize * self.pair.width + x as usize);
                let owned = pair.code == 0 || pair.labels[i] == pair.code;
                if !owned
                    || self
                        .occlusions
                        .iter()
                        .any(|o| o.contains(x as f64, y as f64))
                {
                    return -1;
                }
                luma(self.rgba, i)
            }
        }
    }
}

/// One current pixel of a strip: its sample column, screen row and luma.
type Sample = (usize, i64, i16);

/// The current frame's samples of rows `top..top + rows` whose column index is a multiple of `every` and whose row is
/// `top` plus a multiple of `down`.
fn samples(current: &Rows, top: i64, rows: i64, every: usize, down: i64) -> Vec<Sample> {
    let mut out = Vec::new();
    for y in (top..top + rows).step_by(down as usize) {
        for k in (0..current.columns).step_by(every) {
            let l = current.peek(k, y);
            if l >= 0 {
                out.push((k, y, l));
            }
        }
    }
    out
}

/// Mean absolute luma difference of `samples` against the previous frame at the poses' vertical step plus `dy`, or
/// `None` when fewer than half of them land on the previous frame's region. Reads the previous frame's pixels directly,
/// for a comparison made once.
fn cost(samples: &[Sample], previous: &Rows, step_y: i64, dy: i32) -> Option<f64> {
    let (mut sum, mut n) = (0u64, 0usize);
    for &(k, y, l) in samples {
        let p = previous.peek(k, y + step_y + dy as i64);
        if p >= 0 {
            sum += (l - p).unsigned_abs() as u64;
            n += 1;
        }
    }
    (n * 2 >= samples.len() && n > 0).then(|| sum as f64 / n as f64)
}

/// The sum of absolute luma differences of `samples` (in row order) against the previous frame `shift` rows down, and
/// how many samples landed on its region; the previous rows are converted whole, for a search that reads them at many
/// shifts. `None` once the sum passes `limit` after some row.
fn scan(samples: &[Sample], previous: &mut Rows, shift: i64, limit: f64) -> Option<(u64, usize)> {
    let (mut sum, mut n, mut i) = (0u64, 0usize, 0);
    while i < samples.len() {
        let y = samples[i].1;
        let j = i + samples[i..].iter().take_while(|s| s.1 == y).count();
        if let Some(row) = previous.row(y + shift) {
            for &(k, _, l) in &samples[i..j] {
                let p = row[k];
                if p >= 0 {
                    sum += (l - p).unsigned_abs() as u64;
                    n += 1;
                }
            }
            if sum as f64 > limit {
                return None;
            }
        }
        i = j;
    }
    Some((sum, n))
}

/// The cost below which samples show what the previous frame showed: half the source's decode noise, plus half a level.
fn matched(cost: f64, noise: f64) -> bool {
    cost <= noise / 2.0 + 0.5
}

/// The one offset within `range` at which a strip matches, if one does and no offset further than [`SEPARATE`] from it
/// matches nearly as well: the rival must cost twice as much plus a noise floor. The offsets are scanned on the strip's
/// sparse `coarse` sample; the best is refined on all its `samples`.
fn unique_offset(
    coarse: &[Sample],
    samples: &[Sample],
    previous: &mut Rows,
    step_y: i64,
    range: i32,
    noise: f64,
) -> Option<i32> {
    // The offsets from the step outward. An offset stops being summed once its sum shows it costs at least twice the
    // best so far (no more than a match) plus the floor: it cannot be the best, and it is no rival to it. Most offsets
    // stop after a small share of the samples.
    let floor = 1.0 + noise / 4.0;
    let bar = noise / 2.0 + 0.5;
    let n = coarse.len() as f64;
    let mut best: Option<(i32, f64)> = None;
    let mut costs: Vec<(i32, f64)> = Vec::with_capacity(2 * range as usize + 1);
    for dy in std::iter::once(0).chain((1..=range).flat_map(|d| [d, -d])) {
        let limit = (2.0 * best.map_or(bar, |(_, b)| b.min(bar)) + floor) * n;
        let Some((sum, m)) = scan(coarse, previous, step_y + dy as i64, limit) else {
            costs.push((dy, f64::INFINITY));
            continue;
        };
        if m * 2 < coarse.len() || m == 0 {
            continue;
        }
        let c = sum as f64 / m as f64;
        costs.push((dy, c));
        if best.is_none_or(|(_, b)| c < b) {
            best = Some((dy, c));
        }
    }
    let (best, at) = best?;
    if !matched(at, noise) {
        return None;
    }
    let clear = costs
        .iter()
        .filter(|(dy, _)| (dy - best).abs() > SEPARATE)
        .all(|&(_, c)| c >= 2.0 * at + floor);
    if !clear {
        return None;
    }
    // The exact row among the neighbours of the coarse best, on every sample.
    (best - SEPARATE..=best + SEPARATE)
        .filter_map(|dy| {
            let (sum, m) = scan(samples, previous, step_y + dy as i64, f64::INFINITY)?;
            (m * 2 >= samples.len() && m > 0).then(|| (dy, sum as f64 / m as f64))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.abs().cmp(&b.0.abs())))
        .map(|(dy, _)| dy)
}

/// How much of a step to measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// Every strip at the step on a sparse sample, which is all [`still`] needs.
    AtStep,
    /// Also search the strips that did not match at the step, for [`springing`].
    Offsets,
}

/// Measures every strip of the region. A strip is first compared at the poses' step on a sparse sample: every sixteenth
/// column, but every row, since a vertical offset shows only on the rows a sample reads, and text whose strokes are a
/// row or two thick leaves every fourth row blank (the synthetic thread's text: a sample of every fourth row left most
/// of its strips flat or matching at every offset alike). With [`Measure::Offsets`], strips that did not match there
/// are scanned over the offsets on the same sample and refined on every other column, but only where at least
/// [`PIECE`] of them in a row did not (fewer cannot be a piece of the page that moved), and the strips that matched at
/// the step are checked for a rival offset only once a piece moved otherwise. A rigid step reads a sixteenth of the
/// region's pixels.
pub fn strips(pair: &Pair, measure: Measure) -> Vec<Strip> {
    let current = Rows::new(pair, pair.current, pair.current_occlusions, 0);
    let mut previous = Rows::new(pair, pair.previous, pair.previous_occlusions, pair.step.0);
    let (rows, range) = (
        strip_rows(pair.region.height),
        search_rows(pair.region.height),
    );
    let flat = (2.0 * pair.noise).round() as i16 + 2;
    let mut out = Vec::new();
    let mut top = current.y0;
    while top < current.y1 {
        let n = rows.min(current.y1 - top);
        let sparse = samples(&current, top, n, 8, 1);
        let (lo, hi) = sparse.iter().fold((i16::MAX, i16::MIN), |(lo, hi), s| {
            (lo.min(s.2), hi.max(s.2))
        });
        // The sparse sample holds an eighth of the strip's samples.
        let structured = sparse.len() * 8 >= MIN_SAMPLES && hi - lo > flat;
        let at_step = structured
            && cost(&sparse, &previous, pair.step.1, 0).is_some_and(|c| matched(c, pair.noise));
        out.push(Strip {
            top,
            rows: n,
            structured,
            dy: at_step.then_some(0),
            searched: false,
        });
        top += n;
    }
    if measure == Measure::AtStep {
        return out;
    }
    let coarse = |current: &Rows, s: &Strip| samples(current, s.top, s.rows, 8, 1);
    // A strip that stood still on screen while the poses moved does not scroll with the region (a bar over a map).
    let stood_still = |current: &Rows, previous: &mut Rows, s: &Strip| {
        pair.step.1 != 0
            && cost(&coarse(current, s), previous, 0, 0).is_some_and(|c| matched(c, pair.noise))
    };
    let unmatched = |s: &Strip| s.structured && s.dy.is_none();
    let mut i = 0;
    while i < out.len() {
        if !unmatched(&out[i]) {
            i += 1;
            continue;
        }
        let j = (i..out.len())
            .find(|&j| !unmatched(&out[j]))
            .unwrap_or(out.len());
        if j - i >= PIECE {
            for (k, s) in out[i..j].iter_mut().enumerate() {
                let skipped = i + k < 128 && pair.skip & (1 << (i + k)) != 0;
                if skipped || stood_still(&current, &mut previous, s) {
                    continue;
                }
                let (sparse, all) = (coarse(&current, s), samples(&current, s.top, s.rows, 1, 1));
                s.dy = unique_offset(&sparse, &all, &mut previous, pair.step.1, range, pair.noise)
                    .filter(|&d| pair.step.1 == 0 || d != -pair.step.1 as i32);
                s.searched = true;
            }
        }
        i = j;
    }
    if pieces(&out).iter().any(|&(d, _)| d != 0) {
        for s in out.iter_mut().filter(|s| s.dy == Some(0)) {
            let (sparse, all) = (coarse(&current, s), samples(&current, s.top, s.rows, 1, 1));
            s.dy = unique_offset(&sparse, &all, &mut previous, pair.step.1, range, pair.noise)
                .filter(|&d| d == 0);
        }
    }
    out
}

/// The rigid pieces a step measured: runs of at least [`PIECE`] consecutive strips at one offset, as (offset, strips).
pub fn pieces(strips: &[Strip]) -> Vec<(i32, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < strips.len() {
        let Some(d) = strips[i].dy else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < strips.len() && strips[j].dy == Some(d) {
            j += 1;
        }
        if j - i >= PIECE {
            out.push((d, j - i));
        }
        i = j;
    }
    out
}

/// Whether the step pulled the region's rows apart: rigid pieces of the page [`SEPARATE`] rows apart, and the pieces'
/// offsets, in the region's order, changing in more than one place. A single strip off the step is not enough: across
/// 43 recordings of pages that scroll rigidly, steps with one or two strips off it came from sticky bars, animations
/// and repeated rows. One band apart from the rest is not enough either: it is what a header collapsing at its own
/// speed over the page looks like (header-lag-collapse, new_ip_8), or a card that grows and pushes the page below it
/// down (new_mac_2 frame 30). Across 46 recordings, the steps that started the three chats' springs changed them
/// several times (im_1130_a frame 56, im_1130_b frame 23, bc_ip4 frame 28), and no other recording had such a step
/// (test-results/quality-1127/1130/deform/).
pub fn springing(strips: &[Strip]) -> bool {
    let offsets: Vec<i32> = pieces(strips).into_iter().map(|(d, _)| d).collect();
    let (lo, hi) = offsets
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &d| (lo.min(d), hi.max(d)));
    let changes = offsets.windows(2).filter(|w| w[0] != w[1]).count();
    lo <= hi && hi - lo >= SEPARATE && changes >= 2
}

/// Whether nothing moved: the poses did not move, no strip measured another offset, and no piece of the page that could
/// be matched failed to match where it was (a bubble resting a fraction of a pixel away from its place still moves:
/// im_1130_a frame 55).
pub fn still(step: (i64, i64), strips: &[Strip]) -> bool {
    if step != (0, 0) || strips.iter().any(|s| s.dy.is_some_and(|d| d != 0)) {
        return false;
    }
    let mut run = 0;
    for s in strips {
        run = if s.structured && s.dy.is_none() {
            run + 1
        } else {
            0
        };
        if run >= PIECE {
            return false;
        }
    }
    true
}

/// Whether a region's rows are out of their places, frame after frame. They leave them on a step that moves them apart
/// ([`springing`]) and are back once nothing moved for two steps in a row: one still step is not enough, because a
/// recording repeats a frame now and then while the rows keep moving (im_1130_b frames 31 and 32, 1/60 s apart in the
/// middle of a flick, differ in 21 pixels while the thread is still stretched).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Springs {
    pub deformed: bool,
    still: u8,
    /// The last frame that showed the rows at rest in their places: a [`still`] step while they were not out of them.
    /// Only rest shows that: rows moving together may keep the distances they were pulled to, a spring is seen only once
    /// its pieces are [`SEPARATE`] rows apart, and a finger pressing a bubble changes it without moving it. The rows may
    /// have left their places at any frame after this one (im_1130_a frame 55; the synthetic flick's first moving frames,
    /// whose cells trail by 1–2 rows: test-results/quality-1127/1130/spring/).
    pub last_rest: Option<u32>,
    /// The strips a measured step searched over the offsets and found nowhere (bit `i` for strip `i`), which later
    /// steps do not search until the strip matches at the step again: content changing where it is, a panel pinned over the region, a video playing
    /// in it fail every step, and searching them again every step cost a fifth of the render on new_ip_6 and new_ip_7.
    /// The rows of a chat that starts to spring matched at the step before, at rest or moving together.
    pub failed: u128,
}

impl Springs {
    /// How much of a step with the poses' `step` to measure: nothing while the rows are out of their places and the
    /// poses moved (the step cannot be still, and the rows are already out of place), the comparison at the step while
    /// they are out of place and the poses did not move, the search for pieces apart otherwise.
    pub fn needs(&self, step: (i64, i64)) -> Option<Measure> {
        match (self.deformed, step == (0, 0)) {
            (true, false) => None,
            (true, true) => Some(Measure::AtStep),
            (false, _) => Some(Measure::Offsets),
        }
    }

    /// A step [`Springs::needs`] asked nothing of: the poses moved.
    pub fn moved(&mut self) {
        self.still = 0;
        self.failed = 0;
    }

    /// Frame `frame`'s step, measured against the previous frame.
    pub fn observe(&mut self, frame: u32, step: (i64, i64), strips: &[Strip]) {
        // A strip searched in vain, or skipped for it, stays skipped until it matches at the step again.
        let before = self.failed;
        self.failed = strips
            .iter()
            .enumerate()
            .filter(|(i, s)| *i < 128 && s.dy.is_none() && (s.searched || before & (1 << i) != 0))
            .fold(0, |m, (i, _)| m | 1 << i);
        if springing(strips) {
            self.deformed = true;
            self.still = 0;
        } else if still(step, strips) {
            self.rest(frame);
        } else {
            self.still = 0;
        }
    }

    /// Frame `frame` repeated the previous frame at the same pose.
    pub fn rest(&mut self, frame: u32) {
        self.still = self.still.saturating_add(1);
        if self.still >= 2 {
            self.deformed = false;
        }
        if !self.deformed {
            self.last_rest = Some(frame);
        }
    }
}

#[cfg(test)]
#[path = "lag_tests.rs"]
mod tests;
