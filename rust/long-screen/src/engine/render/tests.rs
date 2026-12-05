//! The render session's failure cases and orderings, each written as the way the pass could go wrong.

use super::*;
use crate::engine::compositor::TemporalPolicy;
use crate::engine::diagnostic::Value;
use crate::engine::pose_graph::PoseNode;
use crate::engine::tiles::StoredTile;

const W: usize = 32;
const H: usize = 16;
const TILE: usize = 16;

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn region(id: &str, kind: RegionKind, r: Rect, code: u8) -> RenderRegion {
    RenderRegion {
        id: id.into(),
        kind,
        rect: r,
        code,
        owned_pixels: r.width * r.height,
        owned_epochs: Vec::new(),
        until: None,
    }
}

fn graph(nodes: &[(&str, &str, f64)]) -> PoseGraph {
    let mut g = PoseGraph::new();
    for &(id, canvas, moved) in nodes {
        g.hydrate_node(PoseNode {
            id: id.into(),
            canvas_id: canvas.into(),
            frame: 0,
            x: moved,
            y: 0.0,
            original_x: 0.0,
            original_y: 0.0,
            pinned: false,
            next: None,
        });
    }
    g
}

fn place(layer: &str, canvas: &str, node: &str, x: f64) -> PlanPlacement {
    PlanPlacement {
        layer: layer.into(),
        canvas_id: canvas.into(),
        node: node.into(),
        x,
        y: 0.0,
        confidence: 0.75,
        uncertain: false,
        time: 0.5,
        skip: None,
        occlusions: None,
    }
}

fn plan(placements: Vec<PlanPlacement>) -> FramePlan {
    FramePlan {
        placements,
        duplicate: false,
    }
}

fn input(index: u32, plan: FramePlan) -> FrameInput {
    FrameInput {
        index,
        time: index as f64 / 30.0,
        plan,
        has_prev: false,
        prev_plan: None,
        has_next: false,
        next_plan: None,
    }
}

fn meta() -> CanvasMeta {
    CanvasMeta {
        bounds: rect(0.0, 0.0, 0.0, 0.0),
        tile_count: 0.0,
        observed_pixels: 0.0,
        uncertain_pixels: 0.0,
        conflict_pixels: 0.0,
        provisional_pixels: 0.0,
        last_time: 0.0,
    }
}

fn session(regions: Vec<RenderRegion>, attachments: Vec<Attachment>) -> RenderSession {
    RenderSession::new(RenderConfig {
        width: W,
        height: H,
        factor: 1,
        noise: 0.0,
        regions,
        attachments,
    })
}

fn solid(v: u8) -> Vec<u8> {
    [v, v, v, 255]
        .iter()
        .copied()
        .cycle()
        .take(W * H * 4)
        .collect()
}

/// A synchronous host: answers every need from memory and records the order of what was asked.
struct Host {
    cache: TileCache,
    compositor: Compositor,
    graph: PoseGraph,
    labels: Vec<u8>,
    frames: HashMap<u32, Vec<u8>>,
    metas: HashMap<String, CanvasMeta>,
    tiles: HashMap<TileKey, StoredTile>,
    asked: Vec<String>,
}

impl Host {
    fn new(graph: PoseGraph, labels: Vec<u8>) -> Self {
        Self {
            cache: TileCache::new(TILE, 128.0).unwrap(),
            compositor: Compositor::new(TemporalPolicy::Stable, W, H),
            graph,
            labels,
            frames: HashMap::new(),
            metas: HashMap::new(),
            tiles: HashMap::new(),
            asked: Vec::new(),
        }
    }

    fn frame(
        &mut self,
        s: &mut RenderSession,
        input: FrameInput,
    ) -> Result<FrameOutcome, RenderError> {
        let wanted = s.wanted_votes(input.index, input.has_prev, input.has_next);
        s.begin(input, wanted.into_iter().map(|i| (i, None)).collect())?;
        loop {
            let mut io = RenderIo {
                cache: &mut self.cache,
                compositor: &mut self.compositor,
                graph: &self.graph,
                labels: &self.labels,
                now: 1.0,
            };
            match s.step(&mut io)? {
                RenderStep::NeedMeta(c) => {
                    self.asked.push(format!("meta {c}"));
                    s.provide_meta(&c, self.metas.get(&c).copied());
                }
                RenderStep::NeedFrame(i) => {
                    self.asked.push(format!("frame {i}"));
                    s.frame_slot(i).copy_from_slice(&self.frames[&i]);
                }
                RenderStep::NeedTile(key) => {
                    while let Some(id) = self.cache.victim() {
                        let t = self.cache.evict(id).unwrap();
                        self.tiles.insert(
                            t.key.clone(),
                            StoredTile {
                                pixels: t.pixels,
                                coverage: Some(t.coverage),
                                provisional: Some(t.provisional),
                                quality: Some(t.quality),
                                conflicts: Some(t.conflicts),
                                owner: Some(t.owner),
                                score: Some(t.score),
                                frozen: Some(t.frozen),
                            },
                        );
                    }
                    let stored = self.tiles.get(&key).cloned();
                    self.cache.insert(key, stored).unwrap();
                }
                RenderStep::NeedTemporal(c) => {
                    self.compositor.load_temporal(&c, Vec::new()).unwrap()
                }
                RenderStep::Done(outcome) => return Ok(outcome),
            }
        }
    }
}

fn moving_only() -> Vec<RenderRegion> {
    vec![region(
        "m",
        RegionKind::Moving,
        rect(0.0, 0.0, W as f64, H as f64),
        1,
    )]
}

#[test]
fn stepping_without_a_frame_is_refused() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[]), vec![1; W * H]);
    let mut io = RenderIo {
        cache: &mut host.cache,
        compositor: &mut host.compositor,
        graph: &host.graph,
        labels: &host.labels,
        now: 0.0,
    };
    assert_eq!(s.step(&mut io), Err(RenderError::NoFrame));
}

#[test]
fn a_second_frame_before_the_first_finishes_is_refused() {
    let mut s = session(moving_only(), Vec::new());
    s.begin(input(0, plan(vec![])), vec![(0, None)]).unwrap();
    assert_eq!(
        s.begin(input(1, plan(vec![])), vec![(1, None)]),
        Err(RenderError::Busy)
    );
}

#[test]
fn a_voting_record_the_window_asked_for_must_be_provided() {
    let mut s = session(moving_only(), Vec::new());
    assert_eq!(s.wanted_votes(3, true, true), vec![3, 2, 4]);
    let frame = FrameInput {
        has_prev: true,
        has_next: true,
        ..input(3, plan(vec![]))
    };
    assert_eq!(
        s.begin(frame, vec![(3, None)]),
        Err(RenderError::MissingVote(2))
    );
}

#[test]
fn labels_of_another_size_are_refused() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H - 1]);
    host.metas.insert("c".into(), meta());
    assert_eq!(
        host.frame(&mut s, input(0, plan(vec![place("m", "c", "n", 0.0)]))),
        Err(RenderError::FrameSize)
    );
}

#[test]
fn a_canvas_without_stored_metadata_fails_the_frame_and_is_asked_for_again() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    let frame = input(0, plan(vec![place("m", "c", "n", 0.0)]));
    assert_eq!(
        host.frame(&mut s, frame.clone()),
        Err(RenderError::MissingMeta("c".into()))
    );
    assert_eq!(
        RenderError::MissingMeta("c".into()).to_string(),
        "Canvas metadata is missing."
    );
    // The session is usable again, and the missing row is not remembered as missing.
    host.metas.insert("c".into(), meta());
    host.frames.insert(0, solid(10));
    let done = host.frame(&mut s, frame).unwrap();
    assert_eq!(host.asked, vec!["meta c", "meta c", "frame 0"]);
    assert_eq!(done.observation.decisions[0].added_pixels, (W * H) as f64);
}

#[test]
fn a_placement_whose_node_is_missing_fails_like_the_graph_does() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[]), vec![1; W * H]);
    let err = host
        .frame(&mut s, input(0, plan(vec![place("m", "c", "", 0.0)])))
        .unwrap_err();
    assert_eq!(err, RenderError::Graph(PoseGraphError::MissingPose));
    assert_eq!(err.to_string(), "Missing pose for frame rendering.");
}

#[test]
fn a_placement_on_an_unknown_layer_is_refused() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    assert_eq!(
        host.frame(&mut s, input(0, plan(vec![place("x", "c", "n", 0.0)]))),
        Err(RenderError::UnknownRegion("x".into()))
    );
}

#[test]
fn an_unplaceable_pose_is_reported_and_recorded_skipped_at_the_origin() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    let done = host
        .frame(&mut s, input(4, plan(vec![place("m", "c", "n", 1e300)])))
        .unwrap();
    assert!(host.asked.is_empty(), "nothing is loaded for it");
    let d = &done.observation.decisions[0];
    assert!(d.skipped && !d.reused_exact_observation);
    assert_eq!((d.placement.x, d.placement.y), (0.0, 0.0));
    assert_eq!(
        s.take_events(),
        vec![Diagnostic::new("NONFINITE_POSE", Severity::Error)
            .at(4, 0.5)
            .canvas("c")]
    );
    assert_eq!(done.latest, None);
}

#[test]
fn a_skipped_placement_keeps_its_stored_row_and_its_own_canvas() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[]), vec![1; W * H]);
    let raw = PlanPlacement {
        skip: Some(true),
        ..place("m", "fragment", "missing", 3.0)
    };
    let done = host
        .frame(&mut s, input(0, plan(vec![raw.clone()])))
        .unwrap();
    let d = &done.observation.decisions[0];
    assert_eq!(d.placement, raw);
    assert_eq!(d.canvas_id, "fragment");
    assert!(d.skipped);
}

#[test]
fn a_duplicate_frame_at_the_same_pose_reuses_the_last_paint_without_decoding_it() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    host.frames.insert(0, solid(10));
    host.frame(&mut s, input(0, plan(vec![place("m", "c", "n", 0.0)])))
        .unwrap();
    let mut dup = plan(vec![PlanPlacement {
        time: 0.75,
        ..place("m", "c", "n", 0.0)
    }]);
    dup.duplicate = true;
    host.asked.clear();
    let done = host.frame(&mut s, input(1, dup)).unwrap();
    assert!(host.asked.is_empty(), "frame 1 never entered the ring");
    assert!(done.observation.decisions[0].reused_exact_observation);
    assert_eq!(done.latest.as_deref(), Some("c"));
    assert_eq!(s.counters().skipped_paints, 1);
    assert_eq!(s.meta("c").unwrap().last_time, 0.75);
}

#[test]
fn a_fixed_region_repaints_only_when_its_own_pixels_change() {
    let regions = vec![region(
        "f",
        RegionKind::Fixed,
        rect(0.0, 0.0, W as f64, H as f64),
        1,
    )];
    let mut s = session(regions, Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    for (i, v) in [(0, 10), (1, 10), (2, 20)] {
        host.frames.insert(i, solid(v));
    }
    let reused: Vec<bool> = (0..3)
        .map(|i| {
            host.frame(&mut s, input(i, plan(vec![place("f", "c", "n", 0.0)])))
                .unwrap()
                .observation
                .decisions[0]
                .reused_exact_observation
        })
        .collect();
    assert_eq!(
        reused,
        vec![false, true, false],
        "the first paint has nothing to compare with"
    );
    assert_eq!(s.counters().skipped_paints, 1);
}

#[test]
fn a_moving_region_loads_the_current_then_the_previous_then_the_next_frame() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    for i in 0..3 {
        host.frames.insert(i, solid(10));
    }
    let p = || plan(vec![place("m", "c", "n", 0.0)]);
    let frame = FrameInput {
        has_prev: true,
        prev_plan: Some(p()),
        has_next: true,
        next_plan: Some(p()),
        ..input(1, p())
    };
    host.frame(&mut s, frame).unwrap();
    assert_eq!(host.asked, vec!["meta c", "frame 1", "frame 0", "frame 2"]);
}

#[test]
fn a_neighbour_on_another_canvas_is_loaded_but_not_compared() {
    // The neighbours show other content: compared, every pixel would be provisional.
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(
        graph(&[("n", "c", 0.0), ("o", "other", 0.0)]),
        vec![1; W * H],
    );
    host.metas.insert("c".into(), meta());
    host.frames.insert(0, solid(200));
    host.frames.insert(1, solid(10));
    host.frames.insert(2, solid(200));
    let other = || plan(vec![place("m", "other", "o", 0.0)]);
    let frame = FrameInput {
        has_prev: true,
        prev_plan: Some(other()),
        has_next: true,
        next_plan: Some(other()),
        ..input(1, plan(vec![place("m", "c", "n", 0.0)]))
    };
    host.frame(&mut s, frame).unwrap();
    assert_eq!(host.asked, vec!["meta c", "frame 1", "frame 0", "frame 2"]);
    assert_eq!(s.meta("c").unwrap().provisional_pixels, 0.0);
}

#[test]
fn a_disagreeing_neighbour_on_the_same_canvas_marks_pixels_provisional() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    host.frames.insert(0, solid(200));
    host.frames.insert(1, solid(10));
    let frame = FrameInput {
        has_prev: true,
        prev_plan: Some(plan(vec![place("m", "c", "n", 0.0)])),
        ..input(1, plan(vec![place("m", "c", "n", 0.0)]))
    };
    host.frame(&mut s, frame).unwrap();
    assert_eq!(s.meta("c").unwrap().provisional_pixels, (W * H) as f64);
}

/// A frame of a page whose columns all differ by far more than the decode noise, scrolled `pose` pixels: screen
/// column `x` shows world column `x + pose`.
fn scrolled(pose: usize) -> Vec<u8> {
    let mut rgba = vec![255; W * H * 4];
    for y in 0..H {
        for x in 0..W {
            let v = ((x + pose) * 40 % 256) as u8;
            rgba[(y * W + x) * 4..][..3].copy_from_slice(&[v, v, v]);
        }
    }
    rgba
}

#[test]
fn after_two_frames_that_paint_nothing_the_lookahead_does_not_overwrite_the_previous_frame() {
    // Frames 1 and 2 repeat frame 0 and paint nothing, so frame 3 loads itself, then frame 2, then frame 4, and
    // frame 3's pixels are the ones that entered the ring first when frame 4 loads frame 5.
    //
    // Frame 4 is frame 3 with its top row three levels brighter (within the decode noise) and a higher confidence,
    // so the compositor repaints the top blocks and consults the mask there. Frame 5 has scrolled one pixel on: at
    // its own pose it agrees with frame 4, but read where frame 3 belongs it disagrees everywhere. Compared against
    // the right frames, frame 4 is consistent and nothing turns provisional; compared against frame 5's pixels in
    // frame 3's place, every pixel is inconsistent and those that reproduce the stored ones are condemned.
    let mut s = RenderSession::new(RenderConfig {
        width: W,
        height: H,
        factor: 1,
        noise: 10.0,
        regions: moving_only(),
        attachments: Vec::new(),
    });
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    for i in 0..4 {
        host.frames.insert(i, scrolled(0));
    }
    let mut four = scrolled(0);
    for px in four[..W * 4].chunks_mut(4) {
        for c in &mut px[..3] {
            *c += 3;
        }
    }
    host.frames.insert(4, four);
    host.frames.insert(5, scrolled(1));
    let at = |x: f64, confidence: f64| {
        plan(vec![PlanPlacement {
            confidence,
            ..place("m", "c", "n", x)
        }])
    };
    let repeat = || FramePlan {
        duplicate: true,
        ..at(0.0, 0.75)
    };
    let plans = [
        at(0.0, 0.75),
        repeat(),
        repeat(),
        at(0.0, 0.75),
        at(0.0, 0.95),
        at(1.0, 0.75),
    ];
    for i in 0..5usize {
        let frame = FrameInput {
            has_prev: i > 0,
            prev_plan: i.checked_sub(1).map(|p| plans[p].clone()),
            has_next: true,
            next_plan: Some(plans[i + 1].clone()),
            ..input(i as u32, plans[i].clone())
        };
        host.frame(&mut s, frame).unwrap();
        assert_eq!(
            s.meta("c").unwrap().provisional_pixels,
            0.0,
            "frame {i} was compared against the wrong frame's pixels"
        );
    }
    let frames: Vec<&str> = host
        .asked
        .iter()
        .filter(|a| a.starts_with("frame"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        frames,
        vec!["frame 0", "frame 1", "frame 3", "frame 2", "frame 4", "frame 5"],
        "each frame enters the ring once, current before previous before next"
    );
}

#[test]
fn the_voting_window_reads_each_record_once_over_consecutive_frames() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[]), vec![1; W * H]);
    let mut reads = Vec::new();
    for i in 0..4u32 {
        let wanted = s.wanted_votes(i, i > 0, i < 3);
        reads.extend(wanted.iter().copied());
        let frame = FrameInput {
            has_prev: i > 0,
            has_next: i < 3,
            ..input(i, plan(vec![]))
        };
        s.begin(frame, wanted.into_iter().map(|i| (i, None)).collect())
            .unwrap();
        let mut io = RenderIo {
            cache: &mut host.cache,
            compositor: &mut host.compositor,
            graph: &host.graph,
            labels: &host.labels,
            now: 0.0,
        };
        assert!(matches!(s.step(&mut io), Ok(RenderStep::Done(_))));
    }
    assert_eq!(reads, vec![0, 1, 2, 3]);
}

#[test]
fn a_truncated_vote_is_refused() {
    let mut s = session(moving_only(), Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), vec![1; W * H]);
    host.metas.insert("c".into(), meta());
    host.frames.insert(0, solid(10));
    let record: ConsistencyRecord = [(
        "m".to_string(),
        ConsistencyVote {
            x0: 0,
            y0: 0,
            w: 32,
            h: 16,
            bits: vec![0; 3],
            clean: vec![0; 64],
        },
    )]
    .into_iter()
    .collect();
    s.begin(
        input(0, plan(vec![place("m", "c", "n", 0.0)])),
        vec![(0, Some(record))],
    )
    .unwrap();
    let err = loop {
        let mut io = RenderIo {
            cache: &mut host.cache,
            compositor: &mut host.compositor,
            graph: &host.graph,
            labels: &host.labels,
            now: 0.0,
        };
        match s.step(&mut io) {
            Ok(RenderStep::NeedMeta(c)) => s.provide_meta(&c, Some(meta())),
            Ok(RenderStep::NeedFrame(i)) => s.frame_slot(i).copy_from_slice(&host.frames[&i]),
            other => break other,
        }
    };
    assert_eq!(err, Err(RenderError::BadVote));
}

#[test]
fn metas_come_back_dirty_in_first_changed_order_once() {
    let regions = vec![
        region("a", RegionKind::Moving, rect(0.0, 0.0, 16.0, H as f64), 1),
        region("b", RegionKind::Moving, rect(16.0, 0.0, 16.0, H as f64), 2),
    ];
    let mut labels = vec![1u8; W * H];
    for y in 0..H {
        for x in 16..W {
            labels[y * W + x] = 2;
        }
    }
    let mut s = session(regions, Vec::new());
    let mut host = Host::new(graph(&[("n", "c", 0.0)]), labels);
    host.metas.insert("y".into(), meta());
    host.metas.insert("x".into(), meta());
    host.frames.insert(0, solid(10));
    host.frames.insert(1, solid(10));
    let p = |order: [(&str, &str); 2]| {
        plan(
            order
                .iter()
                .map(|&(layer, canvas)| place(layer, canvas, "n", 0.0))
                .collect(),
        )
    };
    host.frame(&mut s, input(0, p([("a", "y"), ("b", "x")])))
        .unwrap();
    host.frame(&mut s, input(1, p([("b", "x"), ("a", "y")])))
        .unwrap();
    let dirty: Vec<String> = s.take_dirty_metas().into_iter().map(|(c, _)| c).collect();
    assert_eq!(dirty, vec!["y", "x"]);
    assert!(s.take_dirty_metas().is_empty());
}

#[test]
fn an_attached_fragment_paints_on_its_target_shifted_by_the_chain() {
    let attach = Attachment {
        id: "frag".into(),
        target: "main".into(),
        dx: 16.0,
        dy: 0.0,
        frame: 0,
        confidence: 1.0,
        node: "anchor".into(),
    };
    let mut s = session(moving_only(), vec![attach]);
    let mut host = Host::new(
        graph(&[("n", "frag", 0.0), ("anchor", "main", 0.0)]),
        vec![1; W * H],
    );
    host.metas.insert("main".into(), meta());
    host.frames.insert(0, solid(10));
    let done = host
        .frame(&mut s, input(0, plan(vec![place("m", "frag", "n", 0.0)])))
        .unwrap();
    let d = &done.observation.decisions[0];
    assert_eq!(d.canvas_id, "main");
    assert_eq!(
        (d.placement.canvas_id.as_str(), d.placement.x),
        ("main", 16.0)
    );
    assert_eq!(
        s.meta("main").unwrap().bounds,
        rect(16.0, 0.0, W as f64, H as f64)
    );
}

#[test]
fn the_tile_budget_is_raised_to_what_one_frame_paints() {
    let regions = vec![
        region("m", RegionKind::Moving, rect(0.0, 0.0, 320.0, 160.0), 1),
        region("f", RegionKind::Fixed, rect(0.0, 0.0, 10.5, 4.0), 2),
        region("i", RegionKind::Ignore, rect(0.0, 0.0, 3200.0, 3200.0), 3),
    ];
    let s = RenderSession::new(RenderConfig {
        width: 320,
        height: 160,
        factor: 1,
        noise: 0.0,
        regions,
        attachments: Vec::new(),
    });
    let mut cache = TileCache::new(TILE, 1.0).unwrap();
    let event = s.configure_tiles(&mut cache, 1.0).unwrap();
    // (320/16+1)·(160/16+1) + (ceil(10.5/16)+1)·(4/16 ceil +1) + 2; the ignored region does not count.
    let needed = 21 * 11 + 2 * 2 + 2;
    assert_eq!(cache.max_tiles(), needed);
    assert_eq!(event.code, "MEMORY_BUDGET_RAISED");
    let params: Vec<(&str, f64)> = event
        .params
        .iter()
        .filter(|(n, _)| *n != "mb")
        .copied()
        .collect();
    assert_eq!(params, vec![("from", 2.0), ("to", needed as f64)]);
    assert_eq!(
        event.detail,
        Some(Value::Object(vec![
            ("budgetMB", Value::Number(1.0)),
            ("tiles", Value::Number(needed as f64)),
            ("raisedBy", Value::Number((needed - 2) as f64)),
        ]))
    );
    let mut roomy = TileCache::new(TILE, 4096.0).unwrap();
    assert_eq!(s.configure_tiles(&mut roomy, 4096.0), None);
}

// Failure cases: a frame before the first later atlas taking its count; a frame exactly at a start keeping the
// previous count; a region without later atlases changing at all.
#[test]
fn owned_pixels_follow_the_atlas_in_effect() {
    let r = Rect {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 10.0,
    };
    let mut region = region("page", RegionKind::Moving, r, 1);
    assert_eq!(region.owned_at(1_000), 100.0);
    region.owned_pixels = 60.0;
    region.owned_epochs = vec![(30, 100.0), (40, 80.0)];
    assert_eq!(region.owned_at(0), 60.0);
    assert_eq!(region.owned_at(29), 60.0);
    assert_eq!(region.owned_at(30), 100.0);
    assert_eq!(region.owned_at(39), 100.0);
    assert_eq!(region.owned_at(40), 80.0);
}

/// A capture of a tiny frame, for [`PageAtRest`] to hold, its page starting at row `id`.
fn tiny_rest(id: i64) -> lag::Page {
    lag::Page::capture(
        &lag::Shown {
            rgba: &[0; 16],
            width: 2,
            height: 2,
            labels: &[0; 4],
            code: 0,
            region: Rect {
                x: 0.0,
                y: 0.0,
                width: 2.0,
                height: 2.0,
            },
            occlusions: &[],
            noise: 0.0,
        },
        (0, id),
    )
}

// im_1130_b frames 31–32 repeat while the bubbles are still apart: the page a springing region is registered on is a
// frame whose rows stood still for two steps, the last such rest. Failure cases: a frame that stood still for one step
// and then moved taken as the reference; a capture from an earlier rest promoted when the region settles where the
// reference already shows the page; a new rest, elsewhere or where the reference was taken (a link preview may have
// loaded in between), not replacing the reference; a capture taken again on every step of one rest.
#[test]
fn the_page_at_rest_is_a_frame_whose_rows_stood_still_for_two_steps() {
    let mut page = PageAtRest::default();
    let mut captures = 0;
    // Each capture is told apart by the row its page starts at: its number.
    let mut step = |page: &mut PageAtRest, (resting, settled): (bool, bool), y: i64| {
        page.step(resting, settled, (0, y), "c", || {
            captures += 1;
            Some(tiny_rest(captures))
        })
    };
    let at = |page: &PageAtRest| {
        page.reference
            .as_ref()
            .map(|(p, _, r)| (p.1, r.trusted().y0))
    };
    // One still step at 40, then the rows move.
    step(&mut page, (true, false), 40);
    step(&mut page, (false, false), 52);
    assert_eq!(at(&page), None);
    // Two still steps at 0.
    step(&mut page, (true, false), 0);
    step(&mut page, (true, true), 0);
    assert_eq!(at(&page), Some((0, 2)));
    // One still step at 30, a move, and a rest of two steps back at 0.
    step(&mut page, (false, false), 30);
    step(&mut page, (true, false), 30);
    step(&mut page, (false, false), 0);
    step(&mut page, (true, false), 0);
    step(&mut page, (true, true), 0);
    assert_eq!(at(&page), Some((0, 4)));
    // A rest of three steps at 90.
    step(&mut page, (false, false), 90);
    step(&mut page, (true, false), 90);
    step(&mut page, (true, true), 90);
    step(&mut page, (true, true), 90);
    assert_eq!(at(&page), Some((90, 5)));
    // At 40, at 0, at 30, at 0 and at 90: one capture per rest.
    assert_eq!(captures, 5);
}

// springy-thread frames 8–11: rows lag in bands; frame 8 cut a card and put the rows of it the page lacked 10 rows off,
// and frames 9 and 11 lag by less than strips tell apart. Failure cases: the page taking a torn frame; taking the frames
// after it before the region settles; never taking a frame again after a settle whose rest matched nothing on the page
// (springy's last rest starts 45 rows past the page's end).
#[test]
fn the_page_takes_nothing_from_a_torn_frame_until_the_region_settles() {
    let mut page = PageAtRest::default();
    assert!(page.takes(false, false));
    assert!(!page.takes(true, false));
    assert!(!page.takes(false, false));
    assert!(page.takes(false, true));
    assert!(page.takes(false, false));
}

// Review of PR #13: a card the rest showed the top of springs into view, its lower rows on screen for the first time,
// under the scroll indicator. The frame adds those rows to the page; held against the page after that, they matched
// themselves, indicator and all, and were marked consistent. Failure cases: a row the page lacked before the frame marked
// consistent; the indicator marked; the rows the page had, off the indicator, not marked.
#[test]
fn a_tracked_frame_is_held_only_to_what_the_page_had_before_it() {
    use crate::kernels::lag::tests as frames;
    let (w, h) = (frames::W, frames::H);
    let rest = frames::thread();
    let mut page = PageAtRest::default();
    // At rest at scroll 0, the page's rows 0..280: of cell 2 (page rows 270..370), its first 10.
    for settled in [false, true] {
        page.step(true, settled, (0, 0), "c", || {
            Some(frames::page_of(&rest, 0, 0, 280))
        });
    }
    page.tracking = true;
    // At scroll 30 with cell 2 lagging 5 rows: on screen rows 245..345, the rows the page had on 245..255.
    let mut moving = rest.clone();
    moving[2].dy = 5;
    let mut rgba = frames::screen(&moving, 30);
    for y in 0..h {
        for x in w - 5..w - 3 {
            rgba[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[120, 120, 120]);
        }
    }
    let blank = vec![0u8; w * h];
    let shown = frames::shown_at(&rgba, &blank);
    let (_, confirmed) = page.track(&shown, (0, 30), false);
    let mut mask = vec![0u8; w * h];
    lag::mark(&confirmed, w, &mut mask);
    let at = |x: usize, y: usize| mask[y * w + x];
    let lacked: usize = (255..345)
        .map(|y| (0..w).filter(|&x| at(x, y) == 1).count())
        .sum();
    assert_eq!(lacked, 0, "pixels the page lacked marked consistent");
    assert!(
        (255..345).all(|y| at(w - 4, y) == 0),
        "the indicator marked"
    );
    assert!((245..255).all(|y| at(50, y) == 1 && at(w - 4, y) == 0));
    // Cell 1 (page rows 130..250), at its place: on screen rows 100..220.
    assert!((100..220).all(|y| at(50, y) == 1));
}

// Review of PR #13 (second round): a bubble lags 4 rows with one row of background between it and the next bubble,
// which does not lag. Put back, it would leave rows that no row of background can fill, so no piece moves it and the
// frame paints it where it shows it; its rows still matched the page 4 rows lower and were marked consistent, at a
// place that shows other rows of the page. Failure cases: a pixel marked consistent that, where the frame paints it,
// is not the page's; the bubble at its place, or the one a piece moved, not marked.
#[test]
fn a_pixel_is_held_to_the_page_only_where_the_frame_paints_it() {
    use crate::kernels::lag::tests as frames;
    let (w, h) = (frames::W, frames::H);
    let rest = vec![
        frames::cell(36, 80, 1),
        frames::cell(121, 80, 2),
        frames::cell(260, 80, 3),
    ];
    let at_rest = frames::screen(&rest, 0);
    let mut page = PageAtRest::default();
    for settled in [false, true] {
        page.step(true, settled, (0, 0), "c", || {
            Some(frames::page_of(&rest, 0, 0, h as i64))
        });
    }
    page.tracking = true;
    // The first bubble 4 rows low, the third 6.
    let mut moving = rest.clone();
    moving[0].dy = 4;
    moving[2].dy = 6;
    let rgba = frames::screen(&moving, 0);
    let blank = vec![0u8; w * h];
    let shown = frames::shown_at(&rgba, &blank);
    let (pieces, confirmed) = page.track(&shown, (0, 0), false);
    assert!(pieces.iter().all(|p| p.dy == -6), "{pieces:?}");
    assert!(!pieces.is_empty());
    // Painted as render paints it: the mask marked, then moved with the rows.
    let mut mask = vec![0u8; w * h];
    lag::mark(&confirmed, w, &mut mask);
    let rows = lag::source_rows(&pieces, 0, h as i64);
    let size = (w, h);
    let painted = lag::shifted(&rgba, 4, size, (0, w as i64), 0, &rows);
    let mask = lag::shifted(&mask, 1, size, (0, w as i64), 0, &rows);
    let wrong = (0..w * h)
        .filter(|&i| mask[i] == 1 && painted[i * 4..i * 4 + 3] != at_rest[i * 4..i * 4 + 3])
        .count();
    assert_eq!(wrong, 0, "pixels marked consistent that are not the page's");
    let marked = |y: usize| mask[y * w + 50] == 1;
    assert!((121..201).all(marked), "the bubble at its place");
    assert!((260..340).all(marked), "the bubble its piece moved");
}
