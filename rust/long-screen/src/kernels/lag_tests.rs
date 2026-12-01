use super::*;

const W: usize = 200;
const H: usize = 400;

/// A cell of the page: rows `top..top + rows` of the page, drawn `dy` rows lower on screen than the page puts it.
#[derive(Clone, Copy)]
struct Cell {
    top: i64,
    rows: i64,
    seed: u32,
    dy: i64,
}

fn cell(top: i64, rows: i64, seed: u32) -> Cell {
    Cell {
        top,
        rows,
        seed,
        dy: 0,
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
fn screen(cells: &[Cell], scroll: i64) -> Vec<u8> {
    let mut rgba = vec![255u8; W * H * 4];
    for c in cells {
        for row in 0..c.rows {
            let y = c.top + row - scroll + c.dy;
            if y < 0 || y >= H as i64 {
                continue;
            }
            for x in 10..W as i64 - 10 {
                let v = texel(c.seed, x, row);
                let i = (y as usize * W + x as usize) * 4;
                rgba[i..i + 3].copy_from_slice(&[v, v / 2, 255 - v]);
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

fn thread() -> Vec<Cell> {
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
