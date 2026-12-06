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
    /// The strip was searched over the offsets, having failed the comparison at the step. In [`track`]'s strips:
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

/// The page of a moving region as its frames showed it, in canvas pixels (canvas pixel = screen pixel + pose): the
/// region's luma, -1 where the region does not own the pixel, an occlusion covered it or no frame showed it, and per row
/// whether a frame at rest showed it ([`Page::rested`]). It starts as one frame at rest showed the page
/// ([`Page::capture`]); while a springing thread is tracked it grows by what each frame shows beyond it, put back
/// ([`Page::extend`]), and takes what a later rest shows ([`Page::rest`]).
pub struct Page {
    x0: i64,
    y0: i64,
    width: usize,
    height: usize,
    luma: Vec<i16>,
    /// Per row: 0 nothing shown, 1 a tracked frame put it there, 2 a frame at rest showed it.
    state: Vec<u8>,
    /// The most rows it holds: [`PAGE_HEIGHTS`] heights of the region it was captured from.
    most: i64,
}

/// The most rows a [`Page`] holds, in heights of the region it was captured from: the frame, the bubbles lagging
/// behind it by up to a few hundred rows, and what the thread turns back to. Past that, the rows furthest from the ones
/// a frame adds go ([`Page::cover`]).
pub const PAGE_HEIGHTS: i64 = 3;

/// A region's pixel columns and rows on screen.
fn bounds(shown: &Shown) -> (i64, i64, i64, i64) {
    let r = shown.region;
    let x0 = (r.x.ceil() as i64).max(0);
    let y0 = (r.y.ceil() as i64).max(0);
    let x1 = ((r.x + r.width).floor() as i64)
        .min(shown.width as i64)
        .max(x0);
    let y1 = ((r.y + r.height).floor() as i64)
        .min(shown.height as i64)
        .max(y0);
    (x0, y0, x1, y1)
}

impl Page {
    /// The region of `shown` as a frame at rest at `pose` shows it.
    pub fn capture(shown: &Shown, pose: (i64, i64)) -> Self {
        let (x0, y0, x1, y1) = bounds(shown);
        let mut page = Page {
            x0: x0 + pose.0,
            y0: y0 + pose.1,
            width: (x1 - x0) as usize,
            height: (y1 - y0) as usize,
            luma: vec![-1; ((x1 - x0) * (y1 - y0)) as usize],
            state: vec![0; (y1 - y0) as usize],
            most: PAGE_HEIGHTS * (y1 - y0).max(1),
        };
        page.rest(shown, pose, 0);
        page
    }

    /// The bytes the page holds: its luma, two a pixel, and one a row.
    pub fn bytes(&self) -> usize {
        self.luma.len() * 2 + self.state.len()
    }

    /// The page, to register on.
    pub fn trusted(&self) -> Trusted<'_> {
        Trusted {
            x0: self.x0,
            y0: self.y0,
            width: self.width,
            height: self.height,
            luma: &self.luma,
        }
    }

    /// Whether a frame at rest showed canvas row `y`.
    pub fn rested(&self, y: i64) -> bool {
        self.state(y) == 2
    }

    /// What showed canvas row `y`: 0 nothing, 1 a tracked frame, 2 a frame at rest.
    fn state(&self, y: i64) -> u8 {
        if y >= self.y0 && y < self.y0 + self.height as i64 {
            self.state[(y - self.y0) as usize]
        } else {
            0
        }
    }

    /// Makes room for canvas columns `x0..x1` and rows `y0..y1`, with room to spare on a side the rows grow on: the
    /// page grows a little with every frame of a scroll. It holds at most `most` rows: past that, the rows furthest
    /// from the ones asked for go, and the page is a window that moves with the frames, at least three quarters of it
    /// on the rows asked for and behind them (a thread flung through without a rest of two steps grew it by every row
    /// it showed, 2 bytes a pixel, without bound). Its rows stay at their canvas rows; a frame the window has left
    /// behind is tracked on the rows it holds and adds the rest anew.
    fn cover(&mut self, (x0, y0, x1, y1): (i64, i64, i64, i64)) {
        let (sx1, sy1) = (self.x0 + self.width as i64, self.y0 + self.height as i64);
        if x0 >= self.x0 && y0 >= self.y0 && x1 <= sx1 && y1 <= sy1 {
            return;
        }
        let most = self.most.max(y1 - y0);
        // Room to spare ahead at most a quarter of the window: the rest of it is the rows behind.
        let spare = (self.height as i64 / 2)
            .max(64)
            .min(most / 4)
            .min(most - (y1 - y0));
        let (nx0, nx1) = (x0.min(self.x0), x1.max(sx1));
        let mut ny0 = if y0 < self.y0 { y0 - spare } else { self.y0 };
        let mut ny1 = if y1 > sy1 { y1 + spare } else { sy1 };
        if ny1 - ny0 > most {
            // The side the rows grow on stays; the other gives way.
            if y1 > sy1 {
                ny0 = ny1 - most;
            } else {
                ny1 = ny0 + most;
            }
        }
        let (width, height) = ((nx1 - nx0) as usize, (ny1 - ny0) as usize);
        let mut luma = vec![-1i16; width * height];
        let mut state = vec![0u8; height];
        let x = (self.x0 - nx0) as usize;
        for row in 0..self.height {
            let y = row as i64 + self.y0;
            if !(ny0..ny1).contains(&y) {
                continue;
            }
            let line = (y - ny0) as usize;
            luma[line * width + x..line * width + x + self.width]
                .copy_from_slice(&self.luma[row * self.width..(row + 1) * self.width]);
            state[line] = self.state[row];
        }
        *self = Page {
            x0: nx0,
            y0: ny0,
            width,
            height,
            luma,
            state,
            most: self.most,
        };
    }

    /// Writes the region of `shown` at `pose`, its screen row `y` showing its row `from(y)` (`-1`: nothing): every pixel
    /// (`all`), or only those the page does not have.
    fn write(&mut self, shown: &Shown, pose: (i64, i64), from: &dyn Fn(i64) -> i64, all: bool) {
        let (x0, y0, x1, y1) = bounds(shown);
        let shown_rows: Vec<(i64, i64)> = (y0..y1)
            .map(|y| (y, from(y)))
            .filter(|&(_, f)| (0..shown.height as i64).contains(&f))
            .collect();
        let (Some(first), Some(last)) = (shown_rows.first(), shown_rows.last()) else {
            return;
        };
        self.cover((
            x0 + pose.0,
            first.0 + pose.1,
            x1 + pose.0,
            last.0 + pose.1 + 1,
        ));
        for &(y, f) in &shown_rows {
            let covering: Vec<&Rect> = shown
                .occlusions
                .iter()
                .filter(|o| (f as f64) >= o.y && (f as f64) < o.y + o.height)
                .collect();
            let line = (y + pose.1 - self.y0) as usize;
            let row = line * self.width;
            self.state[line] = self.state[line].max(1);
            for x in x0..x1 {
                let at = row + (x + pose.0 - self.x0) as usize;
                if !all && self.luma[at] >= 0 {
                    continue;
                }
                let i = f as usize * shown.width + x as usize;
                let owned = shown.code == 0 || shown.labels[i] == shown.code;
                if owned && !covering.iter().any(|o| o.contains(x as f64, f as f64)) {
                    self.luma[at] = luma(shown.rgba, i);
                }
            }
        }
    }

    /// Adds what a tracked frame at `pose` shows where the page has nothing, with its bubbles `placed` put back
    /// ([`pieces_of`], [`source_rows`]). Pixels the page has stay: the page keeps the place it first gave a bubble. Only
    /// the rows from the frame's first bubble to its last, as put back, are added: background past them tells nothing
    /// yet, since a bubble lagging behind may still come into it (spring-thread-carry: the background a frame showed
    /// below its last bubble took the rows where the next frame put a timestamp, which then matched the page nowhere).
    pub fn extend(&mut self, shown: &Shown, pose: (i64, i64), placed: &[Placed]) {
        self.extend_by(shown, pose, placed, &pieces_of(shown, placed));
    }

    /// [`Page::extend`], given the frame's `pieces` of its bubbles `placed`.
    pub fn extend_by(
        &mut self,
        shown: &Shown,
        pose: (i64, i64),
        placed: &[Placed],
        pieces: &[Piece],
    ) {
        let (_, y0, _, y1) = bounds(shown);
        let rows = source_rows(pieces, y0, y1);
        let at = |p: &Placed| (p.top + p.dy as i64, p.top + p.rows + p.dy as i64);
        let span = placed
            .iter()
            .map(at)
            .fold((i64::MAX, i64::MIN), |(a, b), (t, e)| (a.min(t), b.max(e)));
        self.write(
            shown,
            pose,
            &|y| {
                if (span.0..span.1).contains(&y) {
                    rows.get((y - y0) as usize).copied().unwrap_or(-1)
                } else {
                    -1
                }
            },
            false,
        );
    }

    /// A frame at rest at `pose`, its rows `dy` rows beyond it: what it shows replaces the page's, and is the page at
    /// rest.
    pub fn rest(&mut self, shown: &Shown, pose: (i64, i64), dy: i32) {
        let (_, y0, _, y1) = bounds(shown);
        let at = (pose.0, pose.1 + dy as i64);
        self.write(shown, at, &|y| y, true);
        for y in (y0 + at.1).max(self.y0)..(y1 + at.1).min(self.y0 + self.height as i64) {
            self.state[(y - self.y0) as usize] = 2;
        }
    }
}

/// One frame's region, to put back on the page as it rested ([`track`]).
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

/// The most one sample adds to a registration's cost when [`track`] decides whether a strip matches: a thin bar a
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

/// The offsets within `range` rows of `centres`, from each outward, the first centre first at every distance: `[0]`
/// gives 0, 1, -1, 2, -2 and on.
fn around(centres: &[i32], range: i32) -> Vec<i32> {
    let (lo, hi) = centres
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)));
    let mut seen = vec![false; (hi - lo + 2 * range + 1).max(0) as usize];
    let mut out = Vec::with_capacity(seen.len());
    for k in 0..=range {
        for &c in centres {
            for d in [c + k, c - k] {
                let i = (d - lo + range) as usize;
                if !seen[i] {
                    seen[i] = true;
                    out.push(d);
                }
            }
        }
    }
    out
}

/// [`trusted_cost`] at each of `offsets` in turn, with `f64::INFINITY` for an offset whose whole sum shows, part way,
/// that it costs more than twice the best so far (no more than a match) plus `floor`: such an offset can be neither the
/// best nor a rival to it.
fn trusted_costs(
    samples: &[Sample],
    x0: i64,
    pose: (i64, i64),
    offsets: &[i32],
    trusted: &Trusted,
    noise: f64,
    floor: f64,
) -> Vec<(i32, f64, f64)> {
    let bar = noise / 2.0 + 0.5;
    let total = samples.len() as f64;
    let mut best: Option<f64> = None;
    let mut out = Vec::with_capacity(offsets.len());
    for &d in offsets {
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

/// One strip of a frame registered on `trusted` ([`track`]): the offset beyond `pose` at which it matches,
/// looked for within `range` rows of `centres`. A strip that matches at a centre is not searched further: there it is
/// where the page has it, and whether another offset matches as well changes nothing but whether a bubble holding it
/// keeps its place. Otherwise the search runs on every second sparse column, the best offset refined on all the
/// samples; it must match, and no offset further than [`SEPARATE`] from it in another valley of the cost may match nearly
/// as well ([`clear`]). `searched` marks a strip that matched nowhere within the search.
#[allow(clippy::too_many_arguments)]
fn strip_at(
    current: &Rows,
    (top, n): (i64, i64),
    pose: (i64, i64),
    trusted: &Trusted,
    centres: &[i32],
    range: i32,
    noise: f64,
) -> Strip {
    let flat = (2.0 * noise).round() as i16 + 2;
    let floor = 1.0 + noise / 4.0;
    let x0 = current.x0 + current.phase;
    let sparse = samples(current, top, n, 8, 1);
    let (lo, hi) = sparse.iter().fold((i16::MAX, i16::MIN), |(lo, hi), s| {
        (lo.min(s.2), hi.max(s.2))
    });
    let structured = sparse.len() * 8 >= MIN_SAMPLES
        && hi - lo > flat
        && changes_down(current, &sparse, top + n, flat);
    let (mut dy, mut nowhere) = (None, false);
    // Canvas rows the strip can reach within the search; a strip that cannot reach the page is not searched.
    let (c0, c1) = centres
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &c| (lo.min(c), hi.max(c)));
    let reach = (
        top + pose.1 + (c0 - range) as i64,
        top + n + pose.1 + (c1 + range) as i64,
    );
    let near = reach.1 > trusted.y0 && reach.0 < trusted.y0 + trusted.height as i64;
    let at_centre = (structured && near)
        .then(|| {
            centres.iter().copied().find(|&c| {
                trusted_cost(&sparse, x0, pose, c, trusted)
                    .is_some_and(|(_, held)| matched(held, noise))
            })
        })
        .flatten();
    if at_centre.is_some() {
        dy = at_centre;
    } else if structured && near {
        let coarse: Vec<Sample> = sparse.iter().copied().filter(|s| s.0 % 16 == 0).collect();
        let costs = trusted_costs(
            &coarse,
            x0,
            pose,
            &around(centres, range),
            trusted,
            noise,
            floor,
        );
        if let Some(&(best, at, held)) = costs
            .iter()
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.abs().cmp(&b.0.abs())))
        {
            let clear = clear(&costs, best, at, floor);
            nowhere = !matched(held, noise);
            if !nowhere && clear {
                let all = samples(current, top, n, 1, 1);
                dy = (best - SEPARATE..=best + SEPARATE)
                    .filter_map(|d| trusted_cost(&all, x0, pose, d, trusted).map(|c| (d, c)))
                    .min_by(|a, b| a.1 .0.total_cmp(&b.1 .0).then(a.0.abs().cmp(&b.0.abs())))
                    .filter(|&(_, (_, held))| matched(held, noise))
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
}

/// Whether some of `samples` differ from the pixel below them (above row `end`) by more than `flat`: rows that all
/// repeat one another (a flat fill between the page's margins, whose only edges run down the screen) match at every
/// offset alike and tell nothing of one (test-results/quality-1127/1130/tracking/: such a strip in a bubble matched at
/// the pose and held the bubble at two offsets).
fn changes_down(current: &Rows, samples: &[Sample], end: i64, flat: i16) -> bool {
    samples.iter().any(|&(k, y, l)| {
        let below = if y + 1 < end {
            current.peek(k, y + 1)
        } else {
            -1
        };
        below >= 0 && (l - below).abs() > flat
    })
}

/// The region of `shown` as one frame of a pair with itself, to read its rows ([`Rows`]).
fn alone<'a>(shown: &'a Shown<'a>) -> Pair<'a> {
    Pair {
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
    }
}

/// Every strip of the region ([`strip_rows`]), each measured by `strip` on its own, in parallel when helpers exist.
fn each_strip(
    current: &Rows,
    height: f64,
    strip: &(dyn Fn((i64, i64)) -> Strip + Sync),
) -> Vec<Strip> {
    let rows = strip_rows(height);
    let tops: Vec<(i64, i64)> = (current.y0..current.y1)
        .step_by(rows as usize)
        .map(|top| (top, rows.min(current.y1 - top)))
        .collect();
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
        for (k, &at) in tops.iter().enumerate().take(b).skip(a) {
            // SAFETY: chunks own disjoint ranges of `out`, which outlives `par_for`.
            unsafe { *slots.get().add(k) = strip(at) };
        }
    });
    out
}

/// A run of a frame's screen rows that the frame shows `dy` rows beyond its pose: a piece of the page that moved apart
/// from the rest of it, with what hangs from it, up to the rows of background on each side ([`pieces_of`]). Put back, it
/// leaves `dy` rows on one side that show the background row next to it ([`source_rows`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub top: i64,
    pub rows: i64,
    pub dy: i32,
}

/// For each screen row `y0..y1` of a frame with `pieces`, the row of the frame it shows when its pieces are put back:
/// a piece's rows land `dy` rows away, and the rows it leaves repeat the row next to it on that side, which
/// [`pieces_of`] made sure is background like the row beyond it; at the region's edge there is none, and they show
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
/// there that no frame paints, and the print a transparent band beside its bar (bc_ip4 frame 69, the thread's turn:
/// its top card, put back 48 rows down, left 48 transparent rows under the header).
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

/// Of `spans` (top, rows, dy: rows of a frame at `pose` that match the page `trusted` holds `dy` rows lower), the
/// pixels whose luma is the page's there, within the flat bound, as runs (screen row, first column, end column): a thin
/// bar over the rows that the frame at rest did not show (iOS's scroll indicator) is not among them. `trusted` must be
/// the page as it was before the frame added to it ([`Page::extend`]): the rows it adds would match themselves.
pub fn confirmed(
    shown: &Shown,
    pose: (i64, i64),
    trusted: &Trusted,
    spans: &[(i64, i64, i32)],
) -> Vec<(i64, i64, i64)> {
    let flat = (2.0 * shown.noise).round() as i16 + 2;
    let r = shown.region;
    let (x0, x1) = (
        (r.x.ceil() as i64).max(0),
        ((r.x + r.width).floor() as i64).min(shown.width as i64),
    );
    let mut runs = Vec::new();
    for &(top, rows, dy) in spans {
        for y in top.max(0)..(top + rows).min(shown.height as i64) {
            let mut start = None;
            for x in x0..=x1 {
                let same = x < x1 && {
                    let t = trusted.at(x + pose.0, y + pose.1 + dy as i64);
                    t >= 0
                        && (luma(shown.rgba, y as usize * shown.width + x as usize) - t).abs()
                            <= flat
                };
                match (same, start) {
                    (true, None) => start = Some(x),
                    (false, Some(s)) => {
                        runs.push((y, s, x));
                        start = None;
                    }
                    _ => {}
                }
            }
        }
    }
    runs
}

/// Of `spans` (top, rows, dy: rows of a frame that match the page `dy` rows lower), the rows the frame paints `dy` rows
/// away when screen row `y0 + i` shows row `rows[i]` ([`source_rows`] of its pieces), as runs of the same form. A
/// bubble no piece moved ([`pieces_of`]: no background to leave on one side) stays where the frame shows it, and the
/// page there says nothing about its rows (confirming them at the offset the piece would have moved them by marked
/// pixels consistent where the frame paints other rows); rows a piece paints over are not painted at all.
pub fn landed(spans: &[(i64, i64, i32)], rows: &[i64], y0: i64) -> Vec<(i64, i64, i32)> {
    let mut out = Vec::new();
    for &(top, n, dy) in spans {
        let lands = |y: i64| {
            let at = y + dy as i64 - y0;
            at >= 0 && rows.get(at as usize) == Some(&y)
        };
        let mut start = None;
        for y in top..=top + n {
            match (y < top + n && lands(y), start) {
                (true, None) => start = Some(y),
                (false, Some(s)) => {
                    out.push((s, y - s, dy));
                    start = None;
                }
                _ => {}
            }
        }
    }
    out
}

/// Marks consistent in `mask` (one byte per screen pixel of a frame `width` wide, non-zero = consistent) the pixels of
/// `runs` ([`confirmed`]).
pub fn mark(runs: &[(i64, i64, i64)], width: usize, mask: &mut [u8]) {
    for &(y, x0, x1) in runs {
        let row = y as usize * width;
        mask[row + x0 as usize..row + x1 as usize].fill(1);
    }
}

/// The share of a row's samples that may stand off the background in a background row ([`track`]): a scroll
/// indicator, 9 px of a 1,320 px screen, and specks.
pub const STRAY_SHARE: f64 = 1.0 / 32.0;

/// A frame's region told apart into bubbles at rows of background ([`track`]): rows where all but [`STRAY_SHARE`] of
/// the samples are the region's most common luma, give or take a level. A bubble's fill a few levels off the page is
/// not background (im_1130_a frame 56, under a dimmed screen), and a thin bar down the screen does not join the bubbles
/// beside it (the scroll indicator).
struct Ground<'a> {
    shown: &'a Shown<'a>,
    /// The region's rows on screen.
    y0: i64,
    y1: i64,
    /// The region's pixel columns on screen.
    x0: usize,
    x1: usize,
    /// The region's most common luma.
    background: i16,
    /// Per row `y0..y1`: background.
    plain: Vec<bool>,
}

impl<'a> Ground<'a> {
    fn new(shown: &'a Shown<'a>) -> Self {
        let pair = alone(shown);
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
        // Per row, in parallel chunks of rows, each writing its own slots.
        let n = (current.y1 - current.y0) as usize;
        let mut plain = vec![false; n];
        let chunks = crate::kernels::pool::chunks_for(n, 64);
        let out = crate::kernels::pool::SyncPtr(plain.as_mut_ptr());
        crate::kernels::pool::par_for(chunks, |c| {
            let (a, b) = (
                crate::kernels::pool::split(n, chunks, c),
                crate::kernels::pool::split(n, chunks, c + 1),
            );
            for i in a..b {
                let y = current.y0 + i as i64;
                let (mut seen, mut off) = (0usize, 0usize);
                for k in 0..current.columns {
                    let l = current.peek(k, y);
                    if l >= 0 {
                        seen += 1;
                        off += usize::from((l - background).abs() > 1);
                    }
                }
                // SAFETY: chunks own disjoint ranges of `plain`, which outlives `par_for`.
                unsafe { *out.get().add(i) = off as f64 <= STRAY_SHARE * seen as f64 };
            }
        });
        let r = shown.region;
        Ground {
            shown,
            y0: current.y0,
            y1: current.y1,
            // On every pixel: a tail's tip is a few pixels wide, narrower than the samples' spacing.
            x0: (r.x.ceil() as i64).clamp(0, shown.width as i64) as usize,
            x1: ((r.x + r.width).floor() as i64).clamp(0, shown.width as i64) as usize,
            background,
            plain,
        }
    }

    /// Whether region row `y` is background.
    fn plain(&self, y: i64) -> bool {
        self.plain[(y - self.y0) as usize]
    }

    fn ours(&self, x: usize, y: usize) -> bool {
        let shown = self.shown;
        (shown.code == 0 || shown.labels[y * shown.width + x] == shown.code)
            && !shown
                .occlusions
                .iter()
                .any(|o| o.contains(x as f64, y as f64))
    }

    /// A row of background the next one repeats (within the flat bound): the rows a piece leaves can repeat it.
    fn even(&self, a: i64, b: i64) -> bool {
        let (shown, flat) = (self.shown, (2.0 * self.shown.noise).round() as i16 + 2);
        (self.y0..self.y1).contains(&a)
            && (self.y0..self.y1).contains(&b)
            && self.plain(a)
            && self.plain(b)
            && (self.x0..self.x1).all(|x| {
                let (a, b) = (a as usize, b as usize);
                let (i, j) = ((a * shown.width + x) * 4, (b * shown.width + x) * 4);
                !(self.ours(x, a) && self.ours(x, b))
                    || (0..3).all(|c| {
                        (shown.rgba[i + c] as i16 - shown.rgba[j + c] as i16).abs() <= flat
                    })
            })
    }

    /// How many pixels of region row `y` stand off the background, when a sixty-fourth of them or fewer (a scroll
    /// indicator, 9 px of 1,320): the samples miss a tail a few dozen pixels wide, and a light one is within the noise's
    /// flat bound of the page, so a row of it repeated as background left a bar under the bubble (im_1130_b frame 43).
    fn stray(&self, y: i64) -> Option<usize> {
        let shown = self.shown;
        let (mut seen, mut off) = (0usize, 0usize);
        for x in self.x0..self.x1 {
            if !self.ours(x, y as usize) {
                continue;
            }
            let i = (y as usize * shown.width + x) * 4;
            let l = ((shown.rgba[i] as i32 * 77
                + shown.rgba[i + 1] as i32 * 150
                + shown.rgba[i + 2] as i32 * 29)
                >> 8) as i16;
            seen += 1;
            off += usize::from((l - self.background).abs() > 1);
        }
        (64 * off <= seen).then_some(off)
    }

    /// What lies beyond a bubble, walking `rows` away from it, `next` the step to the row after each: of the rows of
    /// background before other content, the one the next row repeats with the fewest pixels off the background, the
    /// nearest of those. A tail narrows to a point, its last rows within a scroll indicator's share, each like the next:
    /// the first of them, repeated where the bubble left rows, drew a bar from the bubble down to the next one
    /// (im_1130_b frames 31–49).
    fn side(&self, rows: impl Iterator<Item = i64>, next: i64) -> Side {
        let mut best: Option<(usize, i64)> = None;
        for y in rows {
            if !self.plain(y) {
                return best.map_or(Side::Blocked, |(_, y)| Side::Fill(y));
            }
            let Some(off) = self.stray(y).filter(|_| self.even(y, y + next)) else {
                continue;
            };
            if best.is_none_or(|(least, _)| off < least) {
                best = Some((off, y));
            }
            if off == 0 {
                break;
            }
        }
        best.map_or(Side::Edge, |(_, y)| Side::Fill(y))
    }

    /// The bubbles: runs of rows that are not background.
    fn bubbles(&self) -> Vec<(i64, i64)> {
        let mut out = Vec::new();
        let mut y = self.y0;
        while y < self.y1 {
            if self.plain(y) {
                y += 1;
                continue;
            }
            let end = (y..self.y1).find(|&e| self.plain(e)).unwrap_or(self.y1);
            out.push((y, end));
            y = end;
        }
        out
    }

    /// The bubble of rows `start..end` moved `dy` rows, as a piece. What hangs from it (a tail, the ends of a bar),
    /// background but for a few pixels, moves with it: the piece runs to the rows of even background on each side. The
    /// side it leaves needs one: at the region's edge the rows it leaves are not shown ([`source_rows`]); against other
    /// content, with no row of background between, it has nothing to leave there and stays.
    fn piece(&self, start: i64, end: i64, dy: i32) -> Option<Piece> {
        let above = self.side((self.y0..start).rev(), -1);
        let below = self.side(end..self.y1, 1);
        let top = match above {
            Side::Fill(y) => y + 1,
            Side::Edge if dy > 0 => self.y0,
            _ => start,
        };
        let bottom = match below {
            Side::Fill(y) => y,
            Side::Edge if dy < 0 => self.y1,
            _ => end,
        };
        let leaves = if dy < 0 { below } else { above };
        (leaves != Side::Blocked).then_some(Piece {
            top,
            rows: bottom - top,
            dy,
        })
    }
}

/// What lies beyond a bubble on one side ([`Ground::piece`]): a row of background the next one repeats, the region's edge,
/// or other content first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Fill(i64),
    Edge,
    Blocked,
}

/// One bubble of a tracked frame ([`track`]): screen rows `top..top + rows`, shown `dy` rows beyond the frame's pose, and
/// how that offset was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub top: i64,
    pub rows: i64,
    pub dy: i32,
    pub found: Found,
}

/// How a tracked bubble's offset was found ([`track`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// It matches the page where a frame at rest showed it: where the page rests.
    Rest,
    /// It matches the page where a tracked frame put it.
    Page,
    /// The page has none of it, or it matches nowhere there: placed by the bubbles beside it.
    Placed,
}

/// Where a frame of a springing thread shows each of its bubbles on `page`, which the frames since the thread last
/// rested built up ([`Page`]): per bubble (a run of rows that are not background), the offset beyond `pose` at which it
/// matches the page, else one placed from the bubbles beside it.
///
/// - A bubble is looked for around the offset the frame before gave the canvas rows it covers at the pose (`previous`:
///   canvas top, rows, offset), as well as around the pose: the bubbles of a thread carried far lag more than a search
///   from the pose reaches (bc_ip4 frames 80–83: the card 105–110 rows from where the rest showed it, the search 93),
///   and they lag a few rows more or less from one frame to the next.
/// - A bubble at least [`PIECE`] strips tall moves by the offset its strips ([`strip_at`]) agree on: at least [`PIECE`]
///   of them at that one offset, none at another, and no fewer than matched nowhere. A strip that told nothing (a flat
///   fill, an offset as good as another) does not break it up (bc_ip4 frame 87: −86, −86, nothing, −86, −86).
/// - A shorter bubble (a timestamp, a one-line message) is matched whole, on its own pixels, those off the background:
///   on all of its pixels a few glyphs would match wherever the page around them is blank. Every offset of the search
///   is weighed before one is taken.
/// - A bubble that matched nowhere, or that the page has not shown, takes the offset of the nearest bubble that matched,
///   plus the slope of the offsets of the bubbles that matched where a rest showed the page, within half the region of
///   it and an eighth of the region apart: the lags of a springing thread grow with the distance from the finger, and
///   only those bubbles' offsets carry no error of an earlier placement (a slope through placed bubbles feeds each
///   placement's error into the next: test-results/quality-1127/1130/tracking/). With no bubble matched, it keeps the
///   offset the frame before gave its rows.
pub fn track(
    shown: &Shown,
    pose: (i64, i64),
    page: &Page,
    previous: &[(i64, i64, i32)],
) -> Vec<Placed> {
    track_torn(shown, pose, page, previous).placed
}

/// A tracked frame ([`track_torn`]): its bubbles, the pieces they make ([`pieces_of`]) and whether it is torn.
pub struct Tracked {
    pub placed: Vec<Placed>,
    pub pieces: Vec<Piece>,
    pub torn: bool,
}

/// As [`track`], and whether the frame is torn: whether the strips of a bubble a rest showed whole take one offset above
/// a row and another below it ([`cut_once`]). A bubble is rigid, so such a frame's rows lag in bands, not as its
/// bubbles; what it shows of a bubble past what the page has is torn too, and the page takes none of it (springy-thread
/// frame 8, which put a card the page had part of 10 rows off, where the last rest found it and moved the whole
/// screen).
pub fn track_torn(
    shown: &Shown,
    pose: (i64, i64),
    page: &Page,
    previous: &[(i64, i64, i32)],
) -> Tracked {
    let pair = alone(shown);
    let current = Rows::new(&pair, shown.rgba, shown.occlusions, 0);
    let trusted = page.trusted();
    let ground = Ground::new(shown);
    let (rows, range, height) = (
        strip_rows(shown.region.height),
        search_rows(shown.region.height),
        shown.region.height,
    );
    let predicted = |top: i64, n: i64| -> Option<i32> {
        let (a, b) = (top + pose.1, top + n + pose.1);
        previous
            .iter()
            .map(|&(t, r, d)| (b.min(t + r) - a.max(t), d))
            .filter(|&(overlap, _)| overlap > 0)
            .max_by_key(|&(overlap, _)| overlap)
            .map(|(_, d)| d)
    };
    let centres = |top: i64, n: i64| match predicted(top, n) {
        Some(p) if p != 0 => vec![p, 0],
        _ => vec![0],
    };
    let strips = each_strip(&current, height, &|(top, n)| {
        strip_at(
            &current,
            (top, n),
            pose,
            &trusted,
            &centres(top, n),
            range,
            shown.noise,
        )
    });
    let bubbles = ground.bubbles();
    let over = |a: i64, b: i64| -> Vec<Option<i32>> {
        strips
            .iter()
            .filter(|s| s.top < b && s.top + s.rows > a)
            .map(|s| s.dy)
            .collect()
    };
    let torn = bubbles
        .iter()
        .any(|&(a, b)| (a..b).all(|y| page.state(y + pose.1) == 2) && cut_once(&over(a, b)));
    let matched: Vec<Option<i32>> = bubbles
        .iter()
        .map(|&(a, b)| {
            let big = b - a >= PIECE as i64 * rows;
            big.then(|| pooled(&strips, a, b)).flatten().or_else(|| {
                let every = if big { 8 } else { 1 };
                whole(
                    &current,
                    &ground,
                    (a, b),
                    every,
                    pose,
                    &trusted,
                    &centres(a, b - a),
                    range,
                    shown.noise,
                )
            })
        })
        .collect();
    // Whether a bubble matched where a frame at rest showed the page: a strip's rows of it there, or all of it. Matched
    // there, its offset is the page's at rest, whatever the frames made of the rest of it (the card the opening rest
    // cut, of which the rest showed half).
    let rested = |a: i64, b: i64, d: i32| {
        let rest = (a + pose.1 + d as i64..b + pose.1 + d as i64)
            .filter(|&y| page.state(y) == 2)
            .count() as i64;
        rest >= rows.min(b - a)
    };
    let middle = |a: i64, b: i64| (a + b) as f64 / 2.0;
    let known: Vec<(f64, i32, bool)> = bubbles
        .iter()
        .zip(&matched)
        .filter_map(|(&(a, b), d)| d.map(|d| (middle(a, b), d, rested(a, b, d))))
        .collect();
    let placed: Vec<Placed> = bubbles
        .iter()
        .zip(matched)
        .map(|(&(a, b), d)| match d {
            Some(d) => Placed {
                top: a,
                rows: b - a,
                dy: d,
                found: if rested(a, b, d) {
                    Found::Rest
                } else {
                    Found::Page
                },
            },
            None => Placed {
                top: a,
                rows: b - a,
                dy: place(&known, middle(a, b), height)
                    .unwrap_or_else(|| predicted(a, b - a).unwrap_or(0)),
                found: Found::Placed,
            },
        })
        .collect();
    let pieces = pieces_on(&ground, &placed);
    Tracked {
        placed,
        pieces,
        torn,
    }
}

/// Whether a bubble's strips, top to bottom (`None` where one matched nowhere or told nothing), take one offset above a
/// row and another below it: two offsets more than twice [`SEPARATE`] apart, at least [`PIECE`] strips within
/// [`SEPARATE`] of each, those of one all above those of the other. Strips that interleave the two, or one offset at
/// both ends of the other, are not a band edge: the real recordings' bubbles whose strips take two offsets all do so,
/// some of them lines of text alike enough to match a line away; why the rest do is not known
/// (test-results/quality-1127/1130/tracking/README.md).
fn cut_once(strips: &[Option<i32>]) -> bool {
    let all: Vec<i32> = strips.iter().flatten().copied().collect();
    let (Some(&lo), Some(&hi)) = (all.iter().min(), all.iter().max()) else {
        return false;
    };
    let side: Vec<bool> = all
        .iter()
        .filter(|&&d| (d - lo).abs() <= SEPARATE || (d - hi).abs() <= SEPARATE)
        .map(|&d| (d - hi).abs() <= SEPARATE)
        .collect();
    let high = side.iter().filter(|&&h| h).count();
    let switches = side.windows(2).filter(|w| w[0] != w[1]).count();
    hi - lo > 2 * SEPARATE && high >= PIECE && side.len() - high >= PIECE && switches == 1
}

/// The offset the strips over rows `a..b` agree on ([`track`]): at least [`PIECE`] at that one offset, none at another,
/// and no fewer than those that matched nowhere.
fn pooled(strips: &[Strip], a: i64, b: i64) -> Option<i32> {
    let over: Vec<&Strip> = strips
        .iter()
        .filter(|s| s.top < b && s.top + s.rows > a)
        .collect();
    let mut offsets = over.iter().filter_map(|s| s.dy);
    let d = offsets.next()?;
    let matched = over.iter().filter(|s| s.dy.is_some()).count();
    let nowhere = over.iter().filter(|s| s.searched).count();
    (offsets.all(|o| o == d) && matched >= PIECE && matched >= nowhere).then_some(d)
}

/// The samples of bubble rows `a..b` off the background, on every `every`th sample column ([`whole`]).
fn glyphs_of(
    current: &Rows,
    ground: &Ground,
    (a, b): (i64, i64),
    every: usize,
    flat: i16,
) -> Vec<Sample> {
    (a..b)
        .flat_map(|y| (0..current.columns).step_by(every).map(move |k| (k, y)))
        .filter_map(|(k, y)| {
            let l = current.peek(k, y);
            (l >= 0 && (l - ground.background).abs() > flat).then_some((k, y, l))
        })
        .collect()
}

/// A bubble's samples ([`glyphs_of`]) as the page reads them at every offset ([`whole`]): by row, as the page's row before
/// the offset and the page columns they read, a sample whose column is off the page left out. Every offset reads them row
/// by row ([`Trusted::at`], unrolled).
struct Landing<'a> {
    trusted: &'a Trusted<'a>,
    /// Page column and luma of each sample.
    columns: Vec<(usize, i16)>,
    /// Per row of samples: the page row at no offset, and its samples' range in `columns`.
    lines: Vec<(i64, usize, usize)>,
}

impl<'a> Landing<'a> {
    fn new(current: &Rows, glyphs: &[Sample], pose: (i64, i64), trusted: &'a Trusted<'a>) -> Self {
        let x0 = current.x0 + current.phase;
        let mut columns: Vec<(usize, i16)> = Vec::with_capacity(glyphs.len());
        let mut lines: Vec<(i64, usize, usize)> = Vec::new();
        for &(k, y, l) in glyphs {
            let lx = x0 + 2 * k as i64 + pose.0 - trusted.x0;
            if lx < 0 || lx >= trusted.width as i64 {
                continue;
            }
            let ly = y + pose.1 - trusted.y0;
            match lines.last_mut() {
                Some(line) if line.0 == ly => line.2 += 1,
                _ => lines.push((ly, columns.len(), columns.len() + 1)),
            }
            columns.push((lx as usize, l));
        }
        Landing {
            trusted,
            columns,
            lines,
        }
    }

    /// Mean whole and held cost over the samples that land on pixels the page has `d` rows lower, at [`MIN_SAMPLES`] of
    /// them or more.
    fn cost(&self, d: i32) -> Option<(f64, f64)> {
        let (width, height) = (self.trusted.width, self.trusted.height as i64);
        let (mut sum, mut held, mut n) = (0u64, 0u64, 0usize);
        for &(ly, from, to) in &self.lines {
            let ly = ly + d as i64;
            if ly < 0 || ly >= height {
                continue;
            }
            let row = &self.trusted.luma[ly as usize * width..(ly as usize + 1) * width];
            for &(lx, l) in &self.columns[from..to] {
                let t = row[lx];
                if t >= 0 {
                    let diff = (l - t).unsigned_abs();
                    sum += diff as u64;
                    held += diff.min(OUTLIER) as u64;
                    n += 1;
                }
            }
        }
        (n >= MIN_SAMPLES).then(|| (sum as f64 / n as f64, held as f64 / n as f64))
    }
}

/// The offset at which bubble rows `a..b` match the page whole, on their pixels off the background (on every `every`th
/// sample column) that land on pixels the page has ([`track`]): the best within `range` rows of `centres`, matched,
/// clear of a rival ([`clear`]) and refined, as [`strip_at`] does; none with fewer than [`MIN_SAMPLES`] such pixels. A
/// bubble scrolling in shows the page a few more of its rows every frame, and the frame that showed the first few put
/// them where it did: the frames after match on what they share with it, however little of the bubble that is.
#[allow(clippy::too_many_arguments)]
fn whole(
    current: &Rows,
    ground: &Ground,
    (a, b): (i64, i64),
    every: usize,
    pose: (i64, i64),
    trusted: &Trusted,
    centres: &[i32],
    range: i32,
    noise: f64,
) -> Option<i32> {
    let flat = (2.0 * noise).round() as i16 + 2;
    let floor = 1.0 + noise / 4.0;
    let glyphs = glyphs_of(current, ground, (a, b), every, flat);
    if glyphs.len() < MIN_SAMPLES || !changes_down(current, &glyphs, b, flat) {
        return None;
    }
    let on = Landing::new(current, &glyphs, pose, trusted);
    let landed = |d: i32| on.cost(d);
    // Every offset's cost, in parallel chunks of offsets, each writing its own slots.
    let offsets = around(centres, range);
    let mut slots: Vec<Option<(f64, f64)>> = vec![None; offsets.len()];
    let chunks = crate::kernels::pool::chunks_for(offsets.len(), 8);
    let out = crate::kernels::pool::SyncPtr(slots.as_mut_ptr());
    crate::kernels::pool::par_for(chunks, |c| {
        let (a, b) = (
            crate::kernels::pool::split(offsets.len(), chunks, c),
            crate::kernels::pool::split(offsets.len(), chunks, c + 1),
        );
        for (k, &d) in offsets.iter().enumerate().take(b).skip(a) {
            // SAFETY: chunks own disjoint ranges of `slots`, which outlives `par_for`.
            unsafe { *out.get().add(k) = landed(d) };
        }
    });
    let costs: Vec<(i32, f64, f64)> = offsets
        .iter()
        .zip(&slots)
        .filter_map(|(&d, cost)| cost.map(|(c, h)| (d, c, h)))
        .collect();
    let &(best, at, held) = costs
        .iter()
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.abs().cmp(&b.0.abs())))?;
    if !matched(held, noise) || !clear(&costs, best, at, floor) {
        return None;
    }
    (best - SEPARATE..=best + SEPARATE)
        .filter_map(|d| landed(d).map(|c| (d, c)))
        .min_by(|a, b| a.1 .0.total_cmp(&b.1 .0).then(a.0.abs().cmp(&b.0.abs())))
        .filter(|&(_, (_, held))| matched(held, noise))
        .map(|(d, _)| d)
}

/// The offset of a bubble centred on screen row `y` that did not match, from those that did (`known`: centre, offset,
/// matched where a rest showed the page) in a region `height` rows high ([`track`]); none when none did.
fn place(known: &[(f64, i32, bool)], y: f64, height: f64) -> Option<i32> {
    let &(at, d, _) = known
        .iter()
        .min_by(|a, b| (a.0 - y).abs().total_cmp(&(b.0 - y).abs()))?;
    let rested: Vec<(f64, f64)> = known
        .iter()
        .filter(|k| k.2 && (k.0 - y).abs() <= height / 2.0)
        .map(|k| (k.0, k.1 as f64))
        .collect();
    let (lo, hi) = rested.iter().fold((f64::MAX, f64::MIN), |(lo, hi), k| {
        (lo.min(k.0), hi.max(k.0))
    });
    if rested.len() < 2 || hi - lo < height / 8.0 {
        return Some(d);
    }
    let n = rested.len() as f64;
    let (mx, my) = (
        rested.iter().map(|k| k.0).sum::<f64>() / n,
        rested.iter().map(|k| k.1).sum::<f64>() / n,
    );
    let sxx: f64 = rested.iter().map(|k| (k.0 - mx) * (k.0 - mx)).sum();
    let sxy: f64 = rested.iter().map(|k| (k.0 - mx) * (k.1 - my)).sum();
    Some((d as f64 + sxy / sxx * (y - at)).round() as i32)
}

/// The pieces of a tracked frame: each run of bubbles [`track`] placed at one offset off the pose, with the rows
/// between them and what hangs from them. A bubble moves with the one beside it at its offset, the rows between them
/// too, so it leaves no rows on that side: a row of faint text cut into fragments, each right above the next with no
/// row of background between, otherwise had no piece and stayed where the frame showed it while the bubbles around it
/// moved 94 rows (im_1130_b frame 43). A run with nothing to leave on the side it leaves ([`Ground::piece`]) moves
/// bubble by bubble, each as far as it can: refused whole, it took a timestamp with background below it along (bc_ip4).
pub fn pieces_of(shown: &Shown, placed: &[Placed]) -> Vec<Piece> {
    pieces_on(&Ground::new(shown), placed)
}

/// [`pieces_of`] on the frame's `ground`.
fn pieces_on(ground: &Ground, placed: &[Placed]) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < placed.len() {
        let j = (i..placed.len())
            .find(|&j| placed[j].dy != placed[i].dy)
            .unwrap_or(placed.len());
        let (top, end, dy) = (
            placed[i].top,
            placed[j - 1].top + placed[j - 1].rows,
            placed[i].dy,
        );
        if dy != 0 {
            match ground.piece(top, end, dy) {
                Some(piece) => out.push(piece),
                None => out.extend(
                    placed[i..j]
                        .iter()
                        .filter_map(|p| ground.piece(p.top, p.top + p.rows, dy)),
                ),
            }
        }
        i = j;
    }
    out
}

/// One offset for a tracked frame at rest, whose bubbles are where the page rests whatever the page made of them before
/// ([`Page::rest`]): the median offset of the bubbles that matched where a rest showed the page; else of the bubble cut
/// by the region's edge that matched where the page goes on past that edge (the frames before showed the rest of it,
/// and the rest must keep it whole: test-results/quality-1127/1130/tracking/, carry's cell 15), at the bottom of the
/// cost's valley its offset lies in ([`floor_of`]); else the median of those that matched. None when none matched.
pub fn rest_offset(shown: &Shown, page: &Page, pose: (i64, i64), placed: &[Placed]) -> Option<i32> {
    let median = |mut v: Vec<i32>| {
        v.sort_unstable();
        (!v.is_empty()).then(|| v[v.len() / 2])
    };
    let of = |found: Found| -> Vec<i32> {
        placed
            .iter()
            .filter(|p| p.found == found)
            .map(|p| p.dy)
            .collect()
    };
    if let Some(d) = median(of(Found::Rest)) {
        return Some(d);
    }
    let (_, y0, _, y1) = bounds(shown);
    let cut = placed.iter().filter(|p| p.found == Found::Page).find(|p| {
        let beyond = |y: i64| page.state(y + pose.1 + p.dy as i64) > 0;
        p.top == y0 && beyond(y0 - 1) || p.top + p.rows == y1 && beyond(y1)
    });
    cut.map(|p| floor_of(shown, page, pose, p))
        .or_else(|| median(of(Found::Page)))
}

/// The offset at the bottom of the valley of `p`'s whole cost ([`whole`], on every sample column) that its offset lies
/// in: from it, a row at a time to the neighbour that costs less, while one does, within the search. A bubble's strips
/// keep the offset the frame before gave them while they match there within the noise, and blurred text costs little
/// more a few rows off: im_1130_b's last rest moved by the bubble its top edge cut, 3–4 rows off where the page has it,
/// and the line the edge cut lost 3 rows. A line of text away is another valley.
fn floor_of(shown: &Shown, page: &Page, pose: (i64, i64), p: &Placed) -> i32 {
    let pair = alone(shown);
    let current = Rows::new(&pair, shown.rgba, shown.occlusions, 0);
    let ground = Ground::new(shown);
    let flat = (2.0 * shown.noise).round() as i16 + 2;
    let trusted = page.trusted();
    let glyphs = glyphs_of(&current, &ground, (p.top, p.top + p.rows), 1, flat);
    let on = Landing::new(&current, &glyphs, pose, &trusted);
    let range = search_rows(shown.region.height);
    let cost = |d: i32| on.cost(d).map(|(c, _)| c);
    let (mut d, Some(mut at)) = (p.dy, cost(p.dy)) else {
        return p.dy;
    };
    loop {
        let next = [d - 1, d + 1]
            .into_iter()
            .filter(|e| (e - p.dy).abs() <= range)
            .filter_map(|e| cost(e).map(|c| (e, c)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match next {
            Some((e, c)) if c < at => (d, at) = (e, c),
            _ => return d,
        }
    }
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
pub(crate) mod tests;
