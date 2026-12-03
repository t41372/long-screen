use super::*;

pub(crate) const W: usize = 200;
pub(crate) const H: usize = 400;

/// A cell of the page: rows `top..top + rows` of the page, drawn `dy` rows lower on screen than the page puts it.
#[derive(Clone, Copy)]
pub(crate) struct Cell {
    top: i64,
    rows: i64,
    seed: u32,
    pub(crate) dy: i64,
    /// Rows after which the texture repeats (0: never).
    period: i64,
    /// Rows of the cell drawn as one flat fill instead of texture (a stretch of a bubble with no text).
    plain: (i64, i64),
    /// A bubble's fill, a few levels off the white page: the cell is drawn as lines of text on it, six rows of
    /// texture in every twelve.
    fill: Option<u8>,
    /// From this row of the cell on, the texture of another seed (the content changed): (row, seed), seed 0 for none.
    changed: (i64, u32),
    /// Screen columns the cell is drawn in: a timestamp's few glyphs on the page.
    columns: (i64, i64),
    /// Drawn as lines of blurred text: luma that changes a little from one row to the next, so the cost of a match
    /// grows a little with each row off.
    blurred: bool,
}

pub(crate) fn cell(top: i64, rows: i64, seed: u32) -> Cell {
    Cell {
        top,
        rows,
        seed,
        dy: 0,
        period: 0,
        plain: (0, 0),
        fill: None,
        changed: (0, 0),
        columns: (10, W as i64 - 10),
        blurred: false,
    }
}

/// Texture of a cell: seeded noise, distinct at every row.
fn texel(seed: u32, x: i64, y: i64) -> u8 {
    let mut v = seed ^ (x as u32).wrapping_mul(0x9E37_79B9) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    (v & 0xFF) as u8
}

/// The screen with the page scrolled to `scroll` (page row `scroll` at screen row 0), white between cells.
pub(crate) fn screen(cells: &[Cell], scroll: i64) -> Vec<u8> {
    let mut rgba = vec![255u8; W * H * 4];
    for c in cells {
        for row in 0..c.rows {
            let y = c.top + row - scroll + c.dy;
            if y < 0 || y >= H as i64 {
                continue;
            }
            for x in c.columns.0..c.columns.1 {
                let seed = if c.changed.1 != 0 && row >= c.changed.0 {
                    c.changed.1
                } else {
                    c.seed
                };
                let v = texel(seed, x, if c.period > 0 { row % c.period } else { row });
                let i = (y as usize * W + x as usize) * 4;
                let px = match c.fill {
                    _ if row >= c.plain.0 && row < c.plain.1 => [90, 140, 200],
                    _ if c.blurred => {
                        // Lines 20 rows apart, each column's phase its own, 40..200.
                        let phase = texel(c.seed, x, 0) as f64 / 256.0;
                        let l = (120.0
                            + 80.0
                                * libm::sin(core::f64::consts::TAU * (row as f64 / 20.0 + phase)))
                            as u8;
                        [l, l, l]
                    }
                    Some(f) if row % 12 >= 6 || !(20..W as i64 - 60).contains(&x) => [f, f, f],
                    _ => [v, v / 2, 255 - v],
                };
                rgba[i..i + 3].copy_from_slice(&px);
            }
        }
    }
    rgba
}

fn region() -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: W as f64,
        height: H as f64,
    }
}

fn measure(previous: &[u8], current: &[u8], step: i64) -> Vec<Strip> {
    measure_with(previous, current, step, &[], &[], &[], 0)
}

fn measure_with(
    previous: &[u8],
    current: &[u8],
    step: i64,
    previous_occlusions: &[Rect],
    current_occlusions: &[Rect],
    labels: &[u8],
    code: u8,
) -> Vec<Strip> {
    let blank = vec![0u8; W * H];
    strips(
        &Pair {
            previous,
            current,
            width: W,
            height: H,
            labels: if labels.is_empty() { &blank } else { labels },
            code,
            region: region(),
            previous_occlusions,
            current_occlusions,
            step: (0, step),
            noise: 0.0,
            skip: 0,
        },
        Measure::Offsets,
    )
}

/// The measured offsets of the strips lying wholly inside screen rows `from..to`.
fn offsets(strips: &[Strip], from: i64, to: i64) -> Vec<Option<i32>> {
    strips
        .iter()
        .filter(|s| s.top >= from && s.top + s.rows <= to)
        .map(|s| s.dy)
        .collect()
}

pub(crate) fn thread() -> Vec<Cell> {
    vec![
        cell(20, 90, 1),
        cell(130, 120, 2),
        cell(270, 100, 3),
        cell(390, 110, 4),
        cell(520, 90, 5),
    ]
}

#[test]
fn a_rigid_step_measures_every_strip_at_the_step() {
    let cells = thread();
    let (previous, current) = (screen(&cells, 40), screen(&cells, 52));
    let strips = measure(&previous, &current, 12);
    assert!(strips.iter().filter(|s| s.dy.is_some()).count() >= 10);
    assert!(strips.iter().all(|s| s.dy.is_none_or(|d| d == 0)));
    assert!(!springing(&strips));
}

#[test]
fn cells_that_lag_measure_their_own_offsets() {
    let mut cells = thread();
    let previous = screen(&cells, 40);
    // The second cell trails the scroll by 9 rows; the fourth by 4.
    cells[1].dy = 9;
    cells[3].dy = 4;
    let current = screen(&cells, 52);
    let strips = measure(&previous, &current, 12);
    // Cell 1 sits at screen rows 87..207, cell 2 at 218..318, cell 3 at 342..400 (cut by the screen's bottom; its last
    // eight rows were below the previous frame's).
    assert!(
        offsets(&strips, 88, 206).iter().all(|d| *d == Some(-9)),
        "{strips:?}"
    );
    assert!(
        offsets(&strips, 218, 318).iter().all(|d| *d == Some(0)),
        "{strips:?}"
    );
    assert!(
        offsets(&strips, 344, 392).iter().all(|d| *d == Some(-4)),
        "{strips:?}"
    );
    assert_eq!(offsets(&strips, 392, 400), [None]);
    assert!(springing(&strips));
}

#[test]
fn a_step_the_poses_got_wrong_is_one_offset_everywhere() {
    let cells = thread();
    let (previous, current) = (screen(&cells, 40), screen(&cells, 57));
    let strips = measure(&previous, &current, 12);
    assert!(strips.iter().filter(|s| s.dy.is_some()).count() >= 10);
    assert!(
        strips.iter().all(|s| s.dy.is_none_or(|d| d == 5)),
        "{strips:?}"
    );
    assert!(!springing(&strips));
}

#[test]
fn a_part_that_stood_still_on_screen_is_not_measured() {
    // A bar inside the region keeps screen rows 0..30 while the page scrolls by 20.
    let page = thread();
    let mut previous = screen(&page, 40);
    let mut current = screen(&page, 60);
    let bar = [cell(0, 30, 9)];
    let bar_pixels = screen(&bar, 0);
    previous[..W * 30 * 4].copy_from_slice(&bar_pixels[..W * 30 * 4]);
    current[..W * 30 * 4].copy_from_slice(&bar_pixels[..W * 30 * 4]);
    let strips = measure(&previous, &current, 20);
    assert!(
        offsets(&strips, 0, 30).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
    assert!(!springing(&strips));
}

#[test]
fn changed_content_is_not_measured() {
    let mut cells = thread();
    let previous = screen(&cells, 40);
    cells[1].seed = 77;
    let current = screen(&cells, 52);
    let strips = measure(&previous, &current, 12);
    assert!(
        offsets(&strips, 80, 205).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
    assert!(!springing(&strips));
}

#[test]
fn occluded_rows_are_not_measured() {
    let mut cells = thread();
    let previous = screen(&cells, 40);
    cells[1].dy = 9;
    let current = screen(&cells, 52);
    let cover = [Rect {
        x: 0.0,
        y: 80.0,
        width: W as f64,
        height: 150.0,
    }];
    let strips = measure_with(&previous, &current, 12, &[], &cover, &[], 0);
    assert!(
        offsets(&strips, 88, 224).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
    assert!(!springing(&strips));
    // Covered in the previous frame instead: the rows the strips would be compared with are gone.
    let cover = [Rect {
        x: 0.0,
        y: 80.0,
        width: W as f64,
        height: 170.0,
    }];
    let strips = measure_with(&previous, &current, 12, &cover, &[], &[], 0);
    assert!(
        offsets(&strips, 88, 224).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
}

#[test]
fn repeated_rows_are_ambiguous() {
    // A cell of identical stripes, 6 rows apart, lagging by 9: every offset 6 apart fits as well.
    let mut previous = vec![255u8; W * H * 4];
    let mut current = vec![255u8; W * H * 4];
    let stripes = |rgba: &mut [u8], scroll: i64, dy: i64| {
        for row in 0..240i64 {
            let y = 60 + row - scroll + dy;
            if (0..H as i64).contains(&y) && row % 6 < 2 {
                for x in 10..W - 10 {
                    rgba[(y as usize * W + x) * 4..][..3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
    };
    stripes(&mut previous, 0, 0);
    stripes(&mut current, 12, 9);
    let strips = measure(&previous, &current, 12);
    // Only where the stripes begin or end does one offset fit.
    assert!(
        offsets(&strips, 80, 280).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
    assert!(!springing(&strips));
}

#[test]
fn rows_scrolled_in_from_outside_the_region_are_not_measured() {
    let cells = thread();
    let (previous, current) = (screen(&cells, 40), screen(&cells, 120));
    let strips = measure(&previous, &current, 80);
    // Screen rows 320.. show page rows 440.., which the previous frame (page rows 40..440) did not show.
    assert!(
        offsets(&strips, 330, 400).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
}

#[test]
fn pixels_of_another_region_are_not_compared() {
    let mut cells = thread();
    let mut previous = screen(&cells, 40);
    cells[1].dy = 9;
    let mut current = screen(&cells, 52);
    // Columns 0..60 belong to another region, whose content changes completely.
    let mut labels = vec![1u8; W * H];
    for y in 0..H {
        for x in 0..60 {
            labels[y * W + x] = 2;
            let i = (y * W + x) * 4;
            previous[i..i + 3].copy_from_slice(&[(x * 3) as u8, y as u8, 7]);
            current[i..i + 3].copy_from_slice(&[y as u8, (x * 5) as u8, 200]);
        }
    }
    let strips = measure_with(&previous, &current, 12, &[], &[], &labels, 1);
    assert!(
        offsets(&strips, 88, 206).iter().all(|d| *d == Some(-9)),
        "{strips:?}"
    );
    assert!(springing(&strips));
}

#[test]
fn a_zoom_is_not_a_lag() {
    // The page magnified by 6 % about the screen's centre: rows away from the centre move by up to 12 rows, but their
    // columns move too, so no strip matches at the poses' horizontal step.
    let cells = thread();
    let previous = screen(&cells, 40);
    let mut current = vec![255u8; W * H * 4];
    for y in 0..H {
        for x in 0..W {
            let sx = ((x as f64 - W as f64 / 2.0) / 1.06 + W as f64 / 2.0).round() as usize;
            let sy = ((y as f64 - H as f64 / 2.0) / 1.06 + H as f64 / 2.0).round() as usize;
            if sx < W && sy < H {
                current[(y * W + x) * 4..][..4]
                    .copy_from_slice(&previous[(sy * W + sx) * 4..][..4]);
            }
        }
    }
    let strips = measure(&previous, &current, 0);
    assert!(!springing(&strips), "{strips:?}");
}

#[test]
fn a_flat_strip_is_not_measured() {
    let cells = [cell(0, 90, 1), cell(300, 100, 3)];
    let (previous, current) = (screen(&cells, 0), screen(&cells, 12));
    let strips = measure(&previous, &current, 12);
    // Screen rows 100..280 are white in both frames.
    assert!(
        offsets(&strips, 100, 280).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
}

#[test]
fn strip_and_search_sizes_follow_the_region() {
    assert_eq!(strip_rows(2223.0), 35);
    assert_eq!(strip_rows(300.0), 8);
    assert_eq!(search_rows(2223.0), 93);
    assert_eq!(search_rows(60.0), 8);
}

/// A strip measured at `dy`, or a blank one.
fn strip(dy: Option<i32>) -> Strip {
    Strip {
        top: 0,
        rows: 8,
        structured: dy.is_some(),
        dy,
        searched: false,
    }
}

fn piece(dy: i32) -> [Strip; 3] {
    [strip(Some(dy)); 3]
}

#[test]
fn rows_out_of_place_stay_so_until_nothing_moved_for_two_steps() {
    let apart = [piece(0), piece(-9), piece(0)].concat();
    let together = [piece(0), piece(0), [strip(None); 3]].concat();
    let mut s = Springs::default();
    s.observe(1, (0, 12), &together);
    assert!(!s.deformed);
    s.observe(2, (0, 12), &apart);
    assert!(s.deformed);
    // Moving together keeps the distances the rows were pulled to.
    s.observe(3, (0, 12), &together);
    assert!(s.deformed);
    // One repeated frame in the middle of a flick, then motion again.
    s.observe(4, (0, 0), &together);
    assert!(s.deformed);
    s.observe(5, (0, 30), &together);
    assert!(s.deformed);
    // A pose that did not move while some strips did is not still: it starts over.
    s.observe(6, (0, 0), &together);
    s.observe(7, (0, 0), &[piece(0), piece(3)].concat());
    assert!(s.deformed);
    // Two still steps in a row, the second a repeated frame.
    s.observe(8, (0, 0), &together);
    assert!(s.deformed);
    s.rest(9);
    assert!(!s.deformed);
}

#[test]
fn a_piece_moves_apart_only_as_a_run_of_strips() {
    // One strip off the step, or two pieces at one offset, is not a spring; pieces apart in more than one place are.
    let lone = [piece(0).as_slice(), &[strip(Some(7))], &piece(0)].concat();
    assert!(!springing(&lone));
    let gapped = [
        piece(0).as_slice(),
        &[strip(Some(7)), strip(Some(7)), strip(None), strip(Some(7))],
    ]
    .concat();
    assert!(!springing(&gapped));
    assert!(!springing(&[piece(4), piece(4)].concat()));
    assert!(springing(
        &[piece(4).as_slice(), &[strip(None)], &piece(6), &piece(4)].concat()
    ));
    assert!(!springing(&[piece(4), piece(5)].concat()));
}

#[test]
fn a_piece_that_could_be_matched_and_was_not_keeps_the_step_from_being_still() {
    let unmatched = Strip {
        structured: true,
        ..strip(None)
    };
    let blank = strip(None);
    assert!(still(
        (0, 0),
        &[piece(0).as_slice(), &[unmatched, unmatched], &piece(0)].concat()
    ));
    assert!(!still(
        (0, 0),
        &[piece(0).as_slice(), &[unmatched; 3], &piece(0)].concat()
    ));
    assert!(still(
        (0, 0),
        &[piece(0).as_slice(), &[blank; 5], &piece(0)].concat()
    ));
    assert!(!still(
        (0, 0),
        &[piece(0).as_slice(), &[strip(Some(1))]].concat()
    ));
    assert!(!still((0, 3), &piece(0)));
}

#[test]
fn fewer_strips_than_a_piece_off_the_step_are_not_searched() {
    // A cell two strips tall (16 rows, screen rows 88..104 in the current frame) trails by 9: it cannot be a piece of the
    // page, so it is left unmeasured.
    let mut cells = vec![cell(20, 90, 1), cell(131, 16, 2), cell(160, 200, 3)];
    let previous = screen(&cells, 40);
    cells[1].dy = 9;
    let current = screen(&cells, 52);
    let strips = measure(&previous, &current, 12);
    assert!(
        offsets(&strips, 88, 104).iter().all(|d| d.is_none()),
        "{strips:?}"
    );
    assert!(!springing(&strips));
}

#[test]
fn a_step_measured_at_the_step_only_is_not_searched() {
    let mut cells = thread();
    let previous = screen(&cells, 40);
    cells[1].dy = 9;
    let current = screen(&cells, 52);
    let blank = vec![0u8; W * H];
    let pair = Pair {
        previous: &previous,
        current: &current,
        width: W,
        height: H,
        labels: &blank,
        code: 0,
        region: region(),
        previous_occlusions: &[],
        current_occlusions: &[],
        step: (0, 12),
        noise: 0.0,
        skip: 0,
    };
    let at_step = strips(&pair, Measure::AtStep);
    assert!(at_step.iter().all(|s| s.dy.is_none_or(|d| d == 0)));
    assert!(offsets(&at_step, 88, 206).iter().all(|d| d.is_none()));
    assert!(offsets(&strips(&pair, Measure::Offsets), 88, 206)
        .iter()
        .all(|d| *d == Some(-9)));
}

#[test]
fn rows_out_of_place_need_only_a_still_check_and_then_only_while_the_poses_rest() {
    let mut s = Springs::default();
    assert_eq!(s.needs((0, 12)), Some(Measure::Offsets));
    assert_eq!(s.needs((0, 0)), Some(Measure::Offsets));
    s.observe(1, (0, 12), &[piece(0), piece(-9), piece(0)].concat());
    assert_eq!(s.needs((0, 12)), None);
    assert_eq!(s.needs((0, 0)), Some(Measure::AtStep));
    // A step the poses moved on breaks a run of still steps.
    s.observe(2, (0, 0), &piece(0));
    s.moved();
    s.observe(3, (0, 0), &piece(0));
    assert!(s.deformed);
    s.observe(4, (0, 0), &piece(0));
    assert!(!s.deformed);
}

// Failure cases: a moving step counted as rest, even one whose strips all matched (rows moving together keep the
// distances they were pulled to); a step with a piece unmatched (a bubble pressed under the finger, im_1130_a frame 55)
// or a strip off the step counted as rest; a still step while the rows are out of their places, or the springing step
// itself, moving the mark; the step that brings them back not moving it; a repeated frame not counting.
#[test]
fn the_last_frame_at_rest_is_kept_until_the_rows_leave_their_places() {
    let together = [piece(0).as_slice(), &[strip(None)], &piece(0)].concat();
    let pressed = [
        piece(0).as_slice(),
        &[Strip {
            structured: true,
            ..strip(None)
        }; 3],
    ]
    .concat();
    let mut s = Springs::default();
    assert_eq!(s.last_rest, None);
    s.observe(1, (0, 0), &together);
    assert_eq!(s.last_rest, Some(1));
    s.observe(2, (0, 12), &together);
    s.observe(3, (0, 0), &pressed);
    s.observe(
        4,
        (0, 0),
        &[together.as_slice(), &[strip(Some(3))]].concat(),
    );
    assert_eq!(s.last_rest, Some(1));
    assert!(!s.deformed);
    s.observe(5, (0, 12), &[piece(0), piece(-9), piece(0)].concat());
    assert!(s.deformed);
    assert_eq!(s.last_rest, Some(1));
    s.observe(6, (0, 0), &together);
    assert_eq!(s.last_rest, Some(1));
    s.rest(7);
    assert!(!s.deformed);
    assert_eq!(s.last_rest, Some(7));
    s.rest(8);
    assert_eq!(s.last_rest, Some(8));
}

// header-lag-collapse, new_ip_8: a header collapsing at its own speed over a scrolling page is one band apart from the
// rest, at the region's edge, even when a flat row splits it into two pieces. A spring pulls the rows apart in more than
// one place. Failure cases: the band and the page counted as a spring; a band apart in the middle of the page, or a
// graded spring, not counted.
#[test]
fn one_band_apart_from_the_rest_is_not_a_spring() {
    let flat = Strip {
        structured: false,
        ..strip(None)
    };
    let header = [
        piece(-28).as_slice(),
        &[flat],
        &piece(-28),
        &[strip(None); 4],
        &piece(0),
        &piece(0),
    ]
    .concat();
    assert!(!springing(&header));
    assert!(!springing(&[piece(0), piece(-6)].concat()));
    assert!(springing(&[piece(0), piece(-6), piece(0)].concat()));
    assert!(springing(&[piece(0), piece(-3), piece(-6)].concat()));
}

/// [`screen`] with text of one-row strokes: only page rows `4k + 2` of a cell hold ink.
fn strokes(cells: &[Cell], scroll: i64) -> Vec<u8> {
    let mut rgba = vec![255u8; W * H * 4];
    for c in cells {
        for row in (2..c.rows).step_by(4) {
            let y = c.top + row - scroll + c.dy;
            if y < 0 || y >= H as i64 {
                continue;
            }
            for x in 10..W as i64 - 10 {
                if texel(c.seed, x, row) < 110 {
                    let i = (y as usize * W + x as usize) * 4;
                    rgba[i..i + 3].copy_from_slice(&[30, 30, 40]);
                }
            }
        }
    }
    rgba
}

// The synthetic thread's text, whose strokes are a row or two thick: a sample that skips rows can miss every stroke of
// a strip, and then sees no structure or every offset fitting alike. Failure cases: the strips of one-row strokes
// counted flat, or left unmeasured, wherever the sample's rows fall between the strokes.
#[test]
fn text_of_one_row_strokes_is_measured_on_every_row() {
    // On screen the ink of cells 0 and 2 falls on rows 4k + 2 and 4k + 1, of cell 1 on rows 4k + 1: never on the rows
    // 4k a sample of every fourth row from a strip's top would read.
    let mut cells = vec![cell(20, 90, 1), cell(130, 120, 2), cell(271, 100, 3)];
    let previous = strokes(&cells, 40);
    cells[1].dy = 9;
    let current = strokes(&cells, 52);
    let strips = measure(&previous, &current, 12);
    assert!(
        offsets(&strips, 88, 206).iter().all(|d| *d == Some(-9)),
        "{strips:?}"
    );
    assert!(
        offsets(&strips, 0, 56).iter().all(|d| *d == Some(0)),
        "{strips:?}"
    );
    assert!(springing(&strips), "{strips:?}");
}

// new_ip_7, new_ip_6: a pinned panel or a playing video fails the comparison at the step on every step and is found at
// no offset either; searching it again every step cost a fifth of the render. Failure cases: a strip searched in vain
// searched again, on the next step or the one after; a strip the previous step did not search, or found, skipped; the
// memory surviving a strip that matched again, or a step that measured nothing.
#[test]
fn content_searched_in_vain_is_not_searched_again() {
    let mut cells = thread();
    let previous = screen(&cells, 40);
    cells[1].dy = 9;
    cells[3].seed = 99;
    let current = screen(&cells, 52);
    let blank = vec![0u8; W * H];
    let measure = |skip: u128| {
        strips(
            &Pair {
                previous: &previous,
                current: &current,
                width: W,
                height: H,
                labels: &blank,
                code: 0,
                region: region(),
                previous_occlusions: &[],
                current_occlusions: &[],
                step: (0, 12),
                noise: 0.0,
                skip,
            },
            Measure::Offsets,
        )
    };
    let first = measure(0);
    let lagging: Vec<usize> = (0..first.len())
        .filter(|&i| first[i].dy == Some(-9))
        .collect();
    let vain: Vec<usize> = (0..first.len())
        .filter(|&i| first[i].searched && first[i].dy.is_none())
        .collect();
    assert!(!lagging.is_empty() && !vain.is_empty(), "{first:?}");
    assert!(lagging.iter().all(|&i| first[i].searched));
    let mut springs = Springs::default();
    springs.observe(1, (0, 12), &first);
    assert_eq!(springs.failed, vain.iter().fold(0u128, |m, &i| m | 1 << i));
    let second = measure(springs.failed);
    assert!(vain
        .iter()
        .all(|&i| !second[i].searched && second[i].dy.is_none()));
    assert!(lagging
        .iter()
        .all(|&i| second[i].searched && second[i].dy == Some(-9)));
    springs.observe(2, (0, 12), &second);
    let third = measure(springs.failed);
    assert!(vain.iter().all(|&i| !third[i].searched));
    // A strip that matches at the step again is searched again once it fails; a step without measuring forgets.
    springs.observe(3, (0, 12), &[piece(0), piece(0)].concat());
    assert_eq!(springs.failed, 0);
    springs.observe(4, (0, 12), &first);
    springs.moved();
    assert_eq!(springs.failed, 0);
}

// Tracking a springing frame's bubbles on the page as it rested (`track`). Failure cases: a lagging bubble left at the
// rigid pose, or put anywhere but where the page rested; a bubble whose rows repeat within the search put at one of the
// repeats; a pressed bubble, which shrinks instead of moving, matched at all; the bubbles around it lost with it.

/// The page as a frame at rest at `scroll` showed it, in canvas pixels (canvas row = page row), rows `from..to` of the
/// screen only.
fn rested(cells: &[Cell], scroll: i64, from: i64, to: i64) -> (Vec<i16>, usize) {
    let (rgba, height) = (screen(cells, scroll), H + 200);
    let mut luma = vec![-1i16; W * height];
    for y in from..to {
        let row = (y + scroll) as usize;
        for x in 0..W {
            let i = (y as usize * W + x) * 4;
            luma[row * W + x] =
                ((rgba[i] as i32 * 77 + rgba[i + 1] as i32 * 150 + rgba[i + 2] as i32 * 29) >> 8)
                    as i16;
        }
    }
    (luma, height)
}

/// The pieces of the frame `rgba` at `scroll` tracked on `page` ([`track`], [`pieces_of`]).
fn tracked_pieces(rgba: &[u8], scroll: i64, page: &Page, noise: f64) -> Vec<Piece> {
    let blank = vec![0u8; W * H];
    let shown = Shown {
        noise,
        ..shown_at(rgba, &blank)
    };
    pieces_of(&shown, &track(&shown, (0, scroll), page, &[]))
}

/// The page as the frame `rgba` at rest at `scroll` shows it.
fn page_shown(rgba: &[u8], scroll: i64) -> Page {
    let blank = vec![0u8; W * H];
    Page::capture(&shown_at(rgba, &blank), (0, scroll))
}

#[test]
fn a_lagging_bubble_is_put_back_where_the_page_rested() {
    let rest = thread();
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = thread();
    moving[1].dy = 9;
    let placed = track_at(&screen(&moving, 12), 12, &page, &[]);
    // Cell 1 (page rows 130..250) is drawn 9 rows low: screen rows 127..247 at scroll 12; cell 2 on 258..358.
    let found = |row| at_row(&placed, row).map(|p| (p.dy, p.found));
    assert_eq!(found(180), Some((-9, Found::Rest)), "{placed:?}");
    assert_eq!(found(300), Some((0, Found::Rest)), "{placed:?}");
}

#[test]
fn rows_that_repeat_within_the_search_are_not_put_at_a_repeat() {
    let mut rest = thread();
    // A cell whose texture repeats every 12 rows: every offset 12 apart matches its strips as well.
    rest[1].period = 12;
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    moving[1].dy = 4;
    let placed = track_at(&screen(&moving, 16), 16, &page, &[]);
    // Cell 1 on screen rows 118..238: its first and last rows, where its fill meets the background, repeat nowhere.
    let found = |row| at_row(&placed, row).map(|p| (p.dy, p.found));
    assert_eq!(found(180), Some((-4, Found::Rest)), "{placed:?}");
    assert_eq!(found(300), Some((0, Found::Rest)), "{placed:?}");
}

#[test]
fn a_pressed_bubble_that_shrinks_is_left_out() {
    let rest = thread();
    let page = page_of(&rest, 0, 0, H as i64);
    let mut current = screen(&rest, 10);
    // Cell 1 (screen rows 120..240 at scroll 10) pressed: its 120 rows squeezed into 108 around its middle.
    let original = current.clone();
    for y in 120..240usize {
        for x in 10..W - 10 {
            current[(y * W + x) * 4..(y * W + x) * 4 + 3].copy_from_slice(&[255, 255, 255]);
        }
    }
    for y in 126..234usize {
        let from = 120 + ((y - 126) * 120) / 108;
        for x in 10..W - 10 {
            let (i, j) = ((y * W + x) * 4, (from * W + x) * 4);
            let px = [original[j], original[j + 1], original[j + 2]];
            current[i..i + 3].copy_from_slice(&px);
        }
    }
    let placed = track_at(&current, 10, &page, &[]);
    let found = |row| at_row(&placed, row).map(|p| (p.dy, p.found));
    assert_eq!(found(180).map(|f| f.1), Some(Found::Placed), "{placed:?}");
    assert_eq!(found(300), Some((0, Found::Rest)), "{placed:?}");
    let blank = vec![0u8; W * H];
    assert_eq!(pieces_of(&shown_at(&current, &blank), &placed), vec![]);
}

// Capturing the page as a frame at rest shows it (`Page::capture`). Failure cases: a pixel the region does not own,
// or one an occlusion covers, taken as the page; the capture registering a lagging piece anywhere but where `rested`
// does.
#[test]
fn the_page_at_rest_leaves_out_what_the_region_does_not_show() {
    let rest = thread();
    let rgba = screen(&rest, 30);
    let mut labels = vec![1u8; W * H];
    labels[50 * W + 40] = 2;
    let occlusion = Rect {
        x: 100.0,
        y: 300.0,
        width: 20.0,
        height: 10.0,
    };
    let rested = Page::capture(
        &Shown {
            rgba: &rgba,
            width: W,
            height: H,
            labels: &labels,
            code: 1,
            region: region(),
            occlusions: &[occlusion],
            noise: 0.0,
        },
        (0, 30),
    );
    let t = rested.trusted();
    // Canvas pixel = screen pixel + pose.
    assert_eq!(t.at(40, 80), -1);
    assert_eq!(t.at(105, 335), -1);
    assert!(t.at(41, 80) >= 0 && t.at(105, 345) >= 0);
    let mut moving = thread();
    moving[1].dy = 9;
    let blank = vec![1u8; W * H];
    let placed = track(
        &Shown {
            rgba: &screen(&moving, 42),
            width: W,
            height: H,
            labels: &blank,
            code: 1,
            region: region(),
            occlusions: &[],
            noise: 0.0,
        },
        (0, 42),
        &rested,
        &[],
    );
    // Cell 1 (page rows 130..250) at scroll 42, 9 rows low: screen rows 97..217.
    assert_eq!(
        at_row(&placed, 150).map(|p| (p.dy, p.found)),
        Some((-9, Found::Rest)),
        "{placed:?}"
    );
}

// The pieces of a tracked frame (`pieces_of`). Failure cases: the part of a bubble past what the rest showed left at the
// pose while the part on the rest's rows moves; two touching bubbles at different offsets moved as one; background rows
// taken into a piece.

pub(crate) fn shown_at<'a>(rgba: &'a [u8], labels: &'a [u8]) -> Shown<'a> {
    Shown {
        rgba,
        width: W,
        height: H,
        labels,
        code: 0,
        region: region(),
        occlusions: &[],
        noise: 0.0,
    }
}

#[test]
fn a_bubble_across_the_edge_of_the_rest_moves_whole() {
    let rest = thread();
    // The rest showed page rows 0..200; cell 1 (page rows 130..250) lies across that edge.
    let page = page_of(&rest, 0, 0, 200);
    let mut moving = thread();
    moving[1].dy = 7;
    moving[2].dy = 3;
    let (rgba, blank) = (screen(&moving, 40), vec![0u8; W * H]);
    let placed = track_at(&rgba, 40, &page, &[]);
    // Matched on the rows the rest showed; cell 2 (page rows 270..370, screen rows 233..333), which the rest never
    // showed, is placed.
    let found = |row| at_row(&placed, row).map(|p| (p.dy, p.found));
    assert_eq!(found(150), Some((-7, Found::Rest)), "{placed:?}");
    assert_eq!(found(280).map(|f| f.1), Some(Found::Placed), "{placed:?}");
    // The whole cell, screen rows 97..217.
    let pieces = pieces_of(&shown_at(&rgba, &blank), &placed);
    assert!(
        pieces
            .iter()
            .any(|p| p.dy == -7 && p.top <= 97 && p.top + p.rows >= 217),
        "{pieces:?}"
    );
}

#[test]
fn touching_bubbles_at_different_offsets_are_not_one_piece() {
    let mut rest = thread();
    rest[1] = cell(130, 64, 2);
    rest.insert(2, cell(194, 64, 6));
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    // The lower one drawn 5 rows high, over the upper one's last rows: no background row between them.
    moving[2].dy = -5;
    let (rgba, blank) = (screen(&moving, 10), vec![0u8; W * H]);
    let pieces = pieces_of(&shown_at(&rgba, &blank), &track_at(&rgba, 10, &page, &[]));
    assert!(
        pieces.iter().all(|p| p.top >= 250 || p.top + p.rows <= 120),
        "{pieces:?}"
    );
}

// im_1130_a frame 56: under a dimmed screen a received bubble's fill is five levels off the background, and the rows
// between its lines of text are taken for background, so its lines move without the rest of it. Failure cases: the
// bubble cut into its lines; the rows around it taken in.
#[test]
fn a_bubble_a_few_levels_off_the_background_moves_whole() {
    let mut rest = thread();
    rest[1].fill = Some(250);
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    moving[1].dy = 7;
    let rgba = screen(&moving, 30);
    // Cell 1 (page rows 130..250) on screen rows 107..227.
    assert_eq!(
        tracked_pieces(&rgba, 30, &page, 2.0),
        vec![Piece {
            top: 107,
            rows: 120,
            dy: -7
        }]
    );
}

// iOS shows a scroll indicator, a thin bar down the right edge, while the page scrolls (im_1130_a frame 147): no row
// beside it is all background, and the frame at rest did not show it. Failure cases: the bar joining every bubble into
// one, which then holds two offsets and moves nowhere, or one offset and moves everything; the bar's columns keeping
// every strip from matching.
#[test]
fn a_thin_bar_down_the_screen_does_not_join_the_bubbles() {
    let rest = thread();
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = thread();
    moving[1].dy = 7;
    let mut rgba = screen(&moving, 30);
    // Two columns of 200, as the indicator is 9 of 1,320.
    for y in 0..H {
        for x in W - 5..W - 3 {
            rgba[(y * W + x) * 4..(y * W + x) * 4 + 3].copy_from_slice(&[120, 120, 120]);
        }
    }
    assert_eq!(
        tracked_pieces(&rgba, 30, &page, 0.0),
        vec![Piece {
            top: 107,
            rows: 120,
            dy: -7
        }]
    );
}

// im_1130_a frame 115: a piece of 1,568 rows moved on four strips. Failure cases: a bubble moved on the strips of it
// that matched when most of those searched did not; one moved when none of its strips was searched.
#[test]
fn a_bubble_most_of_whose_searched_strips_match_nowhere_stays() {
    let mut rest = thread();
    rest[1] = cell(130, 160, 2);
    rest[2].top = 300;
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    moving[1].dy = 7;
    // Below its first 40 rows the bubble shows something else.
    moving[1].changed = (40, 99);
    let rgba = screen(&moving, 30);
    let placed = track_at(&rgba, 30, &page, &[]);
    // Cell 1 on screen rows 107..267.
    assert_eq!(
        at_row(&placed, 180).map(|p| p.found),
        Some(Found::Placed),
        "{placed:?}"
    );
    assert!(
        tracked_pieces(&rgba, 30, &page, 0.0)
            .iter()
            .all(|p| p.top > 300),
        "{placed:?}"
    );
}

// A piece's rows are consistent where they show the page as it rested: iOS's scroll indicator, a thin bar over a
// registered bubble that the frame at rest did not show, is not. Failure cases: the bar's pixels held consistent because
// the strip around it matched; the bubble's pixels left as the mask had them; pixels outside the piece's rows touched.
#[test]
fn a_piece_is_consistent_where_it_shows_the_page_at_rest() {
    let rest = thread();
    let (luma, height) = rested(&rest, 0, 0, H as i64);
    let mut moving = thread();
    moving[1].dy = 7;
    let (mut rgba, blank) = (screen(&moving, 30), vec![0u8; W * H]);
    for y in 0..H {
        for x in W - 5..W - 3 {
            rgba[(y * W + x) * 4..(y * W + x) * 4 + 3].copy_from_slice(&[120, 120, 120]);
        }
    }
    let mut mask = vec![0u8; W * H];
    let trusted = Trusted {
        x0: 0,
        y0: 0,
        width: W,
        height,
        luma: &luma,
    };
    // Cell 1 on screen rows 107..227, 7 rows below its place.
    let runs = confirmed(
        &shown_at(&rgba, &blank),
        (0, 30),
        &trusted,
        &[(107, 120, -7)],
    );
    mark(&runs, W, &mut mask);
    let at = |x: usize, y: usize| mask[y * W + x];
    assert!((107..227).all(|y| at(50, y) == 1 && at(W - 4, y) == 0));
    assert!((0..107).chain(227..H).all(|y| at(50, y) == 0));
    // The bar splits each row in two runs, which end at the region's edge: nothing else is marked.
    let marked = mask.iter().filter(|&&m| m == 1).count() as i64;
    assert_eq!(marked, runs.iter().map(|r| r.2 - r.1).sum::<i64>());
    assert!(runs.iter().all(|r| r.2 <= W as i64) && runs.iter().any(|r| r.2 == W as i64));
}

/// A cost curve over offsets `from..`, in [`trusted_costs`]'s order (0, 1, -1, 2, -2, …), `None` for an offset left out.
fn curve(from: i32, costs: &[Option<f64>]) -> Vec<(i32, f64, f64)> {
    let mut out: Vec<(i32, f64, f64)> = costs
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.map(|c| (from + i as i32, c, c)))
        .collect();
    out.sort_by_key(|&(d, _, _)| (d.abs(), d < 0));
    out
}

// im_1130_b frames 26–39: text in a moving frame matches the page at rest at its offset only up to a few levels (the
// video's coding blurs it), and its strokes are rows thick, so the offsets a few rows off cost less than twice as much
// as the best. Counted as rivals, they left most strips of the bubble across the rest's edge unplaced, and the bubble
// torn. Failure cases: the slope of the best offset's own valley taken for a rival, a dip of the slope as well; another
// valley, behind a ridge, an offset cut short or one not measured, let through; one costing twice the best plus the
// floor counted against it.
#[test]
fn only_another_valley_of_the_cost_is_a_rival() {
    let some = |v: &[f64]| v.iter().map(|&c| Some(c)).collect::<Vec<_>>();
    let floor = 1.0;
    // One broad valley around -47: 3 rows off costs 6.5, less than 2 · 4.4 + 1.
    let broad = curve(
        -52,
        &some(&[11.0, 9.8, 8.1, 6.5, 5.3, 4.4, 5.1, 6.4, 7.9, 9.5, 11.2]),
    );
    assert!(clear(&broad, -47, 4.4, floor));
    // A dip of 0.2 on its slope is no other valley.
    let wiggle = curve(
        -52,
        &some(&[11.0, 9.8, 8.1, 6.3, 6.5, 4.4, 5.1, 6.4, 7.9, 9.5, 11.2]),
    );
    assert!(clear(&wiggle, -47, 4.4, floor));
    // Another valley 8 rows off, behind a ridge of 12.
    let two = curve(
        -5,
        &some(&[
            9.0, 12.0, 12.0, 8.0, 6.0, 4.0, 6.0, 8.0, 12.0, 12.0, 12.0, 12.0, 6.0, 5.0, 6.0,
        ]),
    );
    assert!(!clear(&two, 0, 4.0, floor));
    // Behind an offset whose sum ran over the limit.
    let cut = curve(0, &some(&[4.0, 6.0, 8.0, f64::INFINITY, 7.0, 8.0]));
    assert!(!clear(&cut, 0, 4.0, floor));
    // Behind an offset not measured (too few samples on the page at rest).
    let gap = curve(
        0,
        &[Some(4.0), Some(6.0), Some(8.0), None, Some(7.0), Some(8.0)],
    );
    assert!(!clear(&gap, 0, 4.0, floor));
    // Another valley costing twice the best and the floor does not count.
    let far = curve(0, &some(&[4.0, 6.0, 12.0, 12.0, 9.0, 12.0]));
    assert!(clear(&far, 0, 4.0, floor));
}

/// The rows of `rgba` inside the region, for comparing frames.
fn region_rows(rgba: &[u8]) -> Vec<[u8; 3]> {
    rgba.chunks(4).map(|p| [p[0], p[1], p[2]]).collect()
}

// im_1130_b frames 23–34: the bubble across the rest's edge is put back 35–56 rows up, and the rows it leaves were
// painted by no frame that put it back, so a frame that did not showed its bubble's bottom there. A frame with pieces
// is taken as the page at rest shows it: each piece at its place, the rows it leaves the background next to it.
// Failure cases: the rows a piece leaves showing what was there in the frame (the bubble's own rows); the rows it
// lands on keeping the frame's; rows outside the pieces touched.
#[test]
fn a_frame_with_pieces_shows_the_page_as_it_rested() {
    let rest = thread();
    let page = page_of(&rest, 0, 0, H as i64);
    for lag in [7, -6] {
        let mut moving = thread();
        moving[1].dy = lag;
        let (rgba, blank) = (screen(&moving, 30), vec![0u8; W * H]);
        let shown = shown_at(&rgba, &blank);
        let pieces = tracked_pieces(&rgba, 30, &page, 0.0);
        assert_eq!(pieces.len(), 1, "{lag}: {pieces:?}");
        assert_eq!(pieces[0].dy, -lag as i32);
        assert!(
            region_rows(&corrected(&shown, &pieces)) == region_rows(&screen(&rest, 30)),
            "{lag}: {pieces:?}"
        );
    }
}

// iMessage: a bubble's tail hangs below it, rows that are background but for a few pixels, each row unlike the next.
// Failure cases: the tail left where the frame showed it, or its rows repeated into the rows the bubble leaves.
#[test]
fn what_hangs_from_a_bubble_moves_with_it() {
    let tail = |rgba: &mut Vec<u8>, top: i64| {
        for k in 0..6 {
            // At most 6 of 200 columns, as an iMessage tail is at most about 40 of 1,320.
            for x in 150..151 + k {
                let i = ((top + k) as usize * W + x as usize) * 4;
                rgba[i..i + 3].copy_from_slice(&[90, 140, 200]);
            }
        }
    };
    let rest = thread();
    // Cell 1 (page rows 130..250) on screen rows 100..220 at rest, its tail on 220..226.
    let mut at_rest = screen(&rest, 30);
    tail(&mut at_rest, 220);
    let page = page_shown(&at_rest, 30);
    let mut moving = thread();
    moving[1].dy = 7;
    let (mut rgba, blank) = (screen(&moving, 30), vec![0u8; W * H]);
    tail(&mut rgba, 227);
    let shown = shown_at(&rgba, &blank);
    let pieces = tracked_pieces(&rgba, 30, &page, 0.0);
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    assert!(
        region_rows(&corrected(&shown, &pieces)) == region_rows(&at_rest),
        "{pieces:?}"
    );
}

// spring-thread-drag frame 18: a bubble cut by the region's bottom edge lags. Put back up, it leaves rows at the edge
// that nothing on the screen shows; they are not shown at all. Left out instead, the frame showed the bubble out of
// place, and as the first to see those rows it set what every later view was compared with. A bubble with other content
// right after it on the side it leaves, and no row of background between, has nothing to leave there and stays.
// Failure cases: the bubble at the edge left out, or put back with its own rows showing where it was; the bubble
// against other content moved, with that content's rows repeated.
#[test]
fn a_bubble_leaves_the_rows_past_the_region_unshown_and_stays_against_other_content() {
    let mut rest = thread();
    // Cell 3 (page rows 390..550) runs past the region's bottom at scroll 120 (screen rows 270..400).
    rest[3] = cell(390, 160, 4);
    let page = page_of(&rest, 120, 0, H as i64);
    let mut moving = rest.clone();
    moving[3].dy = 7;
    let pieces = tracked_pieces(&screen(&moving, 120), 120, &page, 0.0);
    assert_eq!(
        pieces,
        vec![Piece {
            top: 277,
            rows: 123,
            dy: -7
        }]
    );
    let rows = source_rows(&pieces, 0, H as i64);
    assert!((270..393).all(|y| rows[y as usize] == y + 7));
    assert!((393..400).all(|y| rows[y as usize] < 0));
    // Cell 1 (page rows 130..250) drawn 7 rows low with its tail (6 rows), and cell 2 eight rows below the tail at rest
    // (page rows 264..364): on screen the tail ends one row above cell 2, and no two rows of background are alike.
    let tail = |rgba: &mut Vec<u8>, top: i64| {
        for k in 0..6 {
            for x in 150..151 + k {
                let i = ((top + k) as usize * W + x as usize) * 4;
                rgba[i..i + 3].copy_from_slice(&[90, 140, 200]);
            }
        }
    };
    let mut rest = thread();
    rest[2] = cell(264, 100, 3);
    let mut moving = rest.clone();
    moving[1].dy = 7;
    let mut at_rest = screen(&rest, 30);
    tail(&mut at_rest, 220);
    let page = page_shown(&at_rest, 30);
    let mut rgba = screen(&moving, 30);
    tail(&mut rgba, 227);
    let placed = track_at(&rgba, 30, &page, &[]);
    assert_eq!(at_row(&placed, 150).map(|p| p.dy), Some(-7), "{placed:?}");
    assert!(
        tracked_pieces(&rgba, 30, &page, 0.0)
            .iter()
            .all(|p| p.dy != -7),
        "{placed:?}"
    );
}

// The rows a frame with pieces shows ([`corrected`]): a piece's rows land `dy` rows away; the rows it leaves repeat
// the background row next to it on that side, or, at the region's edge, are not shown; rows outside the region's stay.
// Failure cases: the rows it leaves showing its own; a piece moved past the region's edge; a second piece's rows taken
// from the first; rows left at the edge shown.
#[test]
fn the_rows_a_frame_shows_with_its_pieces() {
    let up = Piece {
        top: 100,
        rows: 40,
        dy: -6,
    };
    let rows = source_rows(&[up], 0, 400);
    assert_eq!(rows[93], 93);
    assert!((94..134).all(|y| rows[y as usize] == y + 6));
    assert!((134..140).all(|y| rows[y as usize] == 140));
    assert_eq!(rows[140], 140);
    let down = Piece {
        top: 200,
        rows: 30,
        dy: 5,
    };
    let rows = source_rows(&[up, down], 0, 400);
    assert!((200..205).all(|y| rows[y as usize] == 199));
    assert!((205..235).all(|y| rows[y as usize] == y - 5));
    assert_eq!(rows[235], 235);
    // At the region's top a piece moving up loses its first rows.
    let edge = Piece {
        top: 2,
        rows: 20,
        dy: -6,
    };
    let rows = source_rows(&[edge], 0, 400);
    assert!((0..16).all(|y| rows[y as usize] == y + 6));
    assert!((16..22).all(|y| rows[y as usize] == 22));
    // At the region's bottom a piece moving up leaves its last rows unshown (-1), and one moving down at the top the
    // first.
    let bottom = Piece {
        top: 370,
        rows: 30,
        dy: -4,
    };
    let rows = source_rows(&[bottom], 0, 400);
    assert!((366..396).all(|y| rows[y as usize] == y + 4));
    assert!((396..400).all(|y| rows[y as usize] < 0));
    let top = Piece {
        top: 0,
        rows: 30,
        dy: 3,
    };
    let rows = source_rows(&[top], 0, 400);
    assert!((0..3).all(|y| rows[y as usize] < 0));
    assert!((3..33).all(|y| rows[y as usize] == y - 3));
}

// The rows a frame with pieces leaves at the region's top and bottom edges show nothing ([`left_at_edges`]), and the
// canvas's bounds leave them out. Failure cases: rows a piece leaves inside the region, which repeat the row beside it,
// counted; a piece moved past the region's edge counted as leaving rows there; one edge's rows counted at the other.
#[test]
fn the_rows_a_frame_leaves_at_the_region_edges() {
    let piece = |top, rows, dy| Piece { top, rows, dy };
    let left = |pieces: &[Piece]| left_at_edges(&source_rows(pieces, 0, 400));
    assert_eq!(left(&[]), [0, 0]);
    // Moved down at the top, up at the bottom, both.
    assert_eq!(left(&[piece(0, 30, 3)]), [3, 0]);
    assert_eq!(left(&[piece(370, 30, -4)]), [0, 4]);
    assert_eq!(left(&[piece(0, 30, 3), piece(370, 30, -4)]), [3, 4]);
    // Inside the region the rows a piece leaves repeat the row beside it.
    assert_eq!(left(&[piece(100, 40, -6), piece(200, 30, 5)]), [0, 0]);
    // Moved up at the top, or down at the bottom: its rows go past the edge, and none are left there.
    assert_eq!(left(&[piece(0, 30, -3), piece(370, 30, 4)]), [0, 0]);
    // A frame at rest moved as one ([`rest_offset`]).
    assert_eq!(left(&[piece(0, 400, 7)]), [7, 0]);
    assert_eq!(left(&[piece(0, 400, -7)]), [0, 7]);
}

// An occlusion (a floating control over the region) covers screen pixels of the frame; shown with its pieces put back,
// the frame shows those pixels wherever their rows land, including the rows a piece leaves that repeat a covered row.
// Failure cases: a control over the background row a piece leaves behind repeated into the rows it leaves; one over a
// piece's rows left where the frame showed it only; rows that show their own row covered again.
#[test]
fn occlusions_go_where_their_rows_are_shown() {
    let rect = |x: f64, y: f64, width: f64, height: f64| Rect {
        x,
        y,
        width,
        height,
    };
    let up = Piece {
        top: 100,
        rows: 40,
        dy: -6,
    };
    let rows = source_rows(&[up], 0, 400);
    // Over rows 138..142: the piece's rows 138 and 139 are shown on 132 and 133, and the row it leaves behind (140) on
    // 134..140.
    assert_eq!(
        moved_occlusions(&[rect(150.0, 138.0, 20.0, 4.0)], &rows, 0),
        vec![rect(150.0, 132.0, 20.0, 8.0)]
    );
    // Over the piece's rows 110..120: shown on rows 104..114.
    assert_eq!(
        moved_occlusions(&[rect(10.0, 110.0, 30.0, 10.0)], &rows, 0),
        vec![rect(10.0, 104.0, 30.0, 10.0)]
    );
    // Elsewhere: nothing more.
    assert!(moved_occlusions(&[rect(10.0, 300.0, 30.0, 10.0)], &rows, 0).is_empty());
}

// Tracking a springing frame's bubbles on the page its frames showed (`track`, `Page`). Failure cases: a bubble lagging
// past the search from the pose left at the pose though the frame before put the same rows back; a bubble shorter than a
// few strips left at the pose while the bubbles around it move (bc_ip4's timestamp, which the bubble below it then
// covered); a short bubble taken for matched on the background around its few glyphs; a bubble the page has not shown
// left at the pose, or put anywhere but where the bubble beside it and the slope of the bubbles a rest placed say; a big
// bubble moved on one strip that matched; a bubble left at the pose because one strip in it told nothing (bc_ip4 frame
// 87, runs of two around it).

pub(crate) fn page_of(cells: &[Cell], scroll: i64, from: i64, to: i64) -> Page {
    let (rgba, blank) = (screen(cells, scroll), vec![0u8; W * H]);
    Page::capture(
        &Shown {
            region: Rect {
                x: 0.0,
                y: from as f64,
                width: W as f64,
                height: (to - from) as f64,
            },
            ..shown_at(&rgba, &blank)
        },
        (0, scroll),
    )
}

fn track_at(rgba: &[u8], scroll: i64, page: &Page, previous: &[(i64, i64, i32)]) -> Vec<Placed> {
    track_noisy(rgba, scroll, page, previous, 0.0)
}

fn track_noisy(
    rgba: &[u8],
    scroll: i64,
    page: &Page,
    previous: &[(i64, i64, i32)],
    noise: f64,
) -> Vec<Placed> {
    let blank = vec![0u8; W * H];
    track(
        &Shown {
            noise,
            ..shown_at(rgba, &blank)
        },
        (0, scroll),
        page,
        previous,
    )
}

/// The bubble of `placed` holding screen row `row`.
fn at_row(placed: &[Placed], row: i64) -> Option<Placed> {
    placed
        .iter()
        .find(|p| (p.top..p.top + p.rows).contains(&row))
        .copied()
}

#[test]
fn a_bubble_past_the_search_is_found_where_the_frame_before_put_it() {
    let rest = thread();
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = thread();
    // 20 rows low, past the 17 rows searched from the pose; the frame before put the same rows back by 18.
    moving[1].dy = 20;
    moving[2].dy = 20;
    let rgba = screen(&moving, 10);
    let placed = track_at(&rgba, 10, &page, &[(0, 1000, -18)]);
    // Cell 1 (page rows 130..250) on screen rows 140..260.
    let cell = at_row(&placed, 200).expect("cell 1");
    assert_eq!((cell.dy, cell.found), (-20, Found::Rest), "{placed:?}");
    assert_eq!(at_row(&placed, 60).map(|p| p.dy), Some(0), "{placed:?}");
    // Without the frame before, the search from the pose cannot reach it.
    let alone = track_at(&rgba, 10, &page, &[]);
    assert_ne!(
        at_row(&alone, 200).map(|p| p.found),
        Some(Found::Rest),
        "{alone:?}"
    );
}

#[test]
fn a_bubble_shorter_than_a_piece_moves_by_its_own_offset() {
    // The short one is 6 rows: no three strips (8 rows each) hold any of it.
    let rest = vec![
        cell(20, 90, 1),
        cell(130, 90, 2),
        cell(240, 6, 7),
        cell(272, 100, 3),
    ];
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    (moving[1].dy, moving[2].dy, moving[3].dy) = (6, 9, 12);
    let placed = track_at(&screen(&moving, 4), 4, &page, &[]);
    // At scroll 4: cell 1 on screen rows 132..222, the short one on 245..251, cell 3 on 280..380.
    let dy = |row| at_row(&placed, row).map(|p| (p.dy, p.found));
    assert_eq!(dy(180), Some((-6, Found::Rest)), "{placed:?}");
    assert_eq!(dy(250), Some((-9, Found::Rest)), "{placed:?}");
    assert_eq!(dy(330), Some((-12, Found::Rest)), "{placed:?}");
}

#[test]
fn a_short_bubble_is_not_matched_on_the_page_around_its_glyphs() {
    let mut stamp = cell(240, 12, 7);
    // A few glyphs in the middle of a line of page.
    stamp.columns = (90, 110);
    let rest = vec![cell(20, 90, 1), cell(130, 90, 2), stamp, cell(272, 100, 3)];
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    // Its glyphs are another time now. Taken with the page around them, it would match within the decode noise of a
    // video (10): 20 columns of 90 differ.
    moving[2].changed = (0, 77);
    let placed = track_noisy(&screen(&moving, 4), 4, &page, &[], 10.0);
    assert_eq!(
        at_row(&placed, 242).map(|p| p.found),
        Some(Found::Placed),
        "{placed:?}"
    );
}

#[test]
fn a_bubble_the_page_has_not_shown_is_placed_by_the_bubbles_beside_it() {
    let rest = vec![
        cell(20, 60, 1),
        cell(100, 60, 2),
        cell(180, 60, 3),
        cell(260, 60, 4),
    ];
    // The rest showed page rows 0..250: cell 4 not at all.
    let page = page_of(&rest, 0, 0, 250);
    let mut moving = rest.clone();
    // Lags growing down the screen, 2 rows every 80.
    for (i, c) in moving.iter_mut().enumerate() {
        c.dy = 2 * (i as i64 + 1);
    }
    let placed = track_at(&screen(&moving, 20), 20, &page, &[]);
    let dy = |row| at_row(&placed, row).map(|p| (p.dy, p.found));
    // At scroll 20: cells 0..3 on screen rows 2..62, 84..144, 166..226, 248..308.
    assert_eq!(dy(100), Some((-4, Found::Rest)), "{placed:?}");
    assert_eq!(dy(190), Some((-6, Found::Rest)), "{placed:?}");
    // Cell 4 (page rows 260..320) on screen rows 248..308: the nearest bubble's offset and the slope of those the rest
    // placed, 2 rows lower every 80.
    assert_eq!(dy(280), Some((-8, Found::Placed)), "{placed:?}");
}

#[test]
fn a_bubble_moves_whole_around_a_strip_that_tells_nothing() {
    let mut big = cell(136, 40, 2);
    // Its middle strip one flat fill: matched at every offset alike, it tells nothing.
    big.plain = (16, 24);
    let rest = vec![cell(20, 90, 1), big, cell(272, 100, 3)];
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    moving[1].dy = 5;
    // At scroll 13 the bubble's top is on screen row 128, the top of a strip: two strips, the flat one, two strips.
    let placed = track_at(&screen(&moving, 13), 13, &page, &[]);
    assert_eq!(
        at_row(&placed, 150).map(|p| (p.dy, p.found)),
        Some((-5, Found::Rest)),
        "{placed:?}"
    );
}

#[test]
fn a_flat_stretch_does_not_hold_its_bubble_at_the_pose() {
    let mut rest = thread();
    // A stretch of one fill between the page's margins, its only edges running down the screen: at the pose it shows
    // the same rows as 6 rows off.
    rest[1].plain = (40, 72);
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    moving[1].dy = 6;
    let placed = track_at(&screen(&moving, 20), 20, &page, &[]);
    // Cell 1 (page rows 130..250) on screen rows 116..236.
    assert_eq!(
        at_row(&placed, 170).map(|p| (p.dy, p.found)),
        Some((-6, Found::Rest)),
        "{placed:?}"
    );
}

// A big bubble moves on its strips when [`PIECE`] of them agree on one offset, none on another, and no fewer matched than
// matched nowhere (`pooled`); else it is matched whole. Failure cases: a big bubble moved on one strip of it, on strips
// at two offsets, or on strips most of those searched contradict; one its strips cannot place left at the pose though
// it matches whole.
#[test]
fn a_big_bubble_moves_on_its_strips_only_when_enough_agree() {
    let at = |dy: Option<i32>, top: i64| Strip { top, ..strip(dy) };
    let three = [
        at(Some(-5), 0),
        at(Some(-5), 8),
        at(Some(-5), 16),
        at(None, 24),
    ];
    assert_eq!(pooled(&three, 0, 32), Some(-5));
    let one = [at(Some(-5), 0), at(None, 8), at(None, 16), at(None, 24)];
    assert_eq!(pooled(&one, 0, 32), None);
    let two = [
        at(Some(-5), 0),
        at(Some(-5), 8),
        at(Some(-5), 16),
        at(Some(3), 24),
    ];
    assert_eq!(pooled(&two, 0, 32), None);
    let mut contradicted = three.to_vec();
    contradicted.extend((0..4).map(|k| Strip {
        searched: true,
        ..at(None, 32 + 8 * k)
    }));
    assert_eq!(pooled(&contradicted, 0, 64), None);
}

#[test]
fn a_big_bubble_one_strip_tells_about_moves_whole() {
    let mut big = cell(130, 120, 2);
    // All but its first strip one flat fill, which tells nothing (at scroll 7 its top is on screen row 128, a strip's
    // top): its strips agree on nothing, its edges and its text place it.
    big.plain = (8, 120);
    let rest = vec![cell(20, 90, 1), big, cell(272, 100, 3)];
    let page = page_of(&rest, 0, 0, H as i64);
    let mut moving = rest.clone();
    moving[1].dy = 5;
    let placed = track_at(&screen(&moving, 7), 7, &page, &[]);
    assert_eq!(
        at_row(&placed, 180).map(|p| (p.dy, p.found)),
        Some((-5, Found::Rest)),
        "{placed:?}"
    );
}

// A bubble scrolling in shows the page a few more of its rows every frame, and the frame that showed the first few put
// them where it did. Failure case: a bubble that the page has part of matched only on rows the page has all of, and so
// placed instead of found.
#[test]
fn a_bubble_the_page_has_part_of_is_found_on_that_part() {
    let mut rest = thread();
    rest[2] = cell(270, 20, 3);
    // The page holds cell 2's first 10 rows (page rows 270..280).
    let page = page_of(&rest, 0, 0, 280);
    let mut moving = rest.clone();
    moving[2].dy = 5;
    // Cell 2 on screen rows 245..265 at scroll 30.
    let placed = track_at(&screen(&moving, 30), 30, &page, &[]);
    assert_eq!(
        at_row(&placed, 255).map(|p| (p.dy, p.found)),
        Some((-5, Found::Rest)),
        "{placed:?}"
    );
}

// A bubble is the rest's when a strip's rows of it, or all of it, matched where a frame at rest showed the page,
// whatever tracked frames made of the rest of it (spring-thread-carry: the card the opening rest cut, half of whose rows
// the rest showed). Failure case: such a bubble counted as tracked, and so left out of the slope that places the bubbles
// the page has not shown.
#[test]
fn a_bubble_a_rest_showed_a_strip_of_is_the_rests() {
    let rest = thread();
    // The rest showed page rows 0..150: 20 of cell 1's 120 rows (page rows 130..250).
    let mut page = page_of(&rest, 0, 0, 150);
    // A tracked frame at scroll 40 adds the rest of it.
    let (rgba, blank) = (screen(&rest, 40), vec![0u8; W * H]);
    let all = Placed {
        top: 0,
        rows: H as i64,
        dy: 0,
        found: Found::Page,
    };
    page.extend(&shown_at(&rgba, &blank), (0, 40), &[all]);
    let mut moving = rest.clone();
    moving[1].dy = 6;
    // Cell 1 on screen rows 106..226 at scroll 30.
    let placed = track_at(&screen(&moving, 30), 30, &page, &[]);
    assert_eq!(
        at_row(&placed, 160).map(|p| (p.dy, p.found)),
        Some((-6, Found::Rest)),
        "{placed:?}"
    );
}

// A frame adds to the page the rows from its first bubble to its last, as put back: background past them may yet show a
// bubble lagging behind (spring-thread-carry: the background a frame showed below its last bubble took the rows where
// the next frame put a timestamp, which then matched the page nowhere). Failure case: a row past the span added.
#[test]
fn the_page_takes_no_rows_past_a_frames_last_bubble() {
    let rest = thread();
    let mut page = page_of(&rest, 0, 0, 200);
    let (rgba, blank) = (screen(&rest, 40), vec![0u8; W * H]);
    // Bubbles on screen rows 0..300 at their places: page rows 40..340.
    let bubbles = Placed {
        top: 0,
        rows: 300,
        dy: 0,
        found: Found::Page,
    };
    page.extend(&shown_at(&rgba, &blank), (0, 40), &[bubbles]);
    let t = page.trusted();
    assert!(t.at(50, 250) >= 0 && t.at(50, 339) >= 0);
    assert_eq!(t.at(50, 340), -1);
}

// The page grows by what tracked frames show beyond it, put back; a later rest replaces what it shows. Failure cases: a
// pixel the page has overwritten by a frame; a frame's rows added where the frame shows them rather than where its pieces
// put them; a rest's rows left as the frames before placed them.
#[test]
fn the_page_keeps_what_it_has_and_adds_what_frames_put_back() {
    let rest = thread();
    let mut page = page_of(&rest, 0, 0, 200);
    let before = page.trusted().at(50, 60);
    let mut moving = thread();
    moving[1].dy = 7;
    moving[2].dy = 7;
    // Cell 0 (page rows 20..110) shows something else now.
    moving[0].changed = (0, 55);
    let (rgba, blank) = (screen(&moving, 40), vec![0u8; W * H]);
    let shown = shown_at(&rgba, &blank);
    // The frame at scroll 40 with cells 1 and 2 (screen rows 97..217 and 237..337) put back 7 rows up.
    let at = |top, rows| Placed {
        top,
        rows,
        dy: -7,
        found: Found::Page,
    };
    page.extend(&shown, (0, 40), &[at(97, 120), at(237, 100)]);
    let t = page.trusted();
    assert_eq!(t.at(50, 60), before);
    // Page row 300 (cell 2's row 30) holds what the frame showed on screen row 267.
    let i = (267 * W + 50) * 4;
    let luma =
        ((rgba[i] as i32 * 77 + rgba[i + 1] as i32 * 150 + rgba[i + 2] as i32 * 29) >> 8) as i16;
    assert_eq!(t.at(50, 300), luma);
    assert!(!page.rested(300) && page.rested(100));
    // A rest at scroll 100, 3 rows off the page: its rows replace the page's and are the page at rest.
    let later = thread();
    let rgba = screen(&later, 100);
    page.rest(&shown_at(&rgba, &blank), (0, 100), -3);
    let i = (200 * W + 50) * 4;
    let luma =
        ((rgba[i] as i32 * 77 + rgba[i + 1] as i32 * 150 + rgba[i + 2] as i32 * 29) >> 8) as i16;
    assert_eq!(page.trusted().at(50, 297), luma);
    assert!(page.rested(297));
}

/// The page of `thread()` at rest at scroll 0, then grown by tracked frames at `scrolls`, each showing its bubbles at
/// their places.
fn grown(scrolls: impl IntoIterator<Item = i64>) -> Page {
    let rest = thread();
    let blank = vec![0u8; W * H];
    let mut page = page_of(&rest, 0, 0, H as i64);
    for scroll in scrolls {
        let rgba = screen(&rest, scroll);
        let all = Placed {
            top: 0,
            rows: H as i64,
            dy: 0,
            found: Found::Page,
        };
        page.extend(&shown_at(&rgba, &blank), (0, scroll), &[all]);
    }
    page
}

/// The luma `thread()` shows at canvas pixel `(x, y)`.
fn thread_luma(x: i64, y: i64) -> i16 {
    let rgba = screen(&thread(), y);
    let i = x as usize * 4;
    ((rgba[i] as i32 * 77 + rgba[i + 1] as i32 * 150 + rgba[i + 2] as i32 * 29) >> 8) as i16
}

// Review of PR #13: a thread flung through without a rest of two steps grew the page by every row it showed (1,320 px ×
// 2 bytes a row, 2,868 rows a screen), without bound. The page keeps a window of the rows the frames come to, at most
// `PAGE_HEIGHTS` heights of the region, three quarters of it on the last frame's rows and behind them. Failure cases:
// the page growing past that; the rows the frames come to dropped instead of the furthest; too few kept behind them; a
// row kept at another place, or its rest flag lost, when the window moves; the same going up.
#[test]
fn the_page_keeps_a_window_of_the_rows_the_frames_come_to() {
    let (most, h) = (PAGE_HEIGHTS * H as i64, H as i64);
    let behind = most - most / 4;
    // Down through 3,000 rows in steps of 40: the last frame shows rows 3,000..3,400.
    let down = grown((1..=75).map(|i| i * 40));
    let t = down.trusted();
    assert!(t.height as i64 <= most, "{} rows", t.height);
    for y in [3_000 + h - 1, 3_000, 3_000 + h - behind] {
        assert_eq!(t.at(50, y), thread_luma(50, y), "row {y}");
    }
    assert_eq!(t.at(50, 3_000 + h - most - 1), -1);
    assert_eq!(t.at(50, 0), -1);
    assert!(!down.rested(0));
    // The rest's rows, a cell's texture among them, stay where they were while the window holds them.
    let short = grown((1..=12).map(|i| i * 40));
    assert_eq!(short.trusted().at(60, 140), thread_luma(60, 140));
    assert!(short.rested(140) && !short.rested(h + 1));
    // Up through as many: the last frame shows rows -3,000..-2,600.
    let up = grown((1..=75).map(|i| -i * 40));
    let t = up.trusted();
    assert!(t.height as i64 <= most, "{} rows", t.height);
    for y in [-3_000, -3_000 + h - 1, -3_000 + behind - 1] {
        assert_eq!(t.at(50, y), thread_luma(50, y), "row {y}");
    }
    assert_eq!(t.at(50, -3_000 + most), -1);
    assert_eq!(t.at(50, h - 1), -1);
    // What the page holds: its luma, two bytes a pixel, and a byte a row.
    assert_eq!(up.bytes(), t.width * t.height * 2 + t.height);
}

// im_1130_b frame 43: a light bubble's tail, 3% of the row (40 px of 1,320: background by the samples, as a scroll
// indicator is) and 10 levels off the white page (within the noise's flat bound), ended the bubble's piece at the
// tail's first row, which the rows the piece left then repeated as a bar. Failure case: a row of the tail repeated.
#[test]
fn a_light_tail_moves_with_its_bubble() {
    let mut rest = thread();
    rest[1].fill = Some(245);
    let tail = |rgba: &mut Vec<u8>, top: i64| {
        for k in 0..8 {
            // 4 or 5 of 200 columns.
            for x in 14..18 + k % 2 {
                let i = ((top + k) as usize * W + x as usize) * 4;
                rgba[i..i + 3].copy_from_slice(&[245, 245, 245]);
            }
        }
    };
    // Cell 1 (page rows 130..250) on screen rows 100..220 at rest at scroll 30, its tail on 220..228.
    let mut at_rest = screen(&rest, 30);
    tail(&mut at_rest, 220);
    let page = page_shown(&at_rest, 30);
    let mut moving = rest.clone();
    moving[1].dy = 7;
    let mut rgba = screen(&moving, 30);
    tail(&mut rgba, 227);
    let blank = vec![0u8; W * H];
    let shown = Shown {
        noise: 10.0,
        ..shown_at(&rgba, &blank)
    };
    let pieces = pieces_of(&shown, &track(&shown, (0, 30), &page, &[]));
    assert!(
        region_rows(&corrected(&shown, &pieces)) == region_rows(&at_rest),
        "{pieces:?}"
    );
}

// im_1130_b frames 31–49: a tail narrows to a point, and its last rows, 18 px of 1,320 down to 2, were clean by the
// sixty-fourth a scroll indicator may take, each like the next: the piece ended at the first of them, and the rows it
// left repeated it as a bar from the bubble down to the next one. Failure cases: a row of the tail's narrow end
// repeated where the bubble left rows, with or without a scroll indicator down the screen.
#[test]
fn a_tail_that_narrows_to_a_point_moves_whole_with_its_bubble() {
    for indicator in [false, true] {
        let rest = thread();
        let draw = |rgba: &mut Vec<u8>, tail: i64| {
            // 5, 5, 4, 4, …, 1, 1 of 200 columns: from 3 on, a sixty-fourth of the row or less.
            for k in 0..10 {
                for x in 14..14 + 5 - k / 2 {
                    let i = ((tail + k) as usize * W + x as usize) * 4;
                    rgba[i..i + 3].copy_from_slice(&[200, 200, 200]);
                }
            }
            if indicator {
                for y in 0..H {
                    let i = (y * W + 196) * 4;
                    rgba[i..i + 3].copy_from_slice(&[120, 120, 120]);
                }
            }
        };
        // Cell 1 (page rows 130..250) on screen rows 100..220 at rest at scroll 30, its tail on 220..230; cell 2 on
        // 240..340.
        let mut at_rest = screen(&rest, 30);
        draw(&mut at_rest, 220);
        let page = page_shown(&at_rest, 30);
        let mut moving = rest.clone();
        moving[1].dy = 7;
        let mut rgba = screen(&moving, 30);
        draw(&mut rgba, 227);
        let blank = vec![0u8; W * H];
        let shown = shown_at(&rgba, &blank);
        let pieces = pieces_of(&shown, &track(&shown, (0, 30), &page, &[]));
        assert!(
            region_rows(&corrected(&shown, &pieces)) == region_rows(&at_rest),
            "indicator {indicator}: {pieces:?}"
        );
    }
}

// im_1130_b frame 96: the region came to rest with a bubble cut by its top edge, whose rows above the edge only the
// frames before showed. Its strips took the offset the frame before gave it, which matched within the noise though its
// lines of text sat 3–4 rows off where the page has them (blurred text costs little more a few rows off), and the rest
// moved by it: the line its edge cut lost 3 rows in the print. Failure cases: the rest moved by the offset tracking
// left the cut bubble at; moved to another valley of the cost, a line of text away.
#[test]
fn a_rest_moves_by_where_the_page_has_the_bubble_its_edge_cuts() {
    let mut cells = thread();
    cells[0].blurred = true;
    cells[0].rows = 160;
    // At rest at scroll 30 the page shows rows 30..430; the region then rests at scroll 100, its top edge cutting cell 0
    // (page rows 20..180) at page row 100, the pose 4 rows short of the scroll.
    let page = page_shown(&screen(&cells, 30), 30);
    let rgba = screen(&cells, 100);
    let blank = vec![0u8; W * H];
    let shown = shown_at(&rgba, &blank);
    for off in [3, -3, 4] {
        let placed = [Placed {
            top: 0,
            rows: 80,
            dy: 4 + off,
            found: Found::Page,
        }];
        assert_eq!(
            rest_offset(&shown, &page, (0, 96), &placed),
            Some(4),
            "tracked {off} rows off"
        );
    }
}

// im_1130_b frame 43: the page holds the thread about 95 rows above where the pose puts it, so every bubble of a tracked
// frame moves that far. A row of faint text, cut into fragments by rows of background no row after repeats, right above
// the next bubble, got no piece (no row of background to leave on that side) and stayed where the frame showed it,
// under the next bubble's rows put back. Failure cases: a fragment left where the frame showed it; any row but those
// past the region's edge shown other than as the page rested.
#[test]
fn a_frame_whose_bubbles_all_lag_alike_shows_the_page_as_it_rested() {
    let mut rest = thread();
    // Right above cell 3 (page rows 390..500), one row of background between.
    rest[2] = cell(350, 39, 3);
    // Every third row of it background: fragments two rows high.
    let cut = |rgba: &mut Vec<u8>, scroll: i64| {
        for row in (0..39).step_by(3) {
            let y = 350 + row - scroll;
            if (0..H as i64).contains(&y) {
                rgba[y as usize * W * 4..(y as usize + 1) * W * 4].fill(255);
            }
        }
    };
    let mut at_rest = screen(&rest, 60);
    cut(&mut at_rest, 60);
    let page = page_shown(&at_rest, 60);
    let mut moving = rest.clone();
    moving.iter_mut().for_each(|c| c.dy = 40);
    let mut rgba = screen(&moving, 60);
    cut(&mut rgba, 20);
    let blank = vec![0u8; W * H];
    let shown = shown_at(&rgba, &blank);
    // The frame before put these rows back 40 rows up, past the search from the pose.
    let placed = track(&shown, (0, 60), &page, &[(-1000, 5000, -40)]);
    assert!(placed.iter().all(|p| p.dy == -40), "{placed:?}");
    let pieces = pieces_of(&shown, &placed);
    let (shown_rows, rested_rows) = (
        region_rows(&corrected(&shown, &pieces)),
        region_rows(&at_rest),
    );
    // The last 40 rows show page rows the frame does not show.
    let wrong =
        (0..H - 40).find(|&y| shown_rows[y * W..(y + 1) * W] != rested_rows[y * W..(y + 1) * W]);
    assert_eq!(wrong, None, "{pieces:?}");
}

// Review of PR #13 (second round): the rows of a bubble the frame found on the page are held to the page only where the
// frame paints them `dy` rows away, as its pieces put them. Failure cases: a bubble no piece moved held at its offset;
// rows past the part of a bubble a piece moved held; a bubble a piece moved by another offset held; rows of a bubble at
// its place that a piece paints over held there; a bubble at its place, or the rows a piece moved, dropped; rows that
// land past the region held.
#[test]
fn a_bubble_is_held_to_the_page_only_where_its_rows_are_painted() {
    let piece = |top, rows, dy| Piece { top, rows, dy };
    let y0 = 100;
    let rows = source_rows(&[piece(150, 50, -4), piece(300, 40, 6)], y0, 400);
    let at = |spans: &[(i64, i64, i32)]| landed(spans, &rows, y0);
    assert_eq!(at(&[(150, 50, -4)]), [(150, 50, -4)], "moved whole");
    assert_eq!(at(&[(140, 60, -4)]), [(150, 50, -4)], "moved in part");
    assert_eq!(at(&[(150, 50, -6)]), [], "moved by another offset");
    assert_eq!(at(&[(220, 30, -4)]), [], "not moved");
    assert_eq!(at(&[(220, 30, 0)]), [(220, 30, 0)], "at its place");
    // The piece on 300..340 lands on 306..346.
    assert_eq!(at(&[(340, 20, 0)]), [(346, 14, 0)], "painted over");
    assert_eq!(at(&[(390, 20, 0)]), [(390, 10, 0)], "past the region");
    let rows = source_rows(&[piece(100, 10, -4)], y0, 400);
    assert_eq!(
        landed(&[(100, 10, -4)], &rows, y0),
        [(104, 6, -4)],
        "landing above the region"
    );
}

// bc_ip4 canvas row ~3600: a timestamp and the bubble below it lag alike, and that bubble's tail reaches the next
// bubble, which lags less: the run of the two had no row of background to leave on that side and got no piece, so the
// timestamp, which has background below it, stayed where the frame showed it and was painted over. Failure case: a
// bubble of a refused run left where the frame showed it although it has background to leave.
#[test]
fn a_bubble_of_a_run_that_cannot_move_moves_on_its_own() {
    // A timestamp (page rows 130..146), a bubble (160..220) with a tail on 220..230, and a bubble at 240..320.
    let rest = vec![
        cell(20, 90, 1),
        cell(130, 16, 2),
        cell(160, 60, 3),
        cell(240, 80, 4),
    ];
    let tail = |rgba: &mut Vec<u8>, top: i64| {
        for k in 0..10 {
            for x in 14..18 + k % 2 {
                let i = ((top + k) as usize * W + x as usize) * 4;
                rgba[i..i + 3].copy_from_slice(&[90, 140, 200]);
            }
        }
    };
    let mut at_rest = screen(&rest, 0);
    tail(&mut at_rest, 220);
    let page = page_shown(&at_rest, 0);
    let mut moving = rest.clone();
    // The timestamp and the bubble 20 rows low, the next bubble 10: the tail (screen rows 240..250) reaches it.
    moving[1].dy = 20;
    moving[2].dy = 20;
    moving[3].dy = 10;
    let mut rgba = screen(&moving, 0);
    tail(&mut rgba, 240);
    let blank = vec![0u8; W * H];
    let shown = shown_at(&rgba, &blank);
    // The frame before put the first two back 20 rows up, past the search from the pose.
    let placed = track(&shown, (0, 0), &page, &[(140, 110, -20)]);
    let found = |row| at_row(&placed, row).map(|p| p.dy);
    assert_eq!(
        (found(155), found(200), found(280)),
        (Some(-20), Some(-20), Some(-10)),
        "{placed:?}"
    );
    let pieces = pieces_of(&shown, &placed);
    // The timestamp on screen rows 150..166 is put back on 130..146.
    let (shown_rows, rested_rows) = (
        region_rows(&corrected(&shown, &pieces)),
        region_rows(&at_rest),
    );
    assert!(
        (126..150).all(|y| shown_rows[y * W..(y + 1) * W] == rested_rows[y * W..(y + 1) * W]),
        "{pieces:?}"
    );
}

// springy-thread frame 8: the frame's rows lag in bands, and the edge between two bands cut cards the opening rest
// showed, each card's strips above the edge at one offset and below it at another; one card the page had only part of
// matched on that part, and the frame put the rest of it into the page 10 rows off, where the last rest found it and
// moved the whole screen. The strips of the real recordings' bubbles (im_1130_a, im_1130_b, bc_ip4) also show two
// offsets, but interleaved, or one at both ends (test-results/quality-1127/1130/tracking/README.md). Failure cases: a
// bubble cut once read as whole; one whose strips interleave, or whose ends agree, read as cut.
#[test]
fn a_bubble_is_cut_when_its_strips_take_one_offset_above_a_row_and_another_below() {
    let x = None;
    let of = |v: &[i32]| v.iter().map(|&d| Some(d)).collect::<Vec<_>>();
    // springy-thread frames 8 and 10.
    assert!(cut_once(&[
        Some(-12),
        Some(-12),
        Some(-12),
        x,
        Some(0),
        Some(0),
        Some(0),
        Some(0)
    ]));
    assert!(cut_once(&[
        Some(0),
        Some(0),
        Some(0),
        x,
        Some(-11),
        Some(-11),
        Some(-11)
    ]));
    assert!(cut_once(&[
        Some(3),
        Some(3),
        Some(3),
        Some(3),
        x,
        Some(-8),
        Some(-8),
        Some(-8),
        Some(-8),
        Some(-8)
    ]));
    // im_1130_a, im_1130_b and bc_ip4.
    for real in [
        of(&[0, -14, 0, -14, -14, 0]),
        of(&[-11, -1, -11, -1, -1, -11]),
        of(&[-19, -19, -19, -19, 0, 0, -19, 0, -19]),
        of(&[0, -13, -13, -13, -13, 0, 0]),
        of(&[-17, -32, -32, -32, -32, -17, -17]),
        of(&[-9, -14, 0, 0, 0, 0, 0, -14, -14, 0]),
        of(&[7, 23, 23, 23, 23, 23, 7, 7, 23]),
    ] {
        assert!(!cut_once(&real), "{real:?}");
    }
    // Two offsets apart by no more than a strip's search refines: one.
    assert!(!cut_once(&of(&[0, 0, 0, 4, 4, 4])));
    // Fewer than PIECE strips on a side: one strip off.
    assert!(!cut_once(&of(&[0, 0, 0, 0, -10, -10])));
}

// The frame of springy-thread frame 8 adds nothing to the page; one whose bubble lags whole does. Failure cases: such a
// frame tracked as any other; a lagging bubble taken for a cut one.
#[test]
fn a_frame_that_cuts_a_bubble_the_rest_showed_is_torn() {
    // Cell 1 (page rows 130..290), all of it shown at rest.
    let mut rest = thread();
    rest[1] = cell(130, 160, 2);
    (rest[2].top, rest[3].top, rest[4].top) = (310, 430, 560);
    let page = page_of(&rest, 0, 0, 300);
    // At scroll 60 cell 1 is on screen rows 70..230; from screen row 150 down the frame shows the page 10 rows higher.
    let at_rest = screen(&rest, 60);
    let mut rgba = at_rest.clone();
    for y in 150..H {
        rgba[y * W * 4..(y + 1) * W * 4]
            .copy_from_slice(&at_rest[(y - 10) * W * 4..(y - 9) * W * 4]);
    }
    let blank = vec![0u8; W * H];
    assert!(track_torn(&shown_at(&rgba, &blank), (0, 60), &page, &[]).torn);
    let mut lagging = rest.clone();
    lagging[1].dy = 10;
    assert!(
        !track_torn(
            &shown_at(&screen(&lagging, 60), &blank),
            (0, 60),
            &page,
            &[]
        )
        .torn
    );
}
