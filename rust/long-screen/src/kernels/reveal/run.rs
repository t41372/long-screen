//! One reveal run: the four frame-major passes over every moving layer and canvas, driven one decoded frame at
//! a time by the adapter.
//!
//! Statistics passes (1 and 3) compare every distinct pose against a reference: the compositor's canvas as cell
//! means (pass 1), then the consensus (pass 3). Selection passes (2 and 4) track overlays on every frame but
//! vote once per run of identical poses, with the run's last frame: a page at rest shows its settled state
//! (a scrollbar has faded, a hover has passed). A pixel inside an overlay's zone that was still changing between
//! the run's last two frames votes below clean.

use super::blocks::{
    self, BlockWrite, Consensus, Deferred, Grid, Output, CONSENSUS_BLOCK_BYTES, FALLBACK_BYTES,
    OUTPUT_BLOCK_BYTES,
};
use super::controls::{self, ControlTracks};
use super::locate::{self, Cells, TierMap};
use super::model::{self, LayerModel};
use super::rest::RestCells;
use super::stats::Acc;
use super::stats::{CellMap, LayerStats};
use super::{
    tolerance, CanvasView, Footprint, Frame, BLOCK, CELL, TIER_FRINGE, TIER_OPAQUE, TIER_VEIL,
};
use crate::kernels::lag::{self, Piece};
use crate::kernels::overscroll::{self, Edges, Pose};
use std::borrow::Cow;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Learn,
    Agree,
    Relearn,
    Write,
}

/// One moving-layer placement of a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub layer: usize,
    pub canvas: usize,
    pub x: i64,
    pub y: i64,
    pub occlusions: Vec<(i64, i64, i64, i64)>,
    /// The region's rows were out of their places when the frame was placed (a chat springing behind the finger,
    /// `kernels::lag::Springs`). Its view says nothing about what is over the page, so the statistics leave it out, and a
    /// change of it ends a run of identical poses.
    pub deformed: bool,
    /// Set by [`Reveal::rest_canvases`]: the decision is at rest ([`Decision::at_rest`]), not deformed, and comes before
    /// the first deformed decision on its canvas. Where such decisions showed the page, every later decision on the canvas is no cleaner than a veiled
    /// view: a frame placed after the rows were out of their places has a pose chained through steps no translation
    /// explained, and resting again does not undo that (im_1130_a frame 253 rests 3 rows from where the opening rest
    /// puts the same bubbles). Elsewhere, a decision with its rows in place still outranks a deformed one.
    pub reference: bool,
    /// Set by [`Reveal::rest_canvases`]: the decision is deformed or comes after the first deformed decision on its
    /// canvas. Its pose is chained through steps no translation explained, so where it disagrees with the canvas, it
    /// says the pose drifted, not that something is over the page: the statistics leave it out (im_1130_b: the thread
    /// rested at its end only after it had sprung, a canvas painted from frames placed through the spring disagreed
    /// with that rest, the statistics learned an object there, and the text came out doubled).
    pub sprung: bool,
    /// On a deformed decision: the last frame before it that showed the layer's rows at rest in their places
    /// (`kernels::lag::Springs::last_rest`). [`Reveal::rest_canvases`] counts the layer's decisions after that
    /// frame as deformed: the spring was under way before it was seen.
    pub last_rest: Option<u32>,
    /// On a deformed decision: runs of the frame's screen rows that show the page `dy` rows beyond the pose, put back
    /// where the frames at rest showed it (`kernels::lag::pieces_of`). The frame votes once, as it shows the page with
    /// them put back (`kernels::lag::source_rows`), and its block copies take each row from where the frame shows it.
    pub pieces: Vec<Piece>,
    /// Set by [`Reveal::rest_canvases`]: the frame before or after it repeats its pose on the same canvas, its rows in
    /// place or out of them alike. Only such a frame shows the page at rest: rows moving together may keep the
    /// distances a spring pulled them to without a strip showing it (im_1130_b frames 96–112, bouncing back from the
    /// end of the thread).
    pub at_rest: bool,
}

impl Decision {
    /// What a run of identical views shares: the canvas, the pose, and whether the rows were in their places.
    fn run_key(&self) -> (usize, i64, i64, bool) {
        (self.canvas, self.x, self.y, self.deformed)
    }
}

/// Which decisions the passes use, given every decoded frame's decisions in order, each with whether it is blind
/// (too little texture to track: the solve held the layer's pose and the compositor painted nothing from it). A
/// tracked decision always counts. A blind one counts only for a layer whose tracked decisions all sit at one pose,
/// and only at that pose, where the held pose is certainly right. In b, the floating-button corner is tracked only
/// while the cursor crosses it; without its blind frames, its one pose run ended with the last frame the cursor was
/// in, and that frame's vote burned the cursor into the print.
pub fn admitted(plans: &[Vec<(Decision, bool)>]) -> Vec<Vec<bool>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Still {
        Unseen,
        At(usize, i64, i64),
        Moved,
    }
    let layers = plans
        .iter()
        .flatten()
        .map(|(d, _)| d.layer + 1)
        .max()
        .unwrap_or(0);
    let mut still = vec![Still::Unseen; layers];
    for (d, _) in plans.iter().flatten().filter(|(_, blind)| !blind) {
        let at = Still::At(d.canvas, d.x, d.y);
        let s = &mut still[d.layer];
        *s = if *s == Still::Unseen || *s == at {
            at
        } else {
            Still::Moved
        };
    }
    plans
        .iter()
        .map(|ds| {
            ds.iter()
                .map(|(d, blind)| !blind || still[d.layer] == Still::At(d.canvas, d.x, d.y))
                .collect()
        })
        .collect()
}

pub struct Layer {
    controls: Option<ControlTracks>,
    pub x: i64,
    pub y: i64,
    pub width: usize,
    pub height: usize,
    /// Atlas label code of the layer (0 = the whole rectangle is owned).
    pub code: u8,
    /// The layer's label mask over its rectangle, built from the first frame's label plane.
    labels: Option<Vec<u8>>,
    stats: Option<LayerStats>,
    pub model: Option<LayerModel>,
    zone: Vec<bool>,
    /// Pose of the last distinct observation (statistics passes).
    last: Option<(usize, i64, i64, bool)>,
    /// The run the selection passes have not voted yet: its last frame, decision and length.
    pending: Option<(u32, Decision, u32)>,
    /// The write pass's first frame of the pending run, when the run rests at a page edge (`blocks::Rest`).
    first: Option<Vec<u8>>,
}

impl Layer {
    /// The layer's label mask over its rectangle: pixels whose atlas label is `code` (all of them when `labels` is
    /// absent or `code` is 0). `labels` is the frame-sized label plane.
    fn label_mask(
        &self,
        labels: Option<&[u8]>,
        frame_width: usize,
        frame_height: usize,
    ) -> Vec<u8> {
        let mut m = vec![0u8; self.width * self.height];
        for ly in 0..self.height {
            let sy = self.y + ly as i64;
            if sy < 0 || sy >= frame_height as i64 {
                continue;
            }
            for lx in 0..self.width {
                let sx = self.x + lx as i64;
                if sx < 0 || sx >= frame_width as i64 {
                    continue;
                }
                m[ly * self.width + lx] = match labels {
                    Some(l) if self.code != 0 => {
                        (l[sy as usize * frame_width + sx as usize] == self.code) as u8
                    }
                    _ => 1,
                };
            }
        }
        m
    }
}

pub struct Canvas {
    pub x: i64,
    pub y: i64,
    pub width: usize,
    pub height: usize,
    pub main: CellMap,
    pub consensus: Option<Consensus>,
    pub output: Option<Output>,
    /// For a canvas some deformed decision placed: the world cells its reference decisions showed
    /// ([`Decision::reference`]).
    pub rest: Option<RestCells>,
    /// Beside [`Canvas::rest`]: the world cells any decision at rest with its rows in place showed.
    pub settled: Option<RestCells>,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Summary {
    pub objects: usize,
    pub components: usize,
    pub coherent: usize,
    pub component_blocks: usize,
    pub provisional: usize,
    pub fallback: usize,
}

pub struct Reveal {
    pub width: usize,
    pub height: usize,
    pub tau: i32,
    pub pass: Pass,
    pub layers: Vec<Layer>,
    pub canvases: Vec<Canvas>,
    /// Block copies the adapter owes the output since it last drained them.
    pub writes: Vec<BlockWrite>,
    /// Each placed (canvas, layer)'s page edges, read from its poses as render reads them ([`Reveal::page_edges`]).
    edges: HashMap<(usize, usize), Edges>,
}

/// This frame's footprint mask of a decision's layer: the layer's label mask, copied only when the frame occludes
/// part of it.
fn layer_mask<'a>(l: &'a Layer, d: &Decision) -> std::borrow::Cow<'a, [u8]> {
    let base = l.labels.as_deref().unwrap_or(&[]);
    if d.occlusions.is_empty() {
        std::borrow::Cow::Borrowed(base)
    } else {
        std::borrow::Cow::Owned(Footprint::occlude(
            base,
            l.x,
            l.y,
            l.width,
            l.height,
            &d.occlusions,
        ))
    }
}

/// A block copy voted from a frame shown with its pieces put back, as a copy from the frame itself: `rows[y - y0]` is
/// the frame's row that shown row `y` comes from (`kernels::lag::source_rows`; -1: none), rows outside it their own.
/// Each row of the block is read from where the frame shows it (`BlockWrite::shift`); rows not shown are not copied.
fn remap(write: BlockWrite, rows: &[i64], y0: i64) -> BlockWrite {
    let source = |y: i64| {
        (y >= y0)
            .then(|| rows.get((y - y0) as usize).copied())
            .flatten()
            .unwrap_or(y)
    };
    let (mut shift, mut mask) = ([0i16; BLOCK], write.rows.unwrap_or([u16::MAX; BLOCK]));
    for r in 0..BLOCK {
        let y = write.sy + r as i64;
        match source(y) {
            from if from < 0 => mask[r] = 0,
            from => shift[r] = (from - y) as i16,
        }
    }
    let rows = (write.rows.is_some() || mask != [u16::MAX; BLOCK]).then_some(mask);
    match shift {
        _ if shift.iter().all(|&d| d == shift[0]) => BlockWrite {
            sy: write.sy + shift[0] as i64,
            rows,
            ..write
        },
        _ => BlockWrite {
            rows,
            shift: Some(shift),
            ..write
        },
    }
}

fn footprint<'a>(l: &Layer, mask: &'a [u8]) -> Footprint<'a> {
    Footprint {
        x: l.x,
        y: l.y,
        width: l.width,
        height: l.height,
        mask,
    }
}

/// Core memory the reveal holds for a canvas of `width × height`: its reference cells, the agree pass's consensus, and
/// the write pass's per-block output with a held view for every block. The write pass's per-pixel fallback state comes
/// on top ([`Reveal::fallback_bytes`], known once the agree pass has run). A world-aligned grid can reach one more cell
/// and block past each edge than the size alone gives.
pub fn canvas_bytes(width: usize, height: usize) -> usize {
    let cells = (width / CELL + 2) * (height / CELL + 2);
    let blocks = (width / BLOCK + 2) * (height / BLOCK + 2);
    cells * std::mem::size_of::<[u8; 4]>()
        + blocks * (CONSENSUS_BLOCK_BYTES + OUTPUT_BLOCK_BYTES)
        + 2 * RestCells::bytes(width, height)
}

/// Core memory the reveal holds for a layer of `width × height`: its label mask and cell statistics, with room for the
/// per-cell sums its model is built from.
pub fn layer_bytes(width: usize, height: usize) -> usize {
    let cells = width.div_ceil(CELL) * height.div_ceil(CELL);
    let blocks = (width / BLOCK + 2) * (height / BLOCK + 2);
    // A complete component's temporary signature fits one observed viewport, even on a large canvas.
    width * height
        + cells * (std::mem::size_of::<Acc>() + 8 * std::mem::size_of::<u64>())
        + blocks * blocks::CELLS * std::mem::size_of::<[u8; 3]>()
        + controls::memory_bound(cells)
}

impl Reveal {
    pub fn new(width: usize, height: usize, noise: f64) -> Self {
        Self {
            width,
            height,
            tau: tolerance(noise),
            pass: Pass::Learn,
            layers: Vec::new(),
            canvases: Vec::new(),
            writes: Vec::new(),
            edges: HashMap::new(),
        }
    }

    /// Reads each placed (canvas, layer)'s page edges from its poses in frame order, `plans[i]` being frame `i`'s
    /// decisions, with [`overscroll::page_edges`] over the layer's rectangle, as render does for the compositor. A
    /// decision whose pose sits at an edge shows all of the page that side ever shows at rest.
    pub fn page_edges(&mut self, plans: &[Vec<Decision>]) {
        let mut tracks: HashMap<(usize, usize), Vec<Pose>> = HashMap::new();
        for (frame, ds) in plans.iter().enumerate() {
            for d in ds {
                tracks.entry((d.canvas, d.layer)).or_default().push(Pose {
                    frame: frame as u32,
                    x: d.x,
                    y: d.y,
                });
            }
        }
        self.edges = tracks
            .into_iter()
            .filter_map(|(key, track)| {
                let l = self.layers.get(key.1)?;
                let found = overscroll::page_edges(&track, l.width as i64, l.height as i64);
                (!found.is_empty()).then_some((key, found))
            })
            .collect();
    }

    /// Gives each canvas some deformed decision placed the maps of the page its reference decisions and its decisions
    /// with their rows in place show, filled by the first statistics pass, and marks the reference decisions and the
    /// decisions placed since the rows first left their places.
    pub fn rest_canvases(&mut self, plans: &mut [Vec<Decision>]) {
        // Per layer, the frames up to which the movement is already marked.
        let mut marked: HashMap<usize, usize> = HashMap::new();
        for k in 0..plans.len() {
            let starts: Vec<(usize, usize)> = plans[k]
                .iter()
                .filter(|d| d.deformed)
                .filter_map(|d| d.last_rest.map(|n| (d.layer, n as usize + 1)))
                .collect();
            for (layer, from) in starts {
                let from = from.max(marked.get(&layer).copied().unwrap_or(0));
                for plan in plans.iter_mut().take(k).skip(from) {
                    for d in plan.iter_mut().filter(|d| d.layer == layer) {
                        d.deformed = true;
                    }
                }
                marked.insert(layer, k);
            }
        }
        // Per layer, its last frame's (frame, decision).
        let mut last: HashMap<usize, (usize, usize)> = HashMap::new();
        for k in 0..plans.len() {
            for i in 0..plans[k].len() {
                let (layer, key) = (plans[k][i].layer, plans[k][i].run_key());
                if let Some(&(pk, pi)) = last.get(&layer) {
                    if pk + 1 == k && plans[pk][pi].run_key() == key {
                        plans[pk][pi].at_rest = true;
                        plans[k][i].at_rest = true;
                    }
                }
                last.insert(layer, (k, i));
            }
        }
        for d in plans.iter_mut().flatten() {
            let c = &mut self.canvases[d.canvas];
            if d.deformed && c.rest.is_none() {
                c.rest = Some(RestCells::covering(c.x, c.y, c.width, c.height));
                c.settled = Some(RestCells::covering(c.x, c.y, c.width, c.height));
            }
            d.reference = c.rest.is_none() && d.at_rest;
            d.sprung = c.rest.is_some();
        }
    }

    /// A frame of decision `d` as the page at rest shows it: within its layer, each of the decision's pieces' rows at
    /// their place and the rows a piece leaves the background beside it ([`lag::source_rows`]).
    fn at_rest<'a>(&self, d: &Decision, rgba: &'a [u8]) -> Cow<'a, [u8]> {
        if d.pieces.is_empty() {
            return Cow::Borrowed(rgba);
        }
        let layer = &self.layers[d.layer];
        let (y0, y1) = (layer.y, layer.y + layer.height as i64);
        let columns = (layer.x, layer.x + layer.width as i64);
        let rows = lag::source_rows(&d.pieces, y0, y1);
        Cow::Owned(lag::shifted(
            rgba,
            4,
            (self.width, self.height),
            columns,
            y0,
            &rows,
        ))
    }

    /// The sides ([`overscroll::SIDES`] order) at which a decision's pose rests at its page's edge.
    fn resting(&self, d: &Decision) -> [bool; 4] {
        self.edges
            .get(&(d.canvas, d.layer))
            .map_or([false; 4], |e| {
                [
                    e.top == Some(d.y),
                    e.bottom == Some(d.y),
                    e.left == Some(d.x),
                    e.right == Some(d.x),
                ]
            })
    }

    pub fn add_layer(&mut self, x: i64, y: i64, width: usize, height: usize, code: u8) -> usize {
        self.layers.push(Layer {
            controls: Some(ControlTracks::new(
                width.div_ceil(CELL) * height.div_ceil(CELL),
            )),
            x,
            y,
            width,
            height,
            code,
            labels: None,
            stats: None,
            model: None,
            zone: Vec::new(),
            last: None,
            pending: None,
            first: None,
        });
        self.layers.len() - 1
    }

    pub fn add_canvas(&mut self, x: i64, y: i64, width: usize, height: usize) -> usize {
        self.canvases.push(Canvas {
            x,
            y,
            width,
            height,
            main: CellMap::covering(x, y, width, height),
            consensus: None,
            output: None,
            rest: None,
            settled: None,
        });
        self.canvases.len() - 1
    }

    /// What the write pass's per-pixel fallback state will take at most, once the agree pass has built every canvas's
    /// consensus.
    pub fn fallback_bytes(&self) -> usize {
        self.canvases
            .iter()
            .filter_map(|c| c.consensus.as_ref())
            .map(|c| c.unseen_blocks() * FALLBACK_BYTES)
            .sum()
    }

    /// Adds part of the compositor's canvas (a tile) to its cell-mean reference.
    pub fn ingest(&mut self, canvas: usize, view: &CanvasView<'_>) {
        self.canvases[canvas].main.ingest(view);
    }

    /// Starts a pass, building what it needs from the previous one.
    pub fn begin(&mut self, pass: Pass) {
        match pass {
            Pass::Learn | Pass::Relearn => {
                for l in &mut self.layers {
                    l.stats = Some(LayerStats::new(l.x, l.y, l.width, l.height));
                    l.last = None;
                }
            }
            Pass::Agree | Pass::Write => {
                for l in &mut self.layers {
                    if let Some(s) = l.stats.take() {
                        let m = model::build(&s, self.tau);
                        l.zone = m.overlay_zone();
                        l.model = Some(m);
                    }
                    l.pending = None;
                }
                for c in &mut self.canvases {
                    if pass == Pass::Agree {
                        c.consensus =
                            Some(Consensus::new(Grid::covering(c.x, c.y, c.width, c.height)));
                    } else if let Some(cons) = &c.consensus {
                        c.output = Some(Output::new(cons, blocks::components(cons)));
                    }
                }
            }
        }
        self.pass = pass;
        self.writes.clear();
    }

    /// Fallback blocks of `canvas` (world block coordinates) whose compositor pixels the adapter must supply with
    /// [`Reveal::set_main`] before the write pass's first frame.
    pub fn fallback_blocks(&self, canvas: usize) -> Vec<(i64, i64)> {
        let c = &self.canvases[canvas];
        let (Some(cons), Some(out)) = (&c.consensus, &c.output) else {
            return Vec::new();
        };
        out.fallback_blocks()
            .into_iter()
            .map(|b| {
                (
                    cons.grid.gx + (b % cons.grid.bw) as i64,
                    cons.grid.gy + (b / cons.grid.bw) as i64,
                )
            })
            .collect()
    }

    pub fn set_main(&mut self, canvas: usize, gx: i64, gy: i64, rgba: &[u8]) {
        let c = &mut self.canvases[canvas];
        let (Some(cons), Some(out)) = (&c.consensus, &mut c.output) else {
            return;
        };
        let (bx, by) = (gx - cons.grid.gx, gy - cons.grid.gy);
        if bx >= 0 && by >= 0 && (bx as usize) < cons.grid.bw && (by as usize) < cons.grid.bh {
            out.set_main(by as usize * cons.grid.bw + bx as usize, rgba);
        }
    }

    /// Which frames this pass reads pixels of, given every decoded frame's decisions in order (`plans[i]` belongs
    /// to frame `i`): in the statistics passes a frame that shows some layer at a pose it was not just shown at;
    /// in the selection passes the last frame of every run of identical poses, and the frame before it when the
    /// run is longer (the settle check compares the two). Mirrors [`Reveal::frame`], so a frame left out here is
    /// one it never reads.
    pub fn wanted(&self, plans: &[Vec<Decision>]) -> Vec<bool> {
        let n = plans.len();
        let mut want = vec![false; n];
        let key = Decision::run_key;
        match self.pass {
            Pass::Learn | Pass::Relearn => {
                let mut last = vec![None; self.layers.len()];
                for (i, ds) in plans.iter().enumerate() {
                    for d in ds.iter().filter(|d| !d.deformed) {
                        if last[d.layer] != Some(key(d)) {
                            last[d.layer] = Some(key(d));
                            want[i] = true;
                        }
                    }
                }
            }
            Pass::Agree | Pass::Write => {
                let mut run = vec![0u32; self.layers.len()];
                let mut prev: Vec<Option<(usize, i64, i64, bool)>> = vec![None; self.layers.len()];
                for (i, ds) in plans.iter().enumerate() {
                    let mut seen = vec![None; self.layers.len()];
                    for d in ds {
                        seen[d.layer] = Some(key(d));
                    }
                    for (l, k) in seen.iter().enumerate() {
                        run[l] = match k {
                            Some(k) if prev[l] == Some(*k) => run[l] + 1,
                            Some(_) => 1,
                            None => 0,
                        };
                        let Some(k) = k else { continue };
                        let continues = plans
                            .get(i + 1)
                            .is_some_and(|next| next.iter().any(|d| d.layer == l && key(d) == *k));
                        if !continues {
                            want[i] = true;
                            if run[l] >= 2 {
                                want[i - 1] = true;
                            }
                        }
                        // The first frame of a run resting at a page edge, which the context veto compares with.
                        if self.pass == Pass::Write
                            && run[l] == 1
                            && ds
                                .iter()
                                .find(|d| d.layer == l)
                                .is_some_and(|d| self.resting(d).contains(&true))
                        {
                            want[i] = true;
                        }
                    }
                    prev = seen;
                }
            }
        }
        want
    }

    /// Builds every layer's label mask from the first frame's label plane.
    fn ensure_labels(&mut self, labels: Option<&[u8]>) {
        let (w, h) = (self.width, self.height);
        for l in &mut self.layers {
            if l.labels.is_none() {
                l.labels = Some(l.label_mask(labels, w, h));
            }
        }
    }

    /// One decoded frame. `prev`/`prev2` are the two frames before it (absent at the start); `labels` is the
    /// atlas label plane.
    pub fn frame(
        &mut self,
        index: u32,
        current: Option<&[u8]>,
        prev: Option<&[u8]>,
        prev2: Option<&[u8]>,
        labels: Option<&[u8]>,
        decisions: &[Decision],
    ) {
        self.ensure_labels(labels);
        match self.pass {
            Pass::Learn | Pass::Relearn => {
                // A frame [`Reveal::wanted`] leaves out shows every layer where it was just shown.
                let Some(current) = current else { return };
                let cur = Frame {
                    rgba: current,
                    width: self.width,
                    height: self.height,
                };
                // A frame whose rows were out of their places disagrees with the canvas wherever they were, which says
                // nothing about what is over the page.
                for d in decisions.iter().filter(|d| !d.deformed) {
                    let key = d.run_key();
                    if self.layers[d.layer].last == Some(key) {
                        continue;
                    }
                    self.layers[d.layer].last = Some(key);
                    // Split borrow: stats live on the layer, the reference on the canvas.
                    let mut stats = self.layers[d.layer].stats.take().unwrap();
                    let layer = &self.layers[d.layer];
                    let mask = layer_mask(layer, d);
                    let fp = footprint(layer, &mask);
                    let c = &self.canvases[d.canvas];
                    // Nor does a frame placed after they first were, wherever its pose drifted.
                    let learns = !d.sprung;
                    match (self.pass, &c.consensus) {
                        (Pass::Learn, _) => {
                            if learns {
                                stats.accumulate_cells(&cur, &fp, &c.main, (d.x, d.y), self.tau);
                            }
                            // Deformed decisions are not decoded in this pass.
                            let c = &mut self.canvases[d.canvas];
                            if let (true, Some(settled)) = (d.at_rest, c.settled.as_mut()) {
                                settled.mark(&fp, (d.x, d.y));
                            }
                            if let (true, Some(rest)) = (d.reference, c.rest.as_mut()) {
                                rest.mark(&fp, (d.x, d.y));
                            }
                        }
                        (_, Some(cons)) if learns => {
                            stats.accumulate_cells(&cur, &fp, cons, (d.x, d.y), self.tau);
                        }
                        _ => {}
                    }
                    drop(mask);
                    self.layers[d.layer].stats = Some(stats);
                }
            }
            Pass::Agree | Pass::Write => {
                // Overlays are located only in the frame a run votes with, when it ends.
                let mut fresh = Vec::with_capacity(decisions.len());
                for d in decisions {
                    let run = match &self.layers[d.layer].pending {
                        Some((pt, pd, len)) if *pt + 1 == index && pd.run_key() == d.run_key() => {
                            len + 1
                        }
                        _ => 1,
                    };
                    fresh.push((d.clone(), run));
                }
                // Runs that ended with the previous frame vote with it.
                for l in 0..self.layers.len() {
                    let Some((pt, pd, _)) = &self.layers[l].pending else {
                        continue;
                    };
                    let continues = decisions
                        .iter()
                        .any(|d| d.layer == l && *pt + 1 == index && d.run_key() == pd.run_key());
                    if continues {
                        continue;
                    }
                    let (pt, pd, len) = self.layers[l].pending.take().unwrap();
                    if let Some(p) = prev {
                        self.vote(pt, &pd, p, if len >= 2 { prev2 } else { None }, labels);
                    }
                }
                for (d, run) in fresh {
                    let l = d.layer;
                    if run == 1 {
                        // As its own pieces put it back: a run's frames can lag by different rows.
                        let keep = self.pass == Pass::Write && self.resting(&d).contains(&true);
                        let first = keep
                            .then(|| current.map(|rgba| self.at_rest(&d, rgba).into_owned()))
                            .flatten();
                        self.layers[l].first = first;
                    }
                    self.layers[l].pending = Some((index, d, run));
                }
            }
        }
    }

    /// Ends a selection pass: the runs still open vote with the last frame (`last`, and `before` the frame ahead
    /// of it).
    pub fn end(&mut self, last: Option<&[u8]>, before: Option<&[u8]>, labels: Option<&[u8]>) {
        let (true, Some(last)) = (matches!(self.pass, Pass::Agree | Pass::Write), last) else {
            return;
        };
        for l in 0..self.layers.len() {
            if let Some((pt, pd, len)) = self.layers[l].pending.take() {
                self.vote(pt, &pd, last, if len >= 2 { before } else { None }, labels);
            }
        }
    }

    fn vote(
        &mut self,
        index: u32,
        d: &Decision,
        rgba: &[u8],
        before: Option<&[u8]>,
        labels: Option<&[u8]>,
    ) {
        let (w, h, tau) = (self.width, self.height, self.tau);
        let frame = Frame {
            rgba,
            width: w,
            height: h,
        };
        // The run ends with this vote; only a run that stood still (`before`) has a first frame apart from this one.
        let first = self.layers[d.layer].first.take();
        let first = before.and(first.as_deref()).map(|rgba| Frame {
            rgba,
            width: w,
            height: h,
        });
        let Some(m) = self.layers[d.layer].model.as_mut() else {
            return;
        };
        let cells =
            (self.pass == Pass::Agree && controls::needs_cells(m)).then(|| Cells::bin(&frame, m));
        let mut tiers = match &cells {
            Some(cells) => locate::classify(cells, m, tau),
            None => locate::tiers(&frame, m, tau),
        };
        let mut tracks = self.layers[d.layer].controls.take().unwrap();
        let layer = &self.layers[d.layer];
        let m = layer.model.as_ref().unwrap();
        let mask = layer_mask(layer, d);
        let fp = footprint(layer, &mask);
        if let Some(cells) = &cells {
            tracks.observe(
                cells,
                m,
                &fp,
                tau,
                controls::View {
                    index,
                    canvas: d.canvas,
                    pose: (d.x, d.y),
                },
            );
        }
        if self.pass == Pass::Write {
            tracks.apply(index, m, &layer.zone, &mut tiers);
        }
        if let Some(b) = before {
            let noise = (self.tau / 4).max(2);
            for cy in 0..m.ch {
                for cx in 0..m.cw {
                    let i = cy * m.cw + cx;
                    if !layer.zone[i] || tiers[i] <= TIER_FRINGE {
                        continue;
                    }
                    let (sx, sy) = (m.x + (cx * CELL) as i64, m.y + (cy * CELL) as i64);
                    'cell: for dy in 0..CELL as i64 {
                        for dx in 0..CELL as i64 {
                            let (x, y) = (sx + dx, sy + dy);
                            if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                                continue;
                            }
                            let j = (y as usize * w + x as usize) * 4;
                            if (0..3).any(|c| (rgba[j + c] as i32 - b[j + c] as i32).abs() > noise)
                            {
                                tiers[i] = TIER_FRINGE;
                                break 'cell;
                            }
                        }
                    }
                }
            }
        }
        let _ = labels;
        let rest = self.resting(d);
        // A frame with pieces votes as the page at rest shows it: each piece's rows at their place, the rows it leaves
        // the background beside it (`lag::source_rows`). What says where a pixel was seen, the layer's mask and the
        // cells' tiers, moves with its row; a cell taking rows from two cells takes the lower tier.
        let (y0, y1) = (layer.y, layer.y + layer.height as i64);
        let source = (!d.pieces.is_empty()).then(|| lag::source_rows(&d.pieces, y0, y1));
        let shown = self.at_rest(d, rgba);
        let shown_before = before.map(|b| self.at_rest(d, b));
        let before = shown_before.as_deref();
        let frame = Frame {
            rgba: &shown,
            width: w,
            height: h,
        };
        let row_of = |y: i64| {
            source
                .as_ref()
                .and_then(|rows| (y >= y0).then(|| rows.get((y - y0) as usize)).flatten())
                .copied()
                .unwrap_or(y)
        };
        let mask = match &source {
            Some(_) if !mask.is_empty() => {
                let lw = layer.width;
                let mut moved = vec![0u8; mask.len()];
                for (r, row) in moved.chunks_mut(lw).enumerate() {
                    let from = row_of(y0 + r as i64) - y0;
                    if (0..layer.height as i64).contains(&from) {
                        let f = from as usize * lw;
                        row.copy_from_slice(&mask[f..f + lw]);
                    }
                }
                std::borrow::Cow::Owned(moved)
            }
            _ => mask,
        };
        if source.is_some() {
            let raw = tiers.clone();
            for cy in 0..m.ch {
                let cells: Vec<Option<usize>> = (0..CELL as i64)
                    .map(|k| {
                        let from =
                            (row_of(m.y + (cy * CELL) as i64 + k) - m.y).div_euclid(CELL as i64);
                        (0..m.ch as i64).contains(&from).then_some(from as usize)
                    })
                    .collect();
                for cx in 0..m.cw {
                    tiers[cy * m.cw + cx] = cells
                        .iter()
                        .map(|c| c.map_or(TIER_OPAQUE, |c| raw[c * m.cw + cx]))
                        .min()
                        .unwrap_or(TIER_OPAQUE);
                }
            }
        }
        {
            let pose = (d.x, d.y);
            let fp = footprint(layer, &mask);
            let (cy0, cy1) = (0, m.ch);
            // Where the page rested before the rows first left their places, later frames are no cleaner than a veiled
            // view of it; where it rested with its rows in place, neither are frames that moved or whose rows were not.
            let canvas = &self.canvases[d.canvas];
            let caps: Vec<&RestCells> = [
                canvas.rest.as_ref().filter(|_| !d.reference),
                canvas.settled.as_ref().filter(|_| d.deformed || !d.at_rest),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !caps.is_empty() {
                for cy in cy0..cy1 {
                    for cx in 0..m.cw {
                        let i = cy * m.cw + cx;
                        if tiers[i] <= TIER_VEIL {
                            continue;
                        }
                        let (wx, wy) = (
                            m.x + (cx * CELL) as i64 + pose.0,
                            m.y + (cy * CELL) as i64 + pose.1,
                        );
                        let c = CELL as i64;
                        if caps.iter().any(|rest| {
                            (0..c).any(|dy| (0..c).any(|dx| rest.seen(wx + dx, wy + dy)))
                        }) {
                            tiers[i] = TIER_VEIL;
                        }
                    }
                }
            }
            let tm = TierMap {
                x: m.x,
                y: m.y,
                cw: m.cw,
                ch: m.ch,
                tier: &tiers,
            };
            let c = &mut self.canvases[d.canvas];
            match self.pass {
                Pass::Agree => {
                    if let Some(cons) = c.consensus.as_mut() {
                        cons.observe(&frame, &fp, &tm, pose);
                    }
                }
                Pass::Write => {
                    if let (Some(cons), Some(out)) = (c.consensus.as_ref(), c.output.as_mut()) {
                        let start = self.writes.len();
                        let still_previous = before.map(|rgba| Frame {
                            rgba,
                            width: w,
                            height: h,
                        });
                        out.emit(
                            cons,
                            &frame,
                            still_previous.as_ref(),
                            &fp,
                            &tm,
                            pose,
                            tau,
                            index,
                            &c.main,
                            &mut self.writes,
                            blocks::Rest {
                                sides: rest,
                                first: first.as_ref(),
                            },
                        );
                        for w in &mut self.writes[start..] {
                            w.canvas = d.canvas as u32;
                        }
                        if let Some(rows) = &source {
                            let voted = self.writes.split_off(start);
                            self.writes
                                .extend(voted.into_iter().map(|w| remap(w, rows, y0)));
                        }
                    }
                }
                _ => {}
            }
        }
        drop(mask);
        self.layers[d.layer].controls = Some(tracks);
    }

    /// Drains the block copies owed since the last call. Each copies from the frame the vote used: the previous
    /// frame during [`Reveal::frame`], the last frame during [`Reveal::end`].
    pub fn take_writes(&mut self) -> Vec<BlockWrite> {
        std::mem::take(&mut self.writes)
    }

    /// The deferred blocks of a canvas, after the write pass.
    pub fn finish(&self, canvas: usize) -> Vec<Deferred> {
        let c = &self.canvases[canvas];
        match (&c.consensus, &c.output) {
            (Some(cons), Some(out)) => out.finish(cons, self.tau),
            _ => Vec::new(),
        }
    }

    /// The block grid of a canvas (origin and size in 16-pixel blocks) and where each block's pixels now come from
    /// ([`blocks::Output::sources`]), given what [`Reveal::finish`] returned for it.
    pub fn provenance(
        &self,
        canvas: usize,
        deferred: &[blocks::Deferred],
    ) -> Option<(i64, i64, usize, usize, Vec<i32>)> {
        let c = &self.canvases[canvas];
        let (cons, out) = (c.consensus.as_ref()?, c.output.as_ref()?);
        let g = cons.grid;
        Some((g.gx, g.gy, g.bw, g.bh, out.sources(cons, deferred)))
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary {
            objects: self
                .layers
                .iter()
                .filter_map(|l| l.model.as_ref())
                .map(|m| m.objects.len())
                .sum(),
            ..Default::default()
        };
        for c in &self.canvases {
            if let Some(out) = &c.output {
                s.components += out.components.len();
                for k in &out.kind {
                    match k {
                        blocks::Kind::Coherent | blocks::Kind::Edge => s.coherent += 1,
                        blocks::Kind::Component => s.component_blocks += 1,
                        blocks::Kind::Provisional => s.provisional += 1,
                        blocks::Kind::Fallback => s.fallback += 1,
                        blocks::Kind::None => {}
                    }
                }
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::{admitted, canvas_bytes, layer_bytes, remap, Decision, Pass, Reveal};
    use crate::kernels::lag::{self, Piece};
    use crate::kernels::overscroll::Edges;
    use crate::kernels::reveal::blocks::{BlockWrite, Kind};
    use crate::kernels::reveal::BLOCK;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    // Bytes this thread holds, for checking memory estimates against what the code really allocates. Per thread, so
    // tests running alongside do not count; every allocation in this test binary goes through it.
    thread_local! {
        static LIVE: Cell<isize> = const { Cell::new(0) };
    }
    struct Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let _ = LIVE.try_with(|l| l.set(l.get() + layout.size() as isize));
            System.alloc(layout)
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            let _ = LIVE.try_with(|l| l.set(l.get() + layout.size() as isize));
            System.alloc_zeroed(layout)
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            let _ = LIVE.try_with(|l| l.set(l.get() - layout.size() as isize));
            System.dealloc(ptr, layout)
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
            let _ = LIVE.try_with(|l| l.set(l.get() + new as isize - layout.size() as isize));
            System.realloc(ptr, layout, new)
        }
    }
    #[global_allocator]
    static ALLOCATOR: Counting = Counting;
    fn live() -> isize {
        LIVE.with(|l| l.get())
    }

    // Failure cases for the memory estimates the adapter checks before a reveal (a run with dozens of fragment
    // canvases needed 3 GB here and aborted the threaded core at its 2 GB ceiling): an estimate below what a
    // canvas or layer really holds through the passes, at any size or grid phase; a fallback estimate below the
    // write pass's fallback state when no block was ever seen clean (the most there can be).
    #[test]
    fn the_estimates_cover_what_the_reveal_holds() {
        for (x, y, w, h) in [(0, 0, 320, 240), (-7, 13, 3001, 2002), (5, -3, 17, 4099)] {
            let before = live();
            let mut r = Reveal::new(w, h, 10.0);
            r.add_layer(0, 0, w, h, 0);
            r.add_canvas(x, y, w, h);
            r.begin(Pass::Learn);
            r.begin(Pass::Agree);
            r.begin(Pass::Relearn);
            let fallback = r.fallback_bytes();
            r.begin(Pass::Write);
            let held = (live() - before) as usize;
            let estimate = canvas_bytes(w, h) + layer_bytes(w, h) + fallback;
            assert!(
                held <= estimate,
                "{w}x{h}: holds {held} bytes, estimated {estimate}"
            );
            // Nothing was observed, so every block falls back.
            assert!(fallback > 0, "{w}x{h}");
            drop(r);
        }
        // Not so far above real use that an ordinary recording would be refused: the reveal measured 5.7 bytes per
        // canvas pixel over the 87 fragment canvases of a 3K recording, fallback state included, before each block
        // kept its latest view as well (48 bytes a block, 0.19 a pixel).
        let per_pixel = canvas_bytes(3001, 2002) as f64 / (3001.0 * 2002.0);
        assert!(
            (4.0..7.5).contains(&per_pixel),
            "{per_pixel} bytes per canvas pixel"
        );
    }

    fn d(layer: usize, canvas: usize, x: i64, y: i64) -> Decision {
        Decision {
            layer,
            canvas,
            x,
            y,
            occlusions: Vec::new(),
            deformed: false,
            last_rest: None,
            pieces: Vec::new(),
            at_rest: false,
            reference: false,
            sprung: false,
        }
    }

    // im_1130_a frame 55, the flick's first moving frames: a frame after the rows were last seen at rest and before the
    // spring was seen is part of the movement. Failure cases: the frames since not treated as deformed; the last frame
    // at rest, or earlier ones, treated so; another layer's frames treated so; a deformed decision that does not know
    // when its rows were last at rest reaching back at all; the rest's run still voting with the pressed frame.
    #[test]
    fn frames_since_the_rows_were_last_at_rest_belong_to_the_movement() {
        let (w, h) = (32usize, 32usize);
        let mut r = Reveal::new(w, h, 10.0);
        r.add_layer(0, 0, w, h, 0);
        r.add_layer(0, 0, w, h, 0);
        r.add_canvas(0, 0, w, 400);
        r.add_canvas(0, 0, w, 400);
        let springing = |layer, y, last_rest| Decision {
            deformed: true,
            last_rest,
            ..d(layer, layer, 0, y)
        };
        // Layer 0 rests in frames 0–2, frame 2 is pressed, frame 3 moves without a spring seen, frames 4–5 spring.
        // Layer 1 springs in frame 4 without a frame seen at rest before it.
        let mut plans = vec![
            vec![d(0, 0, 0, 0), d(1, 1, 0, 0)],
            vec![d(0, 0, 0, 0), d(1, 1, 0, 0)],
            vec![d(0, 0, 0, 0), d(1, 1, 0, 0)],
            vec![d(0, 0, 0, 12), d(1, 1, 0, 16)],
            vec![springing(0, 30, Some(1)), springing(1, 30, None)],
            vec![springing(0, 50, Some(1)), d(1, 1, 0, 50)],
        ];
        r.rest_canvases(&mut plans);
        let deformed = |layer: usize| plans.iter().map(|p| p[layer].deformed).collect::<Vec<_>>();
        assert_eq!(deformed(0), [false, false, true, true, true, true]);
        assert_eq!(deformed(1), [false, false, false, false, true, false]);
        let reference = |layer: usize| plans.iter().map(|p| p[layer].reference).collect::<Vec<_>>();
        assert_eq!(reference(0), [true, true, false, false, false, false]);
        // Layer 1's frame 3 moved: it shows no rest, so it is no reference either.
        assert_eq!(reference(1), [true, true, true, false, false, false]);
        let at_rest = |layer: usize| plans.iter().map(|p| p[layer].at_rest).collect::<Vec<_>>();
        assert_eq!(at_rest(0), [true, true, false, false, false, false]);
        assert_eq!(at_rest(1), [true, true, true, false, false, false]);
        // Layer 0's rest votes with frame 1, not with the pressed frame 2 (layer 1's rest votes with frame 2).
        r.begin(Pass::Agree);
        let wanted = r.wanted(&plans);
        assert!(wanted[1] && wanted[2], "{wanted:?}");
    }

    // im_1130_a: the solve held the opening pose through frame 55, whose rows already moved apart. A run of one pose
    // votes with its last frame, so the rest's vote went to frame 55 and no frame with the rows in place voted.
    #[test]
    fn a_frame_whose_rows_left_their_places_ends_the_run_of_its_pose() {
        let mut r = Reveal::new(64, 64, 10.0);
        r.add_layer(0, 0, 64, 64, 0);
        r.add_canvas(0, 0, 64, 64);
        r.begin(Pass::Learn);
        let rest = d(0, 0, 0, 0);
        let springing = |y| Decision {
            deformed: true,
            ..d(0, 0, 0, y)
        };
        let plans = [
            rest.clone(),
            rest.clone(),
            rest.clone(),
            rest,
            springing(0),
            springing(29),
        ]
        .map(|d| vec![d]);
        // The statistics read no frame whose rows were out of their places.
        assert_eq!(r.wanted(&plans), [true, false, false, false, false, false]);
        r.begin(Pass::Agree);
        // The rest votes with frame 3, checked against frame 2; each springing frame votes on its own.
        assert_eq!(r.wanted(&plans), [false, false, true, true, true, true]);
    }

    // The page the frames before the first deformed one showed is the reference; a later rest marks only the settled
    // map, and deformed frames mark neither.
    #[test]
    fn only_frames_before_the_rows_first_left_their_places_mark_the_page() {
        let (w, h) = (32usize, 32usize);
        let mut r = Reveal::new(w, h, 10.0);
        r.add_layer(0, 0, w, h, 0);
        r.add_canvas(0, 0, w, 400);
        let springing = |y| Decision {
            deformed: true,
            ..d(0, 0, 0, y)
        };
        // Rests at 0 and 40, a springing frame at 80, a rest at 200, a frame moving through 300.
        let mut plans = vec![
            vec![d(0, 0, 0, 0)],
            vec![d(0, 0, 0, 0)],
            vec![d(0, 0, 0, 40)],
            vec![d(0, 0, 0, 40)],
            vec![springing(80)],
            vec![d(0, 0, 0, 200)],
            vec![d(0, 0, 0, 200)],
            vec![d(0, 0, 0, 300)],
        ];
        r.rest_canvases(&mut plans);
        assert_eq!(
            plans.iter().map(|p| p[0].reference).collect::<Vec<_>>(),
            [true, true, true, true, false, false, false, false]
        );
        r.begin(Pass::Learn);
        let rgba = vec![128u8; w * h * 4];
        let wanted = r.wanted(&plans);
        for (k, p) in plans.iter().enumerate() {
            r.frame(
                k as u32,
                wanted[k].then_some(&rgba[..]),
                None,
                None,
                None,
                p,
            );
        }
        let rest = r.canvases[0].rest.as_ref().unwrap();
        assert!(rest.seen(4, 4) && rest.seen(4, 70));
        assert!(!rest.seen(4, 100) && !rest.seen(4, 210) && !rest.seen(4, 310));
        // The rests after the spring, and only rests: not the frame moving through 300.
        let settled = r.canvases[0].settled.as_ref().unwrap();
        assert!(settled.seen(4, 4) && settled.seen(4, 70) && settled.seen(4, 210));
        assert!(!settled.seen(4, 100) && !settled.seen(4, 310));
    }

    // im_1130_b: the page at the end of the thread rested only after the rows had sprung, and the canvas there had been
    // painted from frames placed through the spring. The resting frame disagreed with it, the statistics learned an
    // object there, the resting view was graded veiled, the frames that moved were capped by it, and the text came out
    // doubled. Failure cases: a frame after the first deformed one (resting, moving, or deformed) teaching the
    // statistics; a frame before it, resting or moving, left out; a canvas whose rows never sprang losing any frame.
    #[test]
    fn frames_placed_after_the_rows_first_left_their_places_teach_the_statistics_nothing() {
        let (w, h) = (32usize, 32usize);
        let learned = |spring: bool| {
            let mut r = Reveal::new(w, h, 10.0);
            r.add_layer(0, 0, w, h, 0);
            r.add_canvas(0, 0, w, 400);
            let page = vec![128u8; w * 400 * 4];
            let coverage = vec![255u8; w * 400 / 8];
            r.ingest(
                0,
                &super::CanvasView {
                    x: 0,
                    y: 0,
                    width: w,
                    height: 400,
                    rgba: &page,
                    coverage: &coverage,
                },
            );
            // A rest at 0, a frame moving through 40, then (springing at 80 or not) a rest at 200 and a frame moving
            // through 300, which show the page 6 rows from where the canvas has it.
            let mut plans = vec![
                vec![d(0, 0, 0, 0)],
                vec![d(0, 0, 0, 0)],
                vec![d(0, 0, 0, 40)],
                vec![Decision {
                    deformed: spring,
                    ..d(0, 0, 0, 80)
                }],
                vec![d(0, 0, 0, 200)],
                vec![d(0, 0, 0, 200)],
                vec![d(0, 0, 0, 300)],
            ];
            r.rest_canvases(&mut plans);
            r.begin(Pass::Learn);
            let (agrees, drifted) = (vec![128u8; w * h * 4], vec![30u8; w * h * 4]);
            let wanted = r.wanted(&plans);
            for (k, p) in plans.iter().enumerate() {
                let rgba = if k < 4 { &agrees } else { &drifted };
                r.frame(
                    k as u32,
                    wanted[k].then_some(&rgba[..]),
                    None,
                    None,
                    None,
                    p,
                );
            }
            let stats = r.layers[0].stats.as_ref().unwrap();
            (
                stats.cells.iter().map(|a| a.n).max().unwrap(),
                stats.cells.iter().map(|a| a.bad).max().unwrap(),
            )
        };
        // The rest at 0 and the frame moving through 40 only.
        assert_eq!(learned(true), (2, 0));
        // Without a spring: also the frame at 80, the rest at 200 and the frame at 300, which disagree.
        assert_eq!(learned(false), (5, 2));
    }

    /// Frames of `(decision, blind)`; returns which decisions count, frame by frame.
    fn admit(plans: &[&[(Decision, bool)]]) -> Vec<Vec<bool>> {
        let plans: Vec<Vec<(Decision, bool)>> = plans.iter().map(|p| p.to_vec()).collect();
        admitted(&plans)
    }

    #[test]
    fn tracked_decisions_always_count() {
        let got = admit(&[
            &[(d(0, 0, 0, 0), false)],
            &[(d(0, 0, 0, 40), false)],
            &[(d(0, 0, 0, 80), false)],
        ]);
        assert_eq!(got, vec![vec![true], vec![true], vec![true]]);
    }

    #[test]
    fn blind_frames_of_a_still_layer_count_at_its_pose() {
        // b's floating-button corner: blind before and after the frames it is tracked in, all at one pose.
        let got = admit(&[
            &[(d(1, 0, 0, 0), true)],
            &[(d(1, 0, 0, 0), false)],
            &[(d(1, 0, 0, 0), false)],
            &[(d(1, 0, 0, 0), true)],
            &[(d(1, 0, 0, 0), true)],
        ]);
        assert_eq!(got, vec![vec![true]; 5]);
    }

    #[test]
    fn a_blind_frame_at_another_pose_does_not_count() {
        let got = admit(&[
            &[(d(0, 0, 5, 5), false)],
            &[(d(0, 0, 5, 6), true)],
            &[(d(0, 1, 5, 5), true)],
        ]);
        assert_eq!(got, vec![vec![true], vec![false], vec![false]]);
    }

    #[test]
    fn blind_frames_of_a_layer_that_moved_do_not_count() {
        // A textureless stretch of a scrolling layer: the held pose may be wrong.
        let got = admit(&[
            &[(d(0, 0, 0, 0), false)],
            &[(d(0, 0, 0, 30), false)],
            &[(d(0, 0, 0, 30), true)],
            &[(d(0, 0, 0, 30), true)],
        ]);
        assert_eq!(got, vec![vec![true], vec![true], vec![false], vec![false]]);
    }

    #[test]
    fn blind_frames_of_a_layer_never_tracked_do_not_count() {
        let got = admit(&[&[(d(0, 0, 0, 0), true)], &[(d(0, 0, 0, 0), true)]]);
        assert_eq!(got, vec![vec![false], vec![false]]);
    }

    #[test]
    fn each_layer_is_judged_on_its_own() {
        let got = admit(&[
            &[(d(0, 0, 0, 0), false), (d(1, 1, 0, 0), false)],
            &[(d(0, 0, 0, 50), false), (d(1, 1, 0, 0), true)],
            &[(d(0, 0, 0, 50), true), (d(1, 1, 0, 0), true)],
        ]);
        assert_eq!(
            got,
            vec![vec![true, true], vec![true, true], vec![false, true]]
        );
    }

    /// For each row of `write`'s block, the frame row each of its pixels is copied from (`None`: not copied), as the
    /// host copies them: row `r` of a copy reads the frame's row `sy + r`, moved `shift[r]` rows further.
    fn sources(w: &BlockWrite) -> Vec<[Option<i64>; BLOCK]> {
        (0..BLOCK)
            .map(|r| {
                let mut row = [None; BLOCK];
                for (x, px) in row.iter_mut().enumerate() {
                    if w.rows.is_none_or(|m| m[r] & (1 << x) != 0) {
                        *px = Some(w.sy + r as i64 + w.shift.map_or(0, |s| s[r] as i64));
                    }
                }
                row
            })
            .collect()
    }

    // Review of PR #13: the context veto at a page edge holds a still run's last frame, which votes as the page at rest
    // shows it, against the run's first frame; im_1130_b's rest at the end of the thread began with its rows 97 rows
    // off, and that frame was kept as decoded. Failure cases: a first frame with pieces kept as decoded; kept with the
    // pieces of a later frame of the run; kept when the run does not rest at an edge.
    #[test]
    fn the_first_frame_of_a_rest_at_an_edge_is_kept_as_the_page_at_rest_shows_it() {
        let (w, h) = (16usize, 64usize);
        let mut r = Reveal::new(w, h, 10.0);
        r.add_layer(0, 8, w, 48, 0);
        r.add_canvas(0, 0, w, 400);
        r.edges.insert(
            (0, 0),
            Edges {
                bottom: Some(200),
                ..Edges::default()
            },
        );
        r.begin(Pass::Write);
        // Every row its own colour.
        let rgba: Vec<u8> = (0..h)
            .flat_map(|y| [y as u8 * 3, 0, 0, 255].repeat(w))
            .collect();
        let piece = Piece {
            top: 30,
            rows: 10,
            dy: -4,
        };
        let at = |y, pieces: Vec<Piece>| {
            vec![Decision {
                pieces,
                ..d(0, 0, 0, y)
            }]
        };
        r.frame(0, Some(&rgba), None, None, None, &at(200, vec![piece]));
        let rows = lag::source_rows(&[piece], 8, 56);
        let want = lag::shifted(&rgba, 4, (w, h), (0, w as i64), 8, &rows);
        assert_ne!(want, rgba);
        assert_eq!(r.layers[0].first.as_deref(), Some(&want[..]));
        let later = Piece { dy: -2, ..piece };
        r.frame(
            1,
            Some(&rgba),
            Some(&rgba),
            None,
            None,
            &at(200, vec![later]),
        );
        assert_eq!(r.layers[0].first.as_deref(), Some(&want[..]));
        r.frame(
            2,
            Some(&rgba),
            Some(&rgba),
            None,
            None,
            &at(100, vec![piece]),
        );
        assert_eq!(r.layers[0].first, None);
    }

    // A frame with pieces votes as the page at rest shows it; its block copies must take each row from where the
    // frame shows it, as one copy of the whole block where every row is on the screen. Failure cases: a block inside a
    // piece's rows copied from the pose's rows; one across a piece's edge copied from one row offset, or split into
    // copies of some rows (which keep the block's previous owner and conflicts); the rows a piece leaves, which repeat
    // one row, copied from their own rows; a copy of some pixels only widened to the whole block; a block outside the
    // rows moved; rows not shown copied.
    #[test]
    fn a_block_of_a_frame_with_pieces_is_copied_from_where_the_frame_shows_it() {
        let write = |sy: i64, rows: Option<[u16; BLOCK]>| BlockWrite {
            canvas: 0,
            gx: 3,
            gy: 9,
            sx: 48,
            sy,
            frame: 7,
            kind: Kind::Component,
            rows,
            shift: None,
        };
        // Shown rows 100..200: 100..140 from 6 rows below, 140..146 repeat row 146, the rest their own.
        let y0 = 100;
        let map: Vec<i64> = (100..200)
            .map(|y| match y {
                ..140 => y + 6,
                140..146 => 146,
                _ => y,
            })
            .collect();
        let expect = |sy: i64| -> Vec<[Option<i64>; BLOCK]> {
            (0..BLOCK as i64)
                .map(|r| {
                    let y = sy + r;
                    [Some(if (y0..200).contains(&y) {
                        map[(y - y0) as usize]
                    } else {
                        y
                    }); BLOCK]
                })
                .collect()
        };
        for sy in [104, 132, 140, 150, 60, 92] {
            let got = remap(write(sy, None), &map, y0);
            assert_eq!(sources(&got), expect(sy), "sy {sy}: {got:?}");
            assert_eq!(
                (got.gx, got.gy, got.sx, got.frame, got.rows),
                (3, 9, 48, 7, None)
            );
        }
        assert_eq!(remap(write(150, None), &map, y0), write(150, None));
        assert_eq!(remap(write(110, None), &map, y0), write(116, None));
        // A copy of the block's left half keeps to it.
        let half = [0x00FFu16; BLOCK];
        let got = remap(write(132, Some(half)), &map, y0);
        let mut want = expect(132);
        for row in want.iter_mut() {
            for px in row[8..].iter_mut() {
                *px = None;
            }
        }
        assert_eq!(sources(&got), want, "{got:?}");
        // Rows not shown (-1, past the region's edge) are not copied.
        let edge: Vec<i64> = (100..200).map(|y| if y >= 190 { -1 } else { y }).collect();
        let got = remap(write(184, None), &edge, y0);
        let mut want: Vec<[Option<i64>; BLOCK]> =
            (0..BLOCK as i64).map(|r| [Some(184 + r); BLOCK]).collect();
        for row in want[6..].iter_mut() {
            *row = [None; BLOCK];
        }
        assert_eq!(sources(&got), want, "{got:?}");
    }
}
