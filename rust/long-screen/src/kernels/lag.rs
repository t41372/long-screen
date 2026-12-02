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
    /// The strip was searched over the offsets, having failed the comparison at the step. In [`register`]'s strips:
    /// the strip matched the page at rest at no offset within the search, which tells against a bubble holding it
    /// being where its other strips put it; a strip that matches at several offsets as well tells nothing.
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

/// The page as frames at rest showed it, in canvas pixels: a frame placed at pose `(px, py)` shows its screen pixel
/// `(x, y)` at canvas pixel `(x + px, y + py)`. `luma` holds `width × height` pixels from canvas pixel `(x0, y0)`, -1
/// where no frame at rest showed the page.
pub struct Trusted<'a> {
    pub x0: i64,
    pub y0: i64,
    pub width: usize,
    pub height: usize,
    pub luma: &'a [i16],
}

impl Trusted<'_> {
    /// The luma at canvas pixel `(x, y)`, -1 where no frame at rest showed it.
    pub fn at(&self, x: i64, y: i64) -> i16 {
        let (lx, ly) = (x - self.x0, y - self.y0);
        if lx < 0 || ly < 0 || lx >= self.width as i64 || ly >= self.height as i64 {
            return -1;
        }
        self.luma[ly as usize * self.width + lx as usize]
    }
}

/// The page as one frame at rest showed it: its region's luma, -1 where the region does not own the pixel or an
/// occlusion covers it, placed at the frame's pose.
pub struct Rested {
    x0: i64,
    y0: i64,
    width: usize,
    height: usize,
    luma: Vec<i16>,
}

impl Rested {
    /// The region of `shown` as a frame at `pose` shows it.
    pub fn capture(shown: &Shown, pose: (i64, i64)) -> Self {
        let r = shown.region;
        let x0 = (r.x.ceil() as i64).max(0);
        let y0 = (r.y.ceil() as i64).max(0);
        let x1 = ((r.x + r.width).floor() as i64)
            .min(shown.width as i64)
            .max(x0);
        let y1 = ((r.y + r.height).floor() as i64)
            .min(shown.height as i64)
            .max(y0);
        let (width, height) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut pixels = vec![-1i16; width * height];
        for y in y0..y1 {
            let covering: Vec<&Rect> = shown
                .occlusions
                .iter()
                .filter(|o| (y as f64) >= o.y && (y as f64) < o.y + o.height)
                .collect();
            for x in x0..x1 {
                let i = y as usize * shown.width + x as usize;
                let owned = shown.code == 0 || shown.labels[i] == shown.code;
                if owned && !covering.iter().any(|o| o.contains(x as f64, y as f64)) {
                    pixels[(y - y0) as usize * width + (x - x0) as usize] = luma(shown.rgba, i);
                }
            }
        }
        Rested {
            x0: x0 + pose.0,
            y0: y0 + pose.1,
            width,
            height,
            luma: pixels,
        }
    }

    /// The captured page, to register on.
    pub fn trusted(&self) -> Trusted<'_> {
        Trusted {
            x0: self.x0,
            y0: self.y0,
            width: self.width,
            height: self.height,
            luma: &self.luma,
        }
    }
}

/// One frame's region, to put back on the page as it rested ([`register`]).
pub struct Shown<'a> {
    pub rgba: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// The atlas label plane and the region's code in it; code 0 means the whole rectangle is the region's.
    pub labels: &'a [u8],
    pub code: u8,
    pub region: Rect,
    pub occlusions: &'a [Rect],
    /// The source's decode noise (`MediaInfo.noise`).
    pub noise: f64,
}

/// The most one sample adds to a registration's cost when [`register`] decides whether a strip matches: a thin bar a
/// moving frame shows over the page and the frame at rest did not (iOS's scroll indicator, 9 px of 1,320, im_1130_a
/// frame 147) raises that cost by a fraction of a level instead of by one or two, more than a match allows at low
/// noise. The best offset and its rivals are still told apart on the whole differences: a strip of a few lines of
/// text on the page's background differs from a rival offset in few samples, by much.
const OUTLIER: u16 = 32;

/// Mean absolute luma difference of `samples` against the page as it rested, with the frame at `pose` and `dy` rows
/// lower, whole and with each sample's difference held to [`OUTLIER`], or `None` when fewer than half of them land on
/// pixels a frame at rest showed.
fn trusted_cost(
    samples: &[Sample],
    x0: i64,
    pose: (i64, i64),
    dy: i32,
    trusted: &Trusted,
) -> Option<(f64, f64)> {
    let (mut sum, mut held, mut n) = (0u64, 0u64, 0usize);
    for &(k, y, l) in samples {
        let t = trusted.at(x0 + 2 * k as i64 + pose.0, y + pose.1 + dy as i64);
        if t >= 0 {
            let d = (l - t).unsigned_abs();
            sum += d as u64;
            held += d.min(OUTLIER) as u64;
            n += 1;
        }
    }
    (n * 2 >= samples.len() && n > 0).then(|| (sum as f64 / n as f64, held as f64 / n as f64))
}

/// [`trusted_cost`] at every offset within `range`, from the pose outward, with `f64::INFINITY` for an offset whose
/// whole sum shows, part way, that it costs more than twice the best so far (no more than a match) plus `floor`: such
/// an offset can be neither the best nor a rival to it.
fn trusted_costs(
    samples: &[Sample],
    x0: i64,
    pose: (i64, i64),
    range: i32,
    trusted: &Trusted,
    noise: f64,
    floor: f64,
) -> Vec<(i32, f64, f64)> {
    let bar = noise / 2.0 + 0.5;
    let total = samples.len() as f64;
    let mut best: Option<f64> = None;
    let mut out = Vec::with_capacity(2 * range as usize + 1);
    for d in std::iter::once(0).chain((1..=range).flat_map(|d| [d, -d])) {
        let limit = (2.0 * best.map_or(bar, |b| b.min(bar)) + floor) * total;
        let (mut sum, mut held, mut n, mut over) = (0u64, 0u64, 0usize, false);
        for &(k, y, l) in samples {
            let t = trusted.at(x0 + 2 * k as i64 + pose.0, y + pose.1 + d as i64);
            if t >= 0 {
                let diff = (l - t).unsigned_abs();
                sum += diff as u64;
                held += diff.min(OUTLIER) as u64;
                n += 1;
                if sum as f64 > limit {
                    over = true;
                    break;
                }
            }
        }
        if over {
            out.push((d, f64::INFINITY, f64::INFINITY));
            continue;
        }
        if n * 2 < samples.len() || n == 0 {
            continue;
        }
        let c = sum as f64 / n as f64;
        out.push((d, c, held as f64 / n as f64));
        if best.is_none_or(|b| c < b) {
            best = Some(c);
        }
    }
    out
}

/// Whether the offset `best`, costing `at`, is the only one in `costs` (offset, cost, held cost) at which a strip
/// matches: no offset further than [`SEPARATE`] costs less than twice `at` and `floor` in another valley of the cost,
/// one cut off from `best` by a ridge at least `floor` above it. The slope of `best`'s own valley is no rival: text
/// whose strokes are rows thick, blurred by the video's coding, costs little more a few rows off. An offset cut short
/// or not measured is taken for a ridge.
fn clear(costs: &[(i32, f64, f64)], best: i32, at: f64, floor: f64) -> bool {
    let mut sorted: Vec<(i32, f64)> = costs.iter().map(|&(d, c, _)| (d, c)).collect();
    sorted.sort_by_key(|&(d, _)| d);
    let Ok(at_best) = sorted.binary_search_by_key(&best, |&(d, _)| d) else {
        return false;
    };
    // Walking away from `best` on one side, the highest cost passed is the ridge an offset is behind.
    let side = |walk: Vec<(i32, f64)>| {
        let (mut ridge, mut last) = (at, best);
        walk.into_iter().all(|(d, c)| {
            if (d - last).abs() > 1 {
                ridge = f64::INFINITY;
            }
            let rival = (d - best).abs() > SEPARATE && c < 2.0 * at + floor && ridge >= c + floor;
            ridge = ridge.max(c);
            last = d;
            !rival
        })
    };
    side(sorted[at_best + 1..].to_vec()) && side(sorted[..at_best].iter().rev().copied().collect())
}

/// Where a frame's strips show the page as frames at rest showed it: per strip of the region ([`strip_rows`]), the
/// offset beyond `pose` at which it matches the pixels in `trusted`, when one does within [`search_rows`] and no offset
/// further than [`SEPARATE`] from it matches nearly as well, and the strip lies in a run of at least [`PIECE`] strips
/// at that offset (a piece of the page). A strip `None` is left where `pose` puts it: it has too little structure,
/// overlaps too few pixels a frame at rest showed, repeats within the search, changed shape (a pressed bubble shrinks),
/// or matches alone.
pub fn register(shown: &Shown, pose: (i64, i64), trusted: &Trusted) -> Vec<Strip> {
    let pair = Pair {
        previous: shown.rgba,
        current: shown.rgba,
        width: shown.width,
        height: shown.height,
        labels: shown.labels,
        code: shown.code,
        region: shown.region,
        previous_occlusions: shown.occlusions,
        current_occlusions: shown.occlusions,
        step: (0, 0),
        noise: shown.noise,
        skip: 0,
    };
    let current = Rows::new(&pair, shown.rgba, shown.occlusions, 0);
    let (rows, range) = (
        strip_rows(shown.region.height),
        search_rows(shown.region.height),
    );
    let flat = (2.0 * shown.noise).round() as i16 + 2;
    let floor = 1.0 + shown.noise / 4.0;
    let x0 = current.x0 + current.phase;
    let tops: Vec<(i64, i64)> = (current.y0..current.y1)
        .step_by(rows as usize)
        .map(|top| (top, rows.min(current.y1 - top)))
        .collect();
    // Each strip on its own, in parallel when helpers exist.
    let strip = |top: i64, n: i64| -> Strip {
        let sparse = samples(&current, top, n, 8, 1);
        let (lo, hi) = sparse.iter().fold((i16::MAX, i16::MIN), |(lo, hi), s| {
            (lo.min(s.2), hi.max(s.2))
        });
        let structured = sparse.len() * 8 >= MIN_SAMPLES && hi - lo > flat;
        let (mut dy, mut nowhere) = (None, false);
        // Canvas rows the strip can reach within the search; a strip that cannot reach the page at rest is not searched.
        let reach = (top + pose.1 - range as i64, top + n + pose.1 + range as i64);
        let near = reach.1 > trusted.y0 && reach.0 < trusted.y0 + trusted.height as i64;
        // A strip that matches where the pose puts it is not searched further: at the pose it is no piece, and whether
        // another offset matches as well changes nothing but whether a bubble holding it keeps its place.
        let at_pose = structured
            && near
            && trusted_cost(&sparse, x0, pose, 0, trusted)
                .is_some_and(|(_, held)| matched(held, shown.noise));
        if at_pose {
            dy = Some(0);
        } else if structured && near {
            // The search runs on every second sparse column; the best offset is refined on all the samples.
            let coarse: Vec<Sample> = sparse.iter().copied().filter(|s| s.0 % 16 == 0).collect();
            let costs = trusted_costs(&coarse, x0, pose, range, trusted, shown.noise, floor);
            if let Some(&(best, at, held)) = costs
                .iter()
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.abs().cmp(&b.0.abs())))
            {
                let clear = clear(&costs, best, at, floor);
                nowhere = !matched(held, shown.noise);
                if !nowhere && clear {
                    let all = samples(&current, top, n, 1, 1);
                    dy = (best - SEPARATE..=best + SEPARATE)
                        .filter_map(|d| trusted_cost(&all, x0, pose, d, trusted).map(|c| (d, c)))
                        .min_by(|a, b| a.1 .0.total_cmp(&b.1 .0).then(a.0.abs().cmp(&b.0.abs())))
                        .filter(|&(_, (_, held))| matched(held, shown.noise))
                        .map(|(d, _)| d);
                }
            }
        }
        Strip {
            top,
            rows: n,
            structured,
            dy,
            searched: nowhere,
        }
    };
    let mut out: Vec<Strip> = tops
        .iter()
        .map(|&(top, n)| Strip {
            top,
            rows: n,
            structured: false,
            dy: None,
            searched: false,
        })
        .collect();
    let chunks = crate::kernels::pool::chunks_for(tops.len(), 2);
    let slots = crate::kernels::pool::SyncPtr(out.as_mut_ptr());
    crate::kernels::pool::par_for(chunks, |c| {
        let (a, b) = (
            crate::kernels::pool::split(tops.len(), chunks, c),
            crate::kernels::pool::split(tops.len(), chunks, c + 1),
        );
        for (k, &(top, n)) in tops.iter().enumerate().take(b).skip(a) {
            // SAFETY: chunks own disjoint ranges of `out`, which outlives `par_for`.
            unsafe { *slots.get().add(k) = strip(top, n) };
        }
    });
    // A strip matching alone, or with fewer than a piece's strips, is not a piece of the page.
    let mut i = 0;
    while i < out.len() {
        let Some(d) = out[i].dy else {
            i += 1;
            continue;
        };
        let j = (i..out.len())
            .find(|&j| out[j].dy != Some(d))
            .unwrap_or(out.len());
        if j - i < PIECE {
            out[i..j].iter_mut().for_each(|s| s.dy = None);
        }
        i = j;
    }
    out
}

/// A run of a frame's screen rows that the frame shows `dy` rows beyond its pose: a piece of the page that moved apart
/// from the rest of it, with what hangs from it, up to the rows of background on each side ([`bubbles`]). Put back, it
/// leaves `dy` rows on one side that show the background row next to it ([`source_rows`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub top: i64,
    pub rows: i64,
    pub dy: i32,
}

/// For each screen row `y0..y1` of a frame with `pieces`, the row of the frame it shows when its pieces are put back:
/// a piece's rows land `dy` rows away, and the rows it leaves repeat the row next to it on that side, which
/// [`bubbles`] made sure is background like the row beyond it; at the region's edge there is none, and they show
/// nothing (-1). Rows past `y0..y1` are not shown.
pub fn source_rows(pieces: &[Piece], y0: i64, y1: i64) -> Vec<i64> {
    let mut rows: Vec<i64> = (y0..y1).collect();
    let mut set = |from: i64, to: i64, row: &dyn Fn(i64) -> i64| {
        for y in from.max(y0)..to.min(y1) {
            rows[(y - y0) as usize] = row(y);
        }
    };
    for p in pieces {
        let (top, end, dy) = (p.top, p.top + p.rows, p.dy as i64);
        let fill = |row: i64| if (y0..y1).contains(&row) { row } else { -1 };
        if dy < 0 {
            set((end + dy).max(top), end, &|_| fill(end));
        } else if dy > 0 {
            set(top, (top + dy).min(end), &|_| fill(top - 1));
        }
    }
    for p in pieces {
        let dy = p.dy as i64;
        set(p.top + dy, p.top + p.rows + dy, &|y| y - dy);
    }
    rows
}

/// Of a frame's rows shown as `rows` ([`source_rows`]), how many at the region's top and at its bottom show nothing:
/// the rows a piece leaves at the region's edge. The frame shows the page nowhere there, so the canvas's bounds leave
/// them out, as they leave out the lines past the page's edges: counted in, a frame at the canvas's end leaves rows
/// there that no frame paints, and the print a transparent band beside its bar.
pub fn left_at_edges(rows: &[i64]) -> [i64; 2] {
    let top = rows.iter().take_while(|&&r| r < 0).count();
    let bottom = rows[top..].iter().rev().take_while(|&&r| r < 0).count();
    [top as i64, bottom as i64]
}

/// Where the frame shows the screen pixels of `occlusions` when its rows `y0..` come from `rows` ([`source_rows`]):
/// each run of rows showing covered rows of an occlusion, in its columns; rows showing their own row are left out.
pub fn moved_occlusions(occlusions: &[Rect], rows: &[i64], y0: i64) -> Vec<Rect> {
    let mut out = Vec::new();
    for o in occlusions {
        let covered = |y: i64, from: i64| {
            from != y && (from as f64) < o.y + o.height && ((from + 1) as f64) > o.y
        };
        let mut run: Option<i64> = None;
        for (y, &from) in (y0..).zip(rows.iter().chain([-1i64].iter())) {
            match (run, covered(y, from) && (y - y0) < rows.len() as i64) {
                (None, true) => run = Some(y),
                (Some(start), false) => {
                    out.push(Rect {
                        y: start as f64,
                        height: (y - start) as f64,
                        ..*o
                    });
                    run = None;
                }
                _ => {}
            }
        }
    }
    out
}

/// The frame of `shown` with its pieces put back ([`source_rows`]), within its region's rows and columns.
pub fn corrected(shown: &Shown, pieces: &[Piece]) -> Vec<u8> {
    let r = shown.region;
    let (y0, y1) = (r.y.ceil() as i64, (r.y + r.height).floor() as i64);
    shifted(
        shown.rgba,
        4,
        (shown.width, shown.height),
        (r.x.ceil() as i64, (r.x + r.width).floor() as i64),
        y0,
        &source_rows(pieces, y0, y1),
    )
}

/// A plane of `bytes` per pixel (`width × height`: RGBA, a mask) with screen row `y0 + i` showing row `rows[i]` within
/// `columns` (x0, x1), zeros where that row is not on the screen ([`source_rows`]'s rows not shown).
pub fn shifted(
    plane: &[u8],
    bytes: usize,
    (width, height): (usize, usize),
    columns: (i64, i64),
    y0: i64,
    rows: &[i64],
) -> Vec<u8> {
    let mut out = plane.to_vec();
    let (x0, x1) = (
        columns.0.clamp(0, width as i64) as usize * bytes,
        columns.1.clamp(0, width as i64) as usize * bytes,
    );
    for (y, &from) in (y0..).zip(rows) {
        if from == y || !(0..height as i64).contains(&y) {
            continue;
        }
        let a = y as usize * width * bytes;
        if (0..height as i64).contains(&from) {
            let b = from as usize * width * bytes;
            out[a + x0..a + x1].copy_from_slice(&plane[b + x0..b + x1]);
        } else {
            out[a + x0..a + x1].fill(0);
        }
    }
    out
}

/// Marks consistent in `mask` (one byte per screen pixel, non-zero = consistent) the pixels of `spans` (top, rows, dy:
/// rows of a frame at `pose` that match the page `trusted` holds `dy` rows lower) whose luma is the page's there,
/// within the flat bound: a thin bar over the rows that the frame at rest did not show (iOS's scroll indicator) keeps
/// what the mask says of it.
pub fn confirm(
    shown: &Shown,
    pose: (i64, i64),
    trusted: &Trusted,
    spans: &[(i64, i64, i32)],
    mask: &mut [u8],
) {
    let flat = (2.0 * shown.noise).round() as i16 + 2;
    let r = shown.region;
    let (x0, x1) = (
        (r.x.ceil() as i64).max(0),
        ((r.x + r.width).floor() as i64).min(shown.width as i64),
    );
    for &(top, rows, dy) in spans {
        for y in top.max(0)..(top + rows).min(shown.height as i64) {
            for x in x0..x1 {
                let i = y as usize * shown.width + x as usize;
                let t = trusted.at(x + pose.0, y + pose.1 + dy as i64);
                if t >= 0 && (luma(shown.rgba, i) - t).abs() <= flat {
                    mask[i] = 1;
                }
            }
        }
    }
}

/// The share of a row's samples that may stand off the background in a background row ([`bubbles`]): a scroll
/// indicator, 9 px of a 1,320 px screen, and specks.
pub const STRAY_SHARE: f64 = 1.0 / 32.0;

/// The pieces of a frame [`register`] put back on the page as it rested: its region's rows in bubbles, runs of rows
/// that are not background, each moving whole by the one offset its registered strips agree on. A row is background
/// when all but [`STRAY_SHARE`] of its samples are the region's most common luma, give or take a level: a bubble's fill
/// a few levels off the page is not background (im_1130_a frame 56, under a dimmed screen), and a thin bar down the
/// screen does not join the bubbles beside it (the scroll indicator). A bubble reaching past what the rest showed moves
/// with its part that the rest showed; a stretch of it without text moves with it. A bubble is not a piece when fewer
/// of its strips matched than matched nowhere within the search (a strip that matches at several offsets as well tells
/// nothing either way), when they matched at more than one offset (two bubbles touching while they spring apart), or
/// at the pose.
pub fn bubbles(shown: &Shown, strips: &[Strip]) -> Vec<Piece> {
    let pair = Pair {
        previous: shown.rgba,
        current: shown.rgba,
        width: shown.width,
        height: shown.height,
        labels: shown.labels,
        code: shown.code,
        region: shown.region,
        previous_occlusions: shown.occlusions,
        current_occlusions: shown.occlusions,
        step: (0, 0),
        noise: shown.noise,
        skip: 0,
    };
    let current = Rows::new(&pair, shown.rgba, shown.occlusions, 0);
    let mut histogram = [0u32; 256];
    for y in (current.y0..current.y1).step_by(4) {
        for k in (0..current.columns).step_by(4) {
            let l = current.peek(k, y);
            if l >= 0 {
                histogram[l as usize] += 1;
            }
        }
    }
    let background = (0..256).max_by_key(|&v| (histogram[v], v)).unwrap_or(0) as i16;
    let plain = |y: i64| {
        let (mut seen, mut off) = (0usize, 0usize);
        for k in 0..current.columns {
            let l = current.peek(k, y);
            if l >= 0 {
                seen += 1;
                off += usize::from((l - background).abs() > 1);
            }
        }
        off as f64 <= STRAY_SHARE * seen as f64
    };
    // A row of background the next one repeats (within the flat bound): the rows a piece leaves can repeat it.
    let flat = (2.0 * shown.noise).round() as i16 + 2;
    // On every pixel: a tail's tip is a few pixels wide, narrower than the samples' spacing.
    let r = shown.region;
    let (x0, x1) = (
        (r.x.ceil() as i64).clamp(0, shown.width as i64) as usize,
        ((r.x + r.width).floor() as i64).clamp(0, shown.width as i64) as usize,
    );
    let ours = |x: usize, y: usize| {
        (shown.code == 0 || shown.labels[y * shown.width + x] == shown.code)
            && !shown
                .occlusions
                .iter()
                .any(|o| o.contains(x as f64, y as f64))
    };
    let same = |a: i64, b: i64| {
        let (a, b) = (a as usize, b as usize);
        (x0..x1).all(|x| {
            let (i, j) = ((a * shown.width + x) * 4, (b * shown.width + x) * 4);
            !(ours(x, a) && ours(x, b))
                || (0..3)
                    .all(|c| (shown.rgba[i + c] as i16 - shown.rgba[j + c] as i16).abs() <= flat)
        })
    };
    let even = |a: i64, b: i64| {
        (current.y0..current.y1).contains(&a)
            && (current.y0..current.y1).contains(&b)
            && plain(a)
            && plain(b)
            && same(a, b)
    };
    // Only a bubble holding a strip that matched off the pose can be a piece: the rows are segmented from those
    // strips out.
    let mut out = Vec::new();
    let mut done = current.y0;
    for s in strips.iter().filter(|s| s.dy.is_some_and(|d| d != 0)) {
        let mut y = s.top.max(done);
        while y < (s.top + s.rows).min(current.y1) {
            if plain(y) {
                y += 1;
                continue;
            }
            let start = (done..y).rev().find(|&e| plain(e)).map_or(done, |e| e + 1);
            let end = (y..current.y1).find(|&e| plain(e)).unwrap_or(current.y1);
            if let Some(piece) = bubble(strips, start, end) {
                // What hangs from the bubble (a tail, the ends of a bar), background but for a few pixels, moves with
                // it: the piece runs to the rows of even background on each side. The side it leaves needs one.
                // At the region's edge the rows it leaves are not shown ([`source_rows`]); against other content,
                // with no row of background between, it has nothing to leave there and stays.
                let side = |mut rows: Box<dyn Iterator<Item = i64> + '_>, next: i64| {
                    rows.find_map(|y| {
                        if !plain(y) {
                            Some(Side::Blocked)
                        } else {
                            even(y, y + next).then_some(Side::Fill(y))
                        }
                    })
                    .unwrap_or(Side::Edge)
                };
                let above = side(Box::new((current.y0..start).rev()), -1);
                let below = side(Box::new(end..current.y1), 1);
                let top = match above {
                    Side::Fill(y) => y + 1,
                    Side::Edge if piece.dy > 0 => current.y0,
                    _ => start,
                };
                let bottom = match below {
                    Side::Fill(y) => y,
                    Side::Edge if piece.dy < 0 => current.y1,
                    _ => end,
                };
                let leaves = if piece.dy < 0 { below } else { above };
                if leaves != Side::Blocked {
                    out.push(Piece {
                        top,
                        rows: bottom - top,
                        dy: piece.dy,
                    });
                }
            }
            (done, y) = (end, end);
        }
    }
    out
}

/// What lies beyond a bubble on one side ([`bubbles`]): a row of background the next one repeats, the region's edge,
/// or other content first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Fill(i64),
    Edge,
    Blocked,
}

/// The bubble of rows `y..end` as a piece ([`bubbles`]), if its strips allow it.
fn bubble(strips: &[Strip], y: i64, end: i64) -> Option<Piece> {
    let over: Vec<&Strip> = strips
        .iter()
        .filter(|s| s.top < end && s.top + s.rows > y)
        .collect();
    let mut offsets = over.iter().filter_map(|s| s.dy);
    let nowhere = over.iter().filter(|s| s.searched).count();
    let matched = over.iter().filter(|s| s.dy.is_some()).count();
    let (Some(d), true) = (offsets.next(), matched >= nowhere) else {
        return None;
    };
    (d != 0 && offsets.all(|o| o == d)).then_some(Piece {
        top: y,
        rows: end - y,
        dy: d,
    })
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

    /// The rows stood still in their places for the last step: the frame may show the page as it rests.
    pub fn resting(&self) -> bool {
        !self.deformed && self.still >= 1
    }

    /// The rows stood still in their places for two steps in a row: one repeated frame is not a rest (im_1130_b
    /// frames 31–32 repeat while the bubbles are still apart).
    pub fn settled(&self) -> bool {
        !self.deformed && self.still >= 2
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
