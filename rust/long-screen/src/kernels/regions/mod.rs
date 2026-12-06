//! Region construction (`src/core/layers.ts::LayerLearner.finish` and `RegionAtlas`'s pixel-labelling
//! constructor), ported stage by stage from the frozen TS oracle in tests/support/reference/layers.ts. Per-frame
//! accumulation (rust/long-screen/src/kernels/layers.rs) already runs here; this module turns the accumulators the adapter reads
//! back into `Region`s, once per run, and then labels every native pixel by first-containing-region-wins.
//!
//! f64 throughout (JS numbers are f64); `js_round`/`js_floor`/`js_ceil` (geometry.rs) reproduce `Math.round` /
//! `Math.floor` / `Math.ceil` exactly, including negative and half-integer inputs. Group/label construction walks
//! cells in the same order a JS `Map`/`Array` insertion order would (see `cells::group_and_label`), because
//! later stages in the TS compare region *identity*; this port replaces that with a stable index into `regions`.
//!
//! One file per construction stage (mirroring the frozen oracle's stage comments): `bands` (stationary edges +
//! texture test), `cells` (union-find + grouping), `construct` (per-region mask painting, pane divider, band
//! expansion, cell granularity), `crops` (native-precision edges and crop/solid), `merge` (sliver/sticky-header
//! cleanup, freezing stationary regions, and the final filter), `atlas` (`RegionAtlas` pixel labelling).
//! `finish()`, the top-level orchestrator, and the shared types/helpers stay here.

use crate::kernels::geometry::Rect;

mod atlas;
mod band_fn;
mod bands;
mod cells;
mod construct;
mod crops;
mod epochs;
mod footer;
mod margin;
pub use footer::FooterOutlines;
mod merge;
mod sticky;
#[cfg(test)]
mod tests;

pub use atlas::{label_atlas, AtlasMask, AtlasRegion};
use band_fn::band;
use bands::{detect_bands, extend_past_bar_edges, strongest_cut, Bands};
use cells::{group_and_label, union_find_cells};
use construct::{apply_cell_granularity, apply_pane_divider, build_regions, expand_bands};
use crops::{
    assign_native_crops, compute_native_edges, recompute_bounding_boxes, refine_vertical_cut_crops,
};
pub use epochs::{
    apply_collapse, band_collapse, epoch_index, epoch_starts, exclusions_at, extra_exclusions,
    Collapse, RegionEpoch,
};
use merge::{cleanup_sticky_headers, finalize, freeze_stationary_regions, merge_small_regions};

/// Borrowed RGBA8 image (`RGBA` in types.ts), used only for texture/appearance evidence.
pub struct Rgba<'a> {
    pub width: usize,
    pub height: usize,
    pub data: &'a [u8],
}

/// The accumulator arrays `LearnerHandle.read()` returns, plus the sizes and retained native frame `finish()`
/// needs. Mirrors `tests/support/reference/layers.ts::FinishAccumulators`.
pub struct FinishInput<'a> {
    pub width: usize,
    pub height: usize,
    pub cell: usize,
    pub informative_frames: f64,
    pub native_frames: f64,
    pub footer_outlines: Option<&'a FooterOutlines>,
    /// The frame of the latest informative view that showed the floating bar at its rims, when the host named
    /// its frames ([`crate::engine::layers::RegionLearner::add_consecutive`]).
    pub footer_shown_frame: Option<u32>,
    pub row_change: &'a [f64],
    pub col_change: &'a [f64],
    /// `Learner::col_moving`: per column, the informative frames in which it moved.
    pub col_moving: &'a [f64],
    pub col_mean: &'a [f64],
    pub col_gain: &'a [f64],
    pub horizontal_gain: &'a [f64],
    pub split: &'a [f64],
    pub evidence: &'a [f64],
    pub activity: &'a [f64],
    pub observations: &'a [f64],
    /// `Learner::pixel_fixed`/`pixel_moving`, per analysis pixel.
    pub pixel_fixed: &'a [f64],
    pub pixel_moving: &'a [f64],
    pub native_row_change: Option<&'a [f64]>,
    /// `Learner::native_row_middle`: the native row change over the middle half of each row. `None` (the frozen TS
    /// oracle's accumulators) leaves every band's native edge to the change test.
    pub native_row_middle: Option<&'a [f64]>,
    pub native_col_change: Option<&'a [f64]>,
    /// `Learner::row_fixed` / `Learner::row_moving`: per analysis row, the sampled pixels at which the stationary
    /// hypothesis beat the main motion by more than 6 levels, and the reverse. `None` keeps the change-only bands.
    pub row_fixed: Option<&'a [f64]>,
    pub row_moving: Option<&'a [f64]>,
    pub reference: Option<Rgba<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Moving,
    Fixed,
    Ignore,
}

/// Constructed region, the Rust analogue of `Region` (types.ts). `mask` is always analysis-resolution
/// (`mask_width × mask_height`); `RegionAtlas.labels` (`src/core/layers.ts`) is built by
/// `regions::atlas::label_atlas` over `region::Region<&[u8]>` (region.rs's generic `Region`, instantiated with a
/// borrowed mask — see `regions/atlas.rs`'s `AtlasRegion`), constructed directly from the wire request in
/// `abi::regions::ls_regions_label_atlas`. It never goes through this type.
pub struct RegionOut {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub rect: Rect,
    pub cells: Option<Vec<i64>>,
    pub mask: Option<Vec<u8>>,
    pub mask_width: usize,
    pub mask_height: usize,
    pub manual: bool,
    pub unassigned: bool,
    pub exclusions: Vec<Rect>,
    pub crop: Option<Rect>,
    pub solid: bool,
    pub factor: u32,
    /// Construction-only annotation (`Region & { bandSide?: number }` in the TS `finish()`): which stationary
    /// edge band (1=top, 2=bottom, 3=left, 4=right) `expand_bands` last assigned this region to. A region whose
    /// cells touch more than one band keeps only the LAST band `expand_bands` visits (1, 2, 3, then 4) —
    /// reproduced here, not "fixed", because `native_crops` reads it the same way.
    pub band_side: Option<u8>,
    /// Ownership changes over the recording ([`RegionEpoch`]); empty for a region that owns the same pixels
    /// throughout.
    pub epochs: Vec<RegionEpoch>,
    /// Candidate sticky blocks of a moving region, native pixels (`sticky::sticky_blocks`): blocks that stand still
    /// for part of the recording, which the solve pass occludes in the frames whose page motion does not explain them.
    pub sticky: Vec<Rect>,
    /// A fixed region's canvas takes no observation after this frame: a floating bar read from an earlier view,
    /// whose last view shows it displaced or gone (`footer::Footer::stops`). Ownership does not change.
    pub until: Option<u32>,
}

#[inline]
fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect {
        x,
        y,
        width: ((a.x + a.width).min(b.x + b.width) - x).max(0.0),
        height: ((a.y + a.height).min(b.y + b.height) - y).max(0.0),
    }
}

/// A read past the end of a JS `Float64Array` returns `undefined`, which poisons downstream arithmetic to `NaN`
/// and makes every comparison below false; this reproduces that without ever indexing out of range.
#[inline]
fn stat_at(stats: &[f64], index: i64) -> f64 {
    if index < 0 || index as usize >= stats.len() {
        f64::NAN
    } else {
        stats[index as usize]
    }
}

/// Orchestrates every stage above, mirroring `tests/support/reference/layers.ts::referenceFinish` /
/// `src/core/layers.ts::LayerLearner.finish()` exactly (same stage order, same accumulator reads). The manual-
/// region branch of `finish()` (`LayerLearner.finish`'s `manual` parameter) is NOT ported here: it is cheap TS
/// object construction over data the caller already holds (spreading the input `Region`s, no per-pixel work
/// except the one native-pixel coverage scan, which IS in Rust — `ls_regions_manual_uncovered`,
/// rust/wasm/src/regions.rs). Porting it would mean Rust re-deriving id/name/exclusions only for TS to reconstruct the
/// same values back; this function therefore only ever builds the algorithmic-path regions.
pub fn finish(
    input: &FinishInput<'_>,
    native_width: f64,
    native_height: f64,
    factor: u32,
) -> Vec<RegionOut> {
    finish_layouts(input, native_width, native_height, factor).0
}

/// Use the same scan evidence, top/bottom walks and divider cuts for both views. Only an accepted floating
/// footer needs a second partition: it can absorb fixed islands or change which side panels meet the moving pane.
pub fn finish_layouts(
    input: &FinishInput<'_>,
    native_width: f64,
    native_height: f64,
    factor: u32,
) -> (Vec<RegionOut>, Option<Vec<RegionOut>>) {
    let width = input.width as i64;
    let height = input.height as i64;
    let bands = detect_bands(
        width,
        height,
        input.informative_frames,
        input.row_change,
        input.row_fixed.zip(input.row_moving),
        (input.pixel_fixed, input.pixel_moving),
        input.col_moving,
        input.col_mean,
        input.reference.as_ref(),
        native_width,
        native_height,
        factor as f64,
        input.footer_outlines.map(|outlines| (outlines, input.cell)),
    );
    let vertical_cut = strongest_cut(input.col_gain, input.informative_frames);
    let horizontal_cut = strongest_cut(input.horizontal_gain, input.informative_frames);
    let partition = |bands| {
        partition(
            input,
            native_width,
            native_height,
            factor,
            bands,
            vertical_cut,
            horizontal_cut,
        )
    };
    let mut ownership = partition(bands.ownership);
    if bands.footer_stops {
        // The frames after the view the bar was read from show it displaced or gone: its canvas stops there.
        if let Some(bar) = ownership
            .iter_mut()
            .find(|r| r.kind == Kind::Fixed && r.band_side == Some(2))
        {
            bar.until = input.footer_shown_frame;
        }
    }
    (ownership, bands.registration.map(partition))
}

fn partition(
    input: &FinishInput<'_>,
    native_width: f64,
    native_height: f64,
    factor: u32,
    mut bands: Bands,
    vertical_cut: i64,
    horizontal_cut: i64,
) -> Vec<RegionOut> {
    let width = input.width as i64;
    let height = input.height as i64;
    let cell = input.cell as i64;
    let cols = (width + cell - 1) / cell.max(1);
    let rows = (height + cell - 1) / cell.max(1);
    let reference = input.reference.as_ref();
    // Only with the row votes and the middle-of-row change: the frozen TS oracle has neither, and its band edges stay
    // the change test's.
    if let (Some(_), Some(middle)) = (input.row_fixed, input.native_row_middle) {
        extend_past_bar_edges(
            &mut bands,
            width,
            height,
            input.informative_frames,
            (input.pixel_fixed, input.pixel_moving),
            middle,
            input.native_frames,
            factor as f64,
        );
    }
    let mut ds = union_find_cells(
        cols,
        rows,
        cell,
        width,
        height,
        bands.top,
        bands.bottom,
        bands.left,
        bands.right,
        vertical_cut,
        horizontal_cut,
        input.evidence,
        input.split,
        input.informative_frames,
    );
    let n = cols * rows;
    let (large, labels) = group_and_label(&mut ds, n, cols);
    let mut regions = build_regions(
        &large,
        &labels,
        cols,
        cell,
        width,
        height,
        bands.top,
        bands.bottom,
        bands.left,
        bands.right,
        input.activity,
        input.observations,
        input.informative_frames,
        factor,
    );
    let (divider_start, divider_end) = apply_pane_divider(
        &mut regions,
        &labels,
        cols,
        rows,
        cell,
        width,
        height,
        bands.top,
        bands.bottom,
        vertical_cut,
        input.col_change,
        input.informative_frames,
        factor,
    );
    expand_bands(
        &mut regions,
        width,
        height,
        bands.top,
        bands.bottom,
        bands.left,
        bands.right,
        native_width,
        native_height,
        cols,
        cell,
        factor,
    );
    apply_cell_granularity(
        &mut regions,
        width,
        height,
        cell,
        bands.top,
        bands.bottom,
        bands.left,
        bands.right,
    );
    let edges = compute_native_edges(
        &bands,
        input.native_row_change,
        input.native_col_change,
        input.native_frames,
        height,
        width,
        factor as f64,
        native_width,
        native_height,
    );
    assign_native_crops(
        &mut regions,
        &edges,
        native_width,
        native_height,
        cols,
        cell,
        width,
        height,
        bands.top,
        bands.bottom,
        bands.left,
        bands.right,
    );
    refine_vertical_cut_crops(
        &mut regions,
        &edges,
        vertical_cut,
        cell,
        cols,
        divider_start,
        divider_end,
        input.native_col_change,
        input.native_frames,
        native_width,
        factor as f64,
    );
    recompute_bounding_boxes(
        &mut regions,
        width,
        height,
        native_width,
        native_height,
        factor as f64,
    );
    let valid: Vec<usize> = (0..regions.len())
        .filter(|&i| regions[i].rect.width > 0.0 && regions[i].rect.height > 0.0)
        .collect();
    merge_small_regions(&mut regions, &valid, factor as f64);
    cleanup_sticky_headers(
        &mut regions,
        &valid,
        edges.content,
        cell,
        factor as f64,
        reference,
    );
    freeze_stationary_regions(
        &mut regions,
        &valid,
        input.pixel_fixed,
        input.pixel_moving,
        reference,
        factor as f64,
    );
    let mut regions = finalize(regions, &valid, edges.content);
    // Sticky blocks read the vote accumulators the row votes come with; without them (the change-only learner the
    // frozen oracle mirrors) there are none.
    if input.row_fixed.is_some() {
        for r in regions.iter_mut() {
            r.sticky = sticky::sticky_blocks(
                r,
                (input.pixel_fixed, input.pixel_moving),
                width,
                height,
                input.informative_frames,
                factor as f64,
            );
        }
    }
    regions
}
