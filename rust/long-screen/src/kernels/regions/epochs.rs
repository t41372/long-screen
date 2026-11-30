//! Ownership that changes during a recording without the region moving ([`RegionEpoch`]). A region keeps one screen
//! rect for the whole run, so every rect-relative coordinate (keyframe patches, voting boxes, reveal cells,
//! screen-fixed cells) means the same thing in every frame; what changes from one epoch to the next is which of its
//! pixels it owns, expressed as extra exclusions. A browser's address bar that collapses mid-recording (issue #1) is
//! two epochs: the page owns the bar's lower rows only after the collapse.

use crate::kernels::geometry::Rect;

/// Extra exclusions a region carries from frame `from` on, until the next epoch of the same region starts
/// (`Region.epochs` in the regions row). Before a region's first epoch it has no extra exclusions.
#[derive(Clone, Debug, PartialEq)]
pub struct RegionEpoch {
    pub from: u32,
    pub exclusions: Vec<Rect>,
}

/// The extra exclusions in effect at `frame`: those of the last epoch starting at or before it.
pub fn extra_exclusions(epochs: &[RegionEpoch], frame: u32) -> &[Rect] {
    epochs
        .iter()
        .rev()
        .find(|e| e.from <= frame)
        .map_or(&[], |e| e.exclusions.as_slice())
}

/// A region's exclusions at `frame`: its own, then the extra ones of the epoch in effect.
pub fn exclusions_at(base: &[Rect], epochs: &[RegionEpoch], frame: u32) -> Vec<Rect> {
    base.iter()
        .chain(extra_exclusions(epochs, frame))
        .copied()
        .collect()
}

/// The frames at which any of the regions' ownership may change, ascending and unique, always starting with 0: one
/// atlas per start. Regions without epochs give exactly `[0]`.
pub fn epoch_starts<'a>(epochs: impl IntoIterator<Item = &'a [RegionEpoch]>) -> Vec<u32> {
    let mut starts: Vec<u32> = std::iter::once(0)
        .chain(epochs.into_iter().flatten().map(|e| e.from))
        .collect();
    starts.sort_unstable();
    starts.dedup();
    starts
}

/// The index into [`epoch_starts`] of the epoch `frame` falls in.
pub fn epoch_index(starts: &[u32], frame: u32) -> usize {
    starts.partition_point(|&s| s <= frame).saturating_sub(1)
}

/// A top band that collapses once during the recording and stays collapsed: before frame `from` it reached down
/// to native row `tall`, from then on only to `short`, and the page shows in between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Collapse {
    pub from: u32,
    pub tall: f64,
    pub short: f64,
}

/// Frames on each side of a collapse, at least: a band must hold its height for a while to be told from noise.
const COLLAPSE_SEGMENT: usize = 8;
/// The smallest collapse, in native pixels: about one line of text.
const COLLAPSE_STEP: f64 = 16.0;
/// Share of the frames after the collapse that must show the page above the band's old edge.
const COLLAPSE_OPEN: f64 = 0.6;

/// How many times each value up to a bound occurs, as values come and go one at a time (a Fenwick tree): a quantile
/// and a count below a value in a few steps, so a split that moves on by one frame costs that, not a sort of the series.
struct Counts {
    /// Index `v + 1` sums the counts of a run of values ending at `v`.
    tree: Vec<u32>,
    len: usize,
}

impl Counts {
    /// No values yet, of at most `max`.
    fn new(max: u32) -> Self {
        Counts {
            tree: vec![0; max as usize + 2],
            len: 0,
        }
    }

    fn len(&self) -> usize {
        self.len
    }

    /// Adds `v` once (`n` 1) or takes it out once (`n` −1).
    fn add(&mut self, v: u32, n: i32) {
        let mut i = v as usize + 1;
        while i < self.tree.len() {
            self.tree[i] = self.tree[i].wrapping_add_signed(n);
            i += i & i.wrapping_neg();
        }
        self.len = self.len.wrapping_add_signed(n as isize);
    }

    /// How many values are below `v`.
    fn below(&self, v: u32) -> usize {
        let mut i = (v as usize).min(self.tree.len() - 1);
        let mut sum = 0;
        while i > 0 {
            sum += self.tree[i] as usize;
            i &= i - 1;
        }
        sum
    }

    /// The `q` quantile of at least one value: the value at index ⌊(len − 1)·q⌋ with the values sorted.
    fn quantile(&self, q: f64) -> u32 {
        let mut rest = ((self.len - 1) as f64 * q).floor() as usize;
        // The most values from 0 up that come to no more than `rest`: the next one is the quantile.
        let mut at = 0;
        let mut step = (self.tree.len() - 1).next_power_of_two();
        while step > 0 {
            if at + step < self.tree.len() && self.tree[at + step] as usize <= rest {
                at += step;
                rest -= self.tree[at] as usize;
            }
            step >>= 1;
        }
        at as u32
    }
}

/// Finds a top band that collapses once, from the first row where the moving page started in each frame (`series`:
/// consecutive informative frames, that row and the lowest row above it that stayed put, in analysis rows;
/// `Learner::last_top_moving`, `last_top_fixed`). While the band is tall, nothing moves above its edge: the 5th
/// percentile of the starting row over the frames before the split is the band's edge (blank page rows only ever push
/// the starting row further down, never up). Blank page rows under a bar that never changes do the same, so the band's
/// edge must also stay put on screen: the 95th percentile of the rows that stayed put before the split must be within
/// `COLLAPSE_STEP` of the edge (review f1: a 64 px blank margin under a 48 px bar while the view pans read as a band to
/// row 128, with the bar's text ending at row 29). After the collapse the
/// page shows above that edge in most frames, and the 10th percentile of the starting row afterwards is the new,
/// shorter edge. The split is the one after which the most frames show the page above the old edge, moved on to the
/// first frame that does; the step must be at least `COLLAPSE_STEP` native pixels, each side at least
/// `COLLAPSE_SEGMENT` frames and a tenth of the series, and at least `COLLAPSE_OPEN` of the frames after it must show
/// the page above the old edge.
///
/// A band that grows (a page header pinning under the status bar, new_ip_4 at its 70th informative frame, 37 → 75
/// analysis rows) is not a collapse, and neither is a series whose starting row keeps falling to the top of the
/// region in the frames before any split (the translucent bars and page headers of new_ip_1, new_ip_3 and pub_6,
/// where it ranges over 2–130 rows): their 5th percentile leaves no room for a step.
pub fn band_collapse(series: &[(u32, u32, Option<u32>)], factor: u32) -> Option<Collapse> {
    let n = series.len();
    let segment = COLLAPSE_SEGMENT.max(n / 10);
    if n < 2 * segment {
        return None;
    }
    let f = factor.max(1) as f64;
    let step = (COLLAPSE_STEP / f).ceil() as u32;
    // The rows before and after the split, and the fixed edges before it, counted as the split moves on.
    let max = series
        .iter()
        .map(|s| s.1.max(s.2.unwrap_or(0)))
        .max()
        .unwrap_or(0);
    let (mut before, mut after, mut edges) = (Counts::new(max), Counts::new(max), Counts::new(max));
    for (i, s) in series.iter().enumerate() {
        if i < segment {
            before.add(s.1, 1);
            if let Some(e) = s.2 {
                edges.add(e, 1);
            }
        } else {
            after.add(s.1, 1);
        }
    }
    let mut best: Option<(f64, usize, u32, u32)> = None;
    for k in segment..=n - segment {
        if k > segment {
            let s = series[k - 1];
            before.add(s.1, 1);
            after.add(s.1, -1);
            if let Some(e) = s.2 {
                edges.add(e, 1);
            }
        }
        let tall = before.quantile(0.05);
        if edges.len() == 0 || edges.quantile(0.95) + step < tall {
            continue;
        }
        // The frames after the split that show the page above the old edge: `m + 1 < tall`.
        let open = after.below(tall.saturating_sub(1)) as f64 / after.len() as f64;
        let short = after.quantile(0.10);
        if tall < short + step || open < COLLAPSE_OPEN {
            continue;
        }
        if best.is_none_or(|b| open > b.0) {
            best = Some((open, k, tall, short));
        }
    }
    let (_, k, tall, short) = best?;
    // The collapse starts with the first frame that shows the page above the old edge, not a few frames before it.
    let k = k + series[k..].iter().position(|s| s.1 + 1 < tall)?;
    (n - k >= segment).then(|| Collapse {
        from: series[k].0,
        tall: tall as f64 * f,
        short: short as f64 * f,
    })
}

/// Gives a layout the collapse as epochs: the top band (the full-width fixed region along the top) reaches down to
/// the tall edge and, from the collapse on, no longer owns the rows between the two edges; the main moving region
/// (the largest) gives those rows up before the collapse and takes them from it on. Its rect is unchanged when it
/// already reaches up to the short edge; otherwise nothing is done, as the page would need a new rect.
pub fn apply_collapse(regions: &mut [super::RegionOut], c: Collapse, native_width: f64) {
    let area = |r: &super::RegionOut| r.rect.width * r.rect.height;
    let Some(main) = (0..regions.len())
        .filter(|&i| regions[i].kind == super::Kind::Moving)
        .max_by(|&a, &b| area(&regions[a]).total_cmp(&area(&regions[b])))
    else {
        return;
    };
    let Some(band) = (0..regions.len()).find(|&i| {
        let r = &regions[i];
        r.kind == super::Kind::Fixed && r.rect.y <= 0.0 && r.rect.width >= native_width
    }) else {
        return;
    };
    let page = regions[main].rect;
    if page.y > c.short || c.tall > page.y + page.height {
        return;
    }
    let rows = |top: f64, bottom: f64, x: f64, width: f64| Rect {
        x,
        y: top,
        width,
        height: bottom - top,
    };
    {
        let b = &mut regions[band];
        b.rect.height = b.rect.height.max(c.tall);
        if let Some(crop) = b.crop.as_mut() {
            crop.height = crop.height.max(c.tall);
        }
        b.epochs = vec![RegionEpoch {
            from: c.from,
            exclusions: vec![rows(c.short, c.tall, 0.0, native_width)],
        }];
    }
    let m = &mut regions[main];
    let before = rows(page.y, c.tall, page.x, page.width);
    let after = (c.short > page.y).then(|| rows(page.y, c.short, page.x, page.width));
    m.epochs = vec![
        RegionEpoch {
            from: 0,
            exclusions: vec![before],
        },
        RegionEpoch {
            from: c.from,
            exclusions: after.into_iter().collect(),
        },
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(y: f64, height: f64) -> Rect {
        Rect {
            x: 0.0,
            y,
            width: 100.0,
            height,
        }
    }

    // Failure cases: a frame before the first epoch picking up its exclusions; a frame exactly at an epoch's start
    // keeping the previous one; a later epoch not replacing an earlier one; an epoch with no exclusions failing to
    // clear them; the region's own exclusions dropped or reordered; starts out of order, duplicated or missing 0;
    // a frame past the last start mapped past the end.
    #[test]
    fn exclusions_follow_the_epoch_in_effect() {
        let own = [rect(0.0, 5.0)];
        let epochs = [
            RegionEpoch {
                from: 10,
                exclusions: vec![rect(20.0, 4.0)],
            },
            RegionEpoch {
                from: 30,
                exclusions: Vec::new(),
            },
        ];
        assert_eq!(exclusions_at(&own, &epochs, 0), vec![own[0]]);
        assert_eq!(exclusions_at(&own, &epochs, 9), vec![own[0]]);
        assert_eq!(
            exclusions_at(&own, &epochs, 10),
            vec![own[0], rect(20.0, 4.0)]
        );
        assert_eq!(
            exclusions_at(&own, &epochs, 29),
            vec![own[0], rect(20.0, 4.0)]
        );
        assert_eq!(exclusions_at(&own, &epochs, 30), vec![own[0]]);
        assert_eq!(exclusions_at(&own, &[], 1_000), vec![own[0]]);
    }

    #[test]
    fn starts_are_sorted_unique_and_begin_at_zero() {
        let a = [
            RegionEpoch {
                from: 30,
                exclusions: Vec::new(),
            },
            RegionEpoch {
                from: 0,
                exclusions: Vec::new(),
            },
        ];
        let b = [RegionEpoch {
            from: 30,
            exclusions: Vec::new(),
        }];
        let starts = epoch_starts([&a[..], &b[..], &[][..]]);
        assert_eq!(starts, vec![0, 30]);
        assert_eq!(epoch_starts([&[][..]]), vec![0]);
        assert_eq!(epoch_index(&starts, 0), 0);
        assert_eq!(epoch_index(&starts, 29), 0);
        assert_eq!(epoch_index(&starts, 30), 1);
        assert_eq!(epoch_index(&starts, u32::MAX), 1);
        assert_eq!(epoch_index(&[0], 7), 0);
    }

    /// Frames at each `(count, level)`: the page starts at `level`, and a bar's edge stays put right above it.
    fn frames(levels: &[(usize, u32)]) -> Vec<(u32, u32, Option<u32>)> {
        let mut out = Vec::new();
        for &(n, level) in levels {
            for i in 0..n {
                // Blank page rows push the starting row down by a few rows now and then, never up.
                let gap = [0, 0, 3, 0, 9, 0, 1, 0, 0, 22][i % 10];
                out.push((out.len() as u32, level + gap, level.checked_sub(1)));
            }
        }
        out
    }

    // Failure cases: a band that holds (new_ip_8: 58-59 rows throughout); one that grows (new_ip_4, 37 then 75);
    // a starting row that falls to the region's top now and then before any split (new_ip_1, pub_6, new_ip_3); a
    // step under one text line; a collapse too close to either end; a collapse after which the page rarely shows
    // above the old edge. And the case itself: toolbar-collapse's 96 → 48 at frame 30, at factor 1 and at 4.
    #[test]
    fn a_band_collapses_only_by_a_clear_lasting_step() {
        assert_eq!(band_collapse(&frames(&[(200, 58)]), 5), None);
        assert_eq!(band_collapse(&frames(&[(70, 37), (130, 75)]), 5), None);
        let mut noisy = frames(&[(30, 96), (20, 48)]);
        for (i, s) in noisy.iter_mut().enumerate() {
            if i % 7 == 3 {
                s.1 = 4;
            }
        }
        assert_eq!(band_collapse(&noisy, 1), None);
        assert_eq!(band_collapse(&frames(&[(30, 96), (20, 86)]), 1), None);
        assert_eq!(band_collapse(&frames(&[(5, 96), (45, 48)]), 1), None);
        assert_eq!(band_collapse(&frames(&[(45, 96), (5, 48)]), 1), None);
        let mut closed = frames(&[(30, 96), (20, 48)]);
        for s in closed.iter_mut().skip(30).step_by(2) {
            s.1 = 120;
        }
        assert_eq!(band_collapse(&closed, 1), None);
        assert_eq!(
            band_collapse(&frames(&[(30, 96), (20, 48)]), 1),
            Some(Collapse {
                from: 30,
                tall: 96.0,
                short: 48.0
            })
        );
        assert_eq!(
            band_collapse(&frames(&[(30, 24), (20, 12)]), 4),
            Some(Collapse {
                from: 30,
                tall: 96.0,
                short: 48.0
            })
        );
    }

    // Failure cases (review f1, scenarios margin-under-bar and pan-under-bar): the view pans along the top under a bar
    // that never changes, so the page starts lower than the bar's edge (a 64 px blank margin: row 128 against the
    // bar's text ending at 29; no margin, the page's own blank top rows: 73 against 29) and nothing stays put just
    // above where it starts. Once the page scrolls it starts right under the bar, and the margin read as a taller bar
    // collapsing gave the page's top rows to the bar.
    #[test]
    fn a_blank_page_margin_under_a_bar_is_not_a_collapsing_band() {
        let measured = |tall: u32, short: u32| -> Vec<(u32, u32, Option<u32>)> {
            (0..80u32)
                .map(|i| {
                    if i < 30 {
                        (i, tall, Some(29))
                    } else {
                        (i, short, Some(short - 1))
                    }
                })
                .collect()
        };
        assert_eq!(band_collapse(&measured(128, 48), 1), None);
        assert_eq!(band_collapse(&measured(73, 48), 1), None);
        // A band without anything that stays put above the page is no evidence of a bar either.
        let blank: Vec<_> = frames(&[(30, 96), (20, 48)])
            .into_iter()
            .map(|(f, m, _)| (f, m, None))
            .collect();
        assert_eq!(band_collapse(&blank, 1), None);
    }

    /// A seeded xorshift, for series the tests make up.
    fn random(seed: u64) -> impl FnMut(u32) -> u32 {
        let mut s = seed | 1;
        move |n| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % n as u64) as u32
        }
    }

    // Failure cases: the quantile's index off by one (it is ⌊(len − 1)·q⌋ of the values sorted); a count below a
    // value counting the value itself, or wrapping below 0; a value taken out still counted; the largest value, or a
    // single one, out of reach.
    #[test]
    fn counts_give_the_quantiles_and_the_counts_below_a_sort_gives() {
        let mut next = random(7);
        for round in 0..200 {
            let max = 1 + next(300);
            let mut counts = Counts::new(max);
            let mut values: Vec<u32> = Vec::new();
            for _ in 0..1 + next(60) {
                let v = next(max + 1);
                counts.add(v, 1);
                values.push(v);
            }
            // Take some back out.
            for _ in 0..next(values.len() as u32) {
                let v = values.swap_remove(next(values.len() as u32) as usize);
                counts.add(v, -1);
            }
            if values.is_empty() {
                continue;
            }
            let mut sorted = values.clone();
            sorted.sort_unstable();
            assert_eq!(counts.len(), sorted.len());
            for q in [0.0, 0.05, 0.10, 0.5, 0.95, 1.0] {
                let at = ((sorted.len() - 1) as f64 * q).floor() as usize;
                assert_eq!(counts.quantile(q), sorted[at], "round {round}, q {q}");
            }
            for v in [0, 1, max / 2, max, max + 1] {
                let below = sorted.iter().filter(|&&s| s < v).count();
                assert_eq!(counts.below(v), below, "round {round}, below {v}");
            }
        }
    }

    /// [`band_collapse`] as it was written first, sorting both sides of every split: what the incremental counts must
    /// give.
    fn band_collapse_sorted(series: &[(u32, u32, Option<u32>)], factor: u32) -> Option<Collapse> {
        fn quantile(values: &mut [u32], q: f64) -> u32 {
            values.sort_unstable();
            values[((values.len() - 1) as f64 * q).floor() as usize]
        }
        let n = series.len();
        let segment = COLLAPSE_SEGMENT.max(n / 10);
        if n < 2 * segment {
            return None;
        }
        let f = factor.max(1) as f64;
        let step = (COLLAPSE_STEP / f).ceil() as u32;
        let mut best: Option<(f64, usize, u32, u32)> = None;
        for k in segment..=n - segment {
            let mut before: Vec<u32> = series[..k].iter().map(|s| s.1).collect();
            let mut after: Vec<u32> = series[k..].iter().map(|s| s.1).collect();
            let tall = quantile(&mut before, 0.05);
            let mut edges: Vec<u32> = series[..k].iter().filter_map(|s| s.2).collect();
            if edges.is_empty() || quantile(&mut edges, 0.95) + step < tall {
                continue;
            }
            let open = after.iter().filter(|&&m| m + 1 < tall).count() as f64 / after.len() as f64;
            let short = quantile(&mut after, 0.10);
            if tall < short + step || open < COLLAPSE_OPEN {
                continue;
            }
            if best.is_none_or(|b| open > b.0) {
                best = Some((open, k, tall, short));
            }
        }
        let (_, k, tall, short) = best?;
        let k = k + series[k..].iter().position(|s| s.1 + 1 < tall)?;
        (n - k >= segment).then(|| Collapse {
            from: series[k].0,
            tall: tall as f64 * f,
            short: short as f64 * f,
        })
    }

    // Review of PR #13: every split copied and sorted both sides of the series, so a recording twice as long took four
    // times as long (36,000 informative frames, ten minutes at 60 fps: 2.9 s natively). Failure cases for the counts
    // that replace the sorts: a split, a quantile or the share of frames above the edge that differs from the sorts'
    // on bands that collapse, that hold, that grow, with and without a fixed edge, at rows 0 and 1 (where `m + 1 <
    // tall` admits nothing), and at factors 1 and 4.
    #[test]
    fn a_collapse_is_found_where_sorting_every_split_finds_it() {
        let mut next = random(11);
        let mut found = 0;
        for round in 0..400 {
            let n = 20 + next(300) as usize;
            let at = n / 4 + next(n as u32 / 2) as usize;
            let (tall, short) = (next(140), next(140));
            let (noise, edge) = (next(12), next(4));
            let series: Vec<(u32, u32, Option<u32>)> = (0..n)
                .map(|i| {
                    let level = if i < at { tall } else { short };
                    let m = if next(10) == 0 {
                        next(160)
                    } else {
                        level + next(noise + 1)
                    };
                    let e = match edge {
                        0 => None,
                        1 => Some(next(160)),
                        _ => level.checked_sub(1 + next(3)),
                    };
                    (i as u32, m, e)
                })
                .collect();
            for factor in [1, 4] {
                let expected = band_collapse_sorted(&series, factor);
                found += expected.is_some() as u32;
                assert_eq!(band_collapse(&series, factor), expected, "round {round}");
            }
        }
        // Enough of the made-up bands collapse for the comparison to mean something.
        assert!(found > 40, "{found}");
    }

    fn region(kind: super::super::Kind, rect: Rect) -> super::super::RegionOut {
        super::super::RegionOut {
            id: String::new(),
            name: String::new(),
            kind,
            rect,
            cells: None,
            mask: None,
            mask_width: 0,
            mask_height: 0,
            manual: false,
            unassigned: false,
            exclusions: Vec::new(),
            crop: Some(rect),
            solid: true,
            factor: 1,
            band_side: None,
            epochs: Vec::new(),
            sticky: Vec::new(),
            until: None,
        }
    }

    // Failure cases for giving a layout the collapse: no full-width band along the top to hand the rows to; a page
    // that starts below the short edge (it would need a new rect); a page that ends above the tall edge; the band
    // or the page left without the epochs, or the band not reaching the tall edge.
    #[test]
    fn a_collapse_moves_the_rows_between_the_band_and_the_page() {
        use super::super::Kind::{Fixed, Moving};
        let at = |x: f64, y: f64, width: f64, height: f64| Rect {
            x,
            y,
            width,
            height,
        };
        let c = Collapse {
            from: 30,
            tall: 96.0,
            short: 48.0,
        };
        let mut no_band = vec![
            region(Moving, at(0.0, 18.0, 640.0, 430.0)),
            region(Fixed, at(0.0, 0.0, 20.0, 18.0)),
        ];
        apply_collapse(&mut no_band, c, 640.0);
        assert!(no_band.iter().all(|r| r.epochs.is_empty()));
        let mut low_page = vec![
            region(Moving, at(0.0, 60.0, 640.0, 388.0)),
            region(Fixed, at(0.0, 0.0, 640.0, 18.0)),
        ];
        apply_collapse(&mut low_page, c, 640.0);
        assert!(low_page.iter().all(|r| r.epochs.is_empty()));
        let mut layout = vec![
            region(Moving, at(20.0, 18.0, 620.0, 430.0)),
            region(Fixed, at(0.0, 0.0, 640.0, 18.0)),
            region(Fixed, at(0.0, 18.0, 20.0, 430.0)),
        ];
        apply_collapse(&mut layout, c, 640.0);
        assert_eq!(layout[1].rect.height, 96.0);
        assert_eq!(layout[1].crop.unwrap().height, 96.0);
        assert_eq!(
            layout[1].epochs,
            vec![RegionEpoch {
                from: 30,
                exclusions: vec![at(0.0, 48.0, 640.0, 48.0)]
            }]
        );
        assert_eq!(
            layout[0].epochs,
            vec![
                RegionEpoch {
                    from: 0,
                    exclusions: vec![at(20.0, 18.0, 620.0, 78.0)]
                },
                RegionEpoch {
                    from: 30,
                    exclusions: vec![at(20.0, 18.0, 620.0, 30.0)]
                }
            ]
        );
        assert!(layout[2].epochs.is_empty());
    }
}
