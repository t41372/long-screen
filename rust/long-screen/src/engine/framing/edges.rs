//! Single-observation horizontal chrome for the settled vertical edges of
//! each canvas. The host saves a band's pixels when its layer changes canvas
//! or the run ends; visiting it again only replaces that side at a new extreme.

use crate::engine::render::{RegionKind, RenderRegion};
use crate::kernels::overscroll::Pose;
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top = 0,
    Bottom = 1,
}
pub const EDGES: [Edge; 2] = [Edge::Top, Edge::Bottom];

impl Edge {
    pub fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
    pub fn start(self, height: usize, rows: usize) -> usize {
        match self {
            Self::Top => 0,
            Self::Bottom => height - rows,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct BandSnapshot {
    pub canvas: String,
    pub edge: Edge,
    pub frame: u32,
    pub rows: usize,
    pub initial_rows: usize,
    /// Registered origin when this is the actual settled observation.
    pub settled_at: Option<(i64, i64)>,
    /// The settled pose is where the page ends on this side, read from the page springing back to it
    /// ([`crate::kernels::overscroll::page_edges`]), not only a place it stopped at.
    pub page_end: bool,
    /// Native strip plus its adjoining row for testing the junction. Frame zero reuses the reference.
    pub rgba: Vec<u8>,
}

/// Which outer horizontal edge this fixed region can own. Its atlas code
/// still has to own a complete row at that edge in the selected epoch.
pub fn touches_edge(region: &RenderRegion, edge: Edge, width: usize, height: usize) -> bool {
    let r = region.rect;
    region.kind == RegionKind::Fixed
        && r.x == 0.
        && r.width == width as f64
        && match edge {
            Edge::Top => r.y == 0.,
            Edge::Bottom => r.y + r.height == height as f64,
        }
}

fn owned_rows(
    region: &RenderRegion,
    edge: Edge,
    labels: &[u8],
    width: usize,
    height: usize,
) -> usize {
    if !touches_edge(region, edge, width, height) {
        return 0;
    }
    let rows = labels.chunks_exact(width);
    let owned = |row: &&[u8]| row.iter().all(|&c| c == region.code);
    match edge {
        Edge::Top => rows.take_while(owned).count(),
        Edge::Bottom => rows.rev().take_while(owned).count(),
    }
}

/// Uninterrupted rows of one fixed region from the outer edge. Islands and a
/// bounding box with an exclusion cannot claim unowned pixels.
pub fn band_rows(
    regions: &[RenderRegion],
    labels: &[u8],
    width: usize,
    height: usize,
) -> [usize; 2] {
    EDGES.map(|edge| {
        regions
            .iter()
            .map(|r| owned_rows(r, edge, labels, width, height))
            .max()
            .unwrap_or(0)
    })
}

/// A layer can hold its new strips and the old pair awaiting the host on a canvas switch, and the browser holds that
/// pair twice more while handing it over: in the result buffer the Wasm export serializes it into and in the scratch
/// the adapter copies it to. The first-epoch witnesses are shared across canvases.
pub fn reserved_bytes(regions: &[RenderRegion], width: usize, height: usize) -> f64 {
    let moving = regions
        .iter()
        .filter(|r| r.kind == RegionKind::Moving)
        .count();
    let rows: f64 = regions
        .iter()
        .filter(|r| EDGES.iter().any(|&e| touches_edge(r, e, width, height)))
        .map(|r| (r.rect.height.ceil() + 1.).min(height as f64))
        .sum();
    rows * width as f64 * 4. * (4 * moving + 1) as f64
}

#[derive(Default)]
struct ActiveBands {
    canvas: String,
    pending: [Option<BandSnapshot>; 2],
}

#[derive(Clone, Copy)]
struct Extrema {
    initial_y: i64,
    previous: Option<Pose>,
    dwell: u32,
    // Closeness to the settled edge (or outward distance), then length of the hold.
    best: [(i64, u32); 2],
}
impl Extrema {
    fn new(y: i64) -> Self {
        Self {
            initial_y: y,
            previous: None,
            dwell: 0,
            best: [(i64::MIN, 0); 2],
        }
    }
    fn advance(&mut self, p: Pose, settled: [Option<i64>; 2]) -> [bool; 2] {
        self.dwell = if self.previous.is_some_and(|last| {
            last.frame.checked_add(1) == Some(p.frame) && last.x == p.x && last.y == p.y
        }) {
            self.dwell + 1
        } else {
            1
        };
        self.previous = Some(p);
        // At a travelled extreme the end of the longest hold has had time
        // to settle. At the starting edge keep the original window state.
        let dwell = if p.y == self.initial_y { 0 } else { self.dwell };
        EDGES.map(|edge| {
            let position = match settled[edge as usize] {
                Some(limit) => -(p.y - limit).abs(),
                None if edge == Edge::Top => -p.y,
                None => p.y,
            };
            let rank = (position, dwell);
            let best = &mut self.best[edge as usize];
            if rank > *best {
                *best = rank;
                true
            } else {
                false
            }
        })
    }
}

#[derive(Default)]
pub struct EdgeCapture {
    initial_rows: [usize; 2],
    // Bounds survive flushing and revisiting a fragment; pixel buffers only live for active layers.
    limits: HashMap<String, Extrema>,
    active: BTreeMap<String, ActiveBands>,
}

impl EdgeCapture {
    pub fn remember_initial(&mut self, rows: [usize; 2]) {
        self.initial_rows = rows;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn observe(
        &mut self,
        layer: &str,
        canvas: &str,
        pose: Pose,
        settled: [Option<i64>; 2],
        ends: [bool; 2],
        rows: [usize; 2],
        width: usize,
        height: usize,
        pixels: Option<&[u8]>,
    ) -> Option<Vec<BandSnapshot>> {
        let frame = pose.frame;
        let bounds = self
            .limits
            .entry(canvas.to_owned())
            .or_insert_with(|| Extrema::new(pose.y));
        if bounds.previous.is_some_and(|last| last.frame == frame) {
            return Some(Vec::new());
        }
        let mut next = *bounds;
        let improve = next.advance(pose, settled);
        if frame != 0
            && EDGES
                .iter()
                .any(|&e| improve[e as usize] && rows[e as usize] != 0)
            && pixels.is_none()
        {
            return None;
        }
        *bounds = next;
        let active = self.active.entry(layer.to_owned()).or_default();
        let mut ready = Vec::new();
        if active.canvas != canvas {
            ready.extend(std::mem::take(&mut active.pending).into_iter().flatten());
            active.canvas = canvas.to_owned();
        }
        for edge in EDGES {
            let side = edge as usize;
            if !improve[side] {
                continue;
            }
            let n = rows[side];
            // Carry the inner neighbour in the same PNG. It is evidence for
            // joining the strip to side chrome and is never painted as strip content.
            let stored = (n + 1).min(height);
            let start = edge.start(height, stored) * width * 4;
            let bytes = if frame == 0 || n == 0 {
                &[][..]
            } else {
                &pixels.expect("winning frame supplied")[start..start + stored * width * 4]
            };
            // Keep a zero-height winner too: a bar can disappear at the new extreme.
            let b = active.pending[side].get_or_insert_with(|| BandSnapshot {
                canvas: canvas.to_owned(),
                edge,
                frame,
                rows: n,
                initial_rows: self.initial_rows[side],
                settled_at: None,
                page_end: false,
                rgba: Vec::new(),
            });
            b.settled_at = (settled[side] == Some(pose.y)).then_some((pose.x, pose.y));
            b.page_end = ends[side] && b.settled_at.is_some();
            b.frame = frame;
            b.rows = n;
            b.rgba.clear();
            b.rgba.extend_from_slice(bytes);
        }
        Some(ready)
    }
    pub fn finish(&mut self) -> Vec<BandSnapshot> {
        std::mem::take(&mut self.active)
            .into_values()
            .flat_map(|a| a.pending.into_iter().flatten())
            .collect()
    }
}
/// One complete observed appearance from the first epoch. Used only to verify
/// the existing transient repair for a reference band whose extremum is frame
/// zero. A pixelwise consensus that never appeared is not a band snapshot.
#[derive(Default)]
pub(crate) struct FirstBand {
    /// Packed pixel interval within the fixed region's first-epoch history.
    pub range: std::ops::Range<usize>,
    pub verified: bool,
    start: u32,
    longest: u32,
    pub frame: u32,
    pub pixels: Vec<u32>,
}
impl FirstBand {
    pub fn new(
        region: &RenderRegion,
        edge: Edge,
        labels: &[u8],
        width: usize,
        height: usize,
    ) -> Option<Self> {
        let rows = owned_rows(region, edge, labels, width, height);
        if rows == 0 {
            return None;
        }
        let start = (edge.start(height, rows) - region.rect.y.floor() as usize) * width;
        Some(Self {
            range: start..start + rows * width,
            ..Self::default()
        })
    }
    pub fn observe(&mut self, frame: u32, unchanged: bool, rgba: &[u8]) {
        if !unchanged || self.pixels.is_empty() {
            self.start = frame;
        }
        let len = frame - self.start + 1;
        if len > self.longest {
            if self.frame != self.start || self.pixels.is_empty() {
                self.pixels.clear();
                self.pixels.extend(
                    rgba.chunks_exact(4)
                        .map(|p| u32::from_le_bytes(p.try_into().unwrap())),
                );
                self.frame = self.start;
            }
            self.longest = len;
        }
    }
    pub fn confirms(&self, target: &[u32], limit: u32) -> bool {
        target.len() == self.pixels.len()
            && target.iter().zip(&self.pixels).all(|(a, b)| {
                let a = a.to_le_bytes();
                let b = b.to_le_bytes();
                (0..3).map(|k| u32::from(a[k].abs_diff(b[k]))).sum::<u32>() <= limit
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(
        c: &mut EdgeCapture,
        index: u32,
        canvas: &str,
        pose: i64,
        value: u8,
    ) -> Vec<BandSnapshot> {
        let pixels = vec![value; 4 * 6 * 4];
        c.observe(
            "page",
            canvas,
            Pose {
                frame: index,
                x: 0,
                y: pose,
            },
            [None; 2],
            [false; 2],
            [1, 2],
            4,
            6,
            Some(&pixels),
        )
        .unwrap()
    }

    #[test]
    fn both_extremes_survive_a_return_and_a_stationary_tail() {
        let mut capture = EdgeCapture::default();
        for (i, y) in [0, -12, 0, 17, 3, 3].into_iter().enumerate() {
            assert!(feed(&mut capture, i as u32, "a", y, i as u8).is_empty());
        }
        let bands = capture.finish();
        assert_eq!(
            bands
                .iter()
                .map(|b| (b.edge, b.frame, b.rows, b.rgba[0]))
                .collect::<Vec<_>>(),
            [(Edge::Top, 1, 1, 1), (Edge::Bottom, 3, 2, 3)]
        );
    }

    #[test]
    fn an_interrupted_bounce_keeps_the_starting_edge() {
        let mut capture = EdgeCapture::default();
        let path: Vec<i64> = [0; 16]
            .into_iter()
            .chain([50, 35, 10, -5, -15, -17, -17, -15, -11, -11, -11, 30])
            .collect();
        let track: Vec<_> = path
            .iter()
            .enumerate()
            .map(|(i, &y)| Pose {
                frame: i as u32,
                x: 0,
                y,
            })
            .collect();
        let page = crate::kernels::overscroll::page_edges(&track, 4, 128);
        let settled = crate::kernels::overscroll::band_edges(&track, 128, page);
        for pose in track {
            capture
                .observe(
                    "page",
                    "a",
                    pose,
                    settled,
                    [false; 2],
                    [1, 2],
                    4,
                    6,
                    Some(&[42; 96]),
                )
                .unwrap();
        }
        assert_eq!(capture.finish()[0].frame, 0);
    }

    #[test]
    fn a_single_revisit_does_not_displace_a_settled_extreme() {
        let mut c = EdgeCapture::default();
        for (i, y) in [0, 8, 8, 8, 3, 8, 2].into_iter().enumerate() {
            feed(&mut c, i as u32, "a", y, i as u8);
        }
        let bottom = c
            .finish()
            .into_iter()
            .find(|b| b.edge == Edge::Bottom)
            .unwrap();
        assert_eq!(bottom.frame, 3);
        assert!(bottom.rgba.iter().all(|&v| v == 3));
    }

    #[test]
    fn returning_to_a_fragment_retains_each_previously_saved_extreme() {
        let mut c = EdgeCapture::default();
        feed(&mut c, 0, "a", 0, 0);
        feed(&mut c, 1, "a", 20, 1);
        let saved = feed(&mut c, 2, "b", 0, 2);
        assert_eq!(saved.len(), 2);
        assert_eq!(feed(&mut c, 3, "a", 5, 3).len(), 2);
        feed(&mut c, 4, "a", 23, 4);
        let update = c.finish();
        assert_eq!(update.len(), 1);
        assert_eq!(
            (update[0].canvas.as_str(), update[0].edge, update[0].frame),
            ("a", Edge::Bottom, 4)
        );
    }
    // A canvas switch hands the old canvas's pair to the host while the layer already holds the new canvas's pair.
    // In the browser the pair then exists twice more inside the Wasm memory, in the result buffer the export
    // serializes it into and in the adapter's scratch it is copied to (`wasm/src/render.rs::ls_render_bands`,
    // `core/wasm/bytes.ts::takeResult`); the first-epoch witnesses stay alongside. The tile cache's budget leaves
    // all of that out.
    #[test]
    fn the_reserve_covers_a_canvas_switch_handed_over_through_the_wasm_result() {
        let (width, height) = (64, 200);
        let region = |id: &str, kind, y: f64, h: f64| RenderRegion {
            id: id.into(),
            kind,
            rect: crate::kernels::geometry::Rect {
                x: 0.,
                y,
                width: width as f64,
                height: h,
            },
            code: 1,
            owned_pixels: 0.,
            owned_epochs: Vec::new(),
            until: None,
        };
        let regions = [
            region("page", RegionKind::Moving, 80., 92.),
            region("top", RegionKind::Fixed, 0., 80.),
            region("bottom", RegionKind::Fixed, 172., 28.),
        ];
        let pixels = vec![7u8; width * height * 4];
        let mut c = EdgeCapture::default();
        let mut observe = |frame: u32, canvas: &str, y: i64| {
            c.observe(
                "page",
                canvas,
                Pose { frame, x: 0, y },
                [None; 2],
                [false; 2],
                [80, 28],
                width,
                height,
                Some(&pixels),
            )
            .unwrap()
        };
        for (frame, y) in [0, -12, 0, 17].into_iter().enumerate() {
            observe(frame as u32, "a", y);
        }
        let flushed: usize = observe(4, "b", 0).iter().map(|b| b.rgba.len()).sum();
        let held: usize = c.finish().iter().map(|b| b.rgba.len()).sum();
        let pair = (81 + 29) * width * 4;
        assert_eq!((flushed, held), (pair, pair));
        let witnesses = pair;
        let peak = held + 3 * flushed + witnesses;
        assert!(
            reserved_bytes(&regions, width, height) >= peak as f64,
            "{} < {peak}",
            reserved_bytes(&regions, width, height)
        );
    }

    #[test]
    fn a_first_epoch_repair_needs_one_complete_observed_witness() {
        let mut w = FirstBand::default();
        let a = [40, 40, 40, 255, 70, 70, 70, 255];
        let b = [20, 20, 20, 255, 70, 70, 70, 255];
        w.observe(0, false, &a);
        w.observe(1, false, &b);
        w.observe(2, true, &b);
        let pixel = |v| u32::from_le_bytes([v, v, v, 255]);
        assert_eq!(w.frame, 1);
        assert!(w.confirms(&[pixel(20), pixel(70)], 0));
        assert!(!w.confirms(&[pixel(20), pixel(40)], 0));
    }
}
