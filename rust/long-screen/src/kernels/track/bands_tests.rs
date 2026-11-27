use super::bands::measure_bands;
use super::{odometry, OdometryDecision, OdometryInputs};
use crate::kernels::features::extract_features;
use crate::kernels::geometry::Rect;
use crate::kernels::motion::Gray;

const WIDTH: usize = 160;
const HEIGHT: usize = 256;
const BAND_HEIGHT: usize = HEIGHT / 8;

fn hash(x: usize, y: usize) -> usize {
    let mut hash = (x as u32).wrapping_mul(0xc2b2ae35) ^ (y as u32).wrapping_mul(0x9e3779b1);
    hash = (hash ^ (hash >> 16)).wrapping_mul(0x7feb352d);
    (hash ^ (hash >> 15)) as u8 as usize
}

/// Random values on a four-pixel lattice, interpolated between: features a few pixels across, like glyph strokes,
/// so that the sampling-insensitive cost sees what it was made for. Independent values per pixel let every pixel's
/// neighbourhood span most of the range, and chance alignments then pass for matches.
fn texture(x: usize, y: usize) -> u8 {
    const STEP: usize = 4;
    let (gx, gy, fx, fy) = (x / STEP, y / STEP, x % STEP, y % STEP);
    let top = hash(gx, gy) * (STEP - fx) + hash(gx + 1, gy) * fx;
    let bottom = hash(gx, gy + 1) * (STEP - fx) + hash(gx + 1, gy + 1) * fx;
    ((top * (STEP - fy) + bottom * fy) / (STEP * STEP)) as u8
}

struct Pair {
    previous: Vec<u8>,
    current: Vec<u8>,
    previous_gray: Vec<u8>,
    current_gray: Vec<u8>,
    points: Vec<i64>,
}

impl Pair {
    fn image(
        period: Option<usize>,
        map: impl Fn(usize, usize) -> (usize, usize),
    ) -> (Vec<u8>, Vec<u8>) {
        let mut rgba = Vec::with_capacity(WIDTH * HEIGHT * 4);
        let mut gray = Vec::with_capacity(WIDTH * HEIGHT);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let (x, y) = map(x, y);
                let y = period.map_or(y, |period| y % period);
                let value = texture(x, y);
                gray.push(value);
                rgba.extend_from_slice(&[value, value, value, 255]);
            }
        }
        (rgba, gray)
    }

    fn new(period: Option<usize>, map: impl Fn(usize, usize) -> (usize, usize)) -> Self {
        let (previous, previous_gray) = Self::image(period, |x, y| (x, y));
        let (current, current_gray) = Self::image(period, map);
        // Give every part of the scene the same sampling density.
        let points = (4..HEIGHT - 4)
            .step_by(4)
            .flat_map(|y| {
                (4..WIDTH - 4)
                    .step_by(4)
                    .map(move |x| (y * WIDTH + x) as i64)
            })
            .collect();
        Self {
            previous,
            current,
            previous_gray,
            current_gray,
            points,
        }
    }

    fn inputs(&self) -> OdometryInputs<'_> {
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: WIDTH as f64,
            height: HEIGHT as f64,
        };
        OdometryInputs {
            f: 5.0,
            radius: 4,
            mask: None,
            reference: None,
            roi: rect,
            rect,
            region: None,
            image_width: WIDTH as f64,
            image_height: HEIGHT as f64,
            previous: &self.previous,
            current: &self.current,
            previous_gray: Gray {
                width: WIDTH,
                height: HEIGHT,
                data: &self.previous_gray,
            },
            g: Gray {
                width: WIDTH,
                height: HEIGHT,
                data: &self.current_gray,
            },
            velocity: (0.0, 0.0),
            band_reference: None,
            previous_features: &[],
            own_features: &[],
            confidence: 1.0,
        }
    }
}

fn lagged_row(y: usize) -> usize {
    y + [18, 20, 23, 26, 26, 29, 33, 35][y / BAND_HEIGHT]
}

#[test]
fn a_distributed_row_lag_has_a_step_at_the_viewport_center() {
    let pair = Pair::new(None, |x, y| (x, lagged_row(y)));
    let step =
        measure_bands(pair.inputs(), &pair.points, (0, 26), &[]).expect("distributed motion");
    assert_eq!(step.delta, (0, 26));
}

#[test]
fn the_body_reference_is_a_material_row_in_the_previous_frame() {
    let pair = Pair::new(None, |x, y| (x, lagged_row(y)));
    let mut inputs = pair.inputs();
    // Mean sampled row of band 1 at row 46, displaced by 20 into the previous image.
    inputs.band_reference = Some(66.0);
    let step =
        measure_bands(inputs, &pair.points, (0, 26), &[]).expect("the row stays in the overlap");
    assert_eq!(step.delta, (0, 20));
    assert_eq!(step.reference_row, 66.0);
}

#[test]
fn bands_do_not_break_a_period_alias_between_two_supported_proposals() {
    let pair = Pair::new(Some(64), |x, y| (x, lagged_row(y)));
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 26), &[(0, -38)]).is_none());
}

#[test]
fn bands_do_not_take_the_translation_of_a_tall_pane_for_its_parent() {
    let pair = Pair::new(None, |x, y| (x, if x < 68 { lagged_row(y) } else { y }));
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 26), &[]).is_none());
}

#[test]
fn a_dominant_pane_does_not_move_a_textured_stationary_side() {
    let pair = Pair::new(None, |x, y| (x, if x < 96 { lagged_row(y) } else { y }));
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 26), &[]).is_none());
}

#[test]
fn a_fixed_control_does_not_replace_the_distributed_body_motion() {
    let pair = Pair::new(None, |x, y| {
        (x, if x < 30 && y < 150 { y } else { lagged_row(y) })
    });
    let step = measure_bands(pair.inputs(), &pair.points, (0, 26), &[])
        .expect("visible body around a fixed control");
    assert_eq!(step.delta, (0, 26));
}

#[test]
fn a_real_zoom_is_not_a_band_translation() {
    let pair = Pair::new(None, |x, y| (x * 5 / 6 + 13, y * 5 / 6 + 22));
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 0), &[]).is_none());
}

#[test]
fn rigid_motion_still_uses_ordinary_odometry() {
    let pair = Pair::new(None, |x, y| (x, y + 14));
    let mut inputs = pair.inputs();
    inputs.f = 1.0;
    let previous = extract_features(&pair.previous_gray, WIDTH, HEIGHT, 480, None);
    let own = extract_features(&pair.current_gray, WIDTH, HEIGHT, 480, None);
    inputs.previous_features = &previous;
    inputs.own_features = &own;
    let result = odometry(inputs);
    assert_eq!(result.decision, OdometryDecision::Tracked);
    assert_eq!(result.delta, (0.0, 14.0));
    assert!(result.rescue.is_none());
    assert!(measure_bands(inputs, &pair.points, (0, 14), &[]).is_none());
}

/// A lag that grows from 18 to 35 rows down the region in `parts` equal steps, or (`parts == 0`) row by row.
fn lag(parts: usize, y: usize) -> usize {
    if parts == 0 {
        18 + 17 * y / (HEIGHT - 1)
    } else {
        18 + 17 * (y * parts / HEIGHT) / (parts - 1)
    }
}

#[test]
fn a_lag_in_any_number_of_parts_or_none_is_measured() {
    for parts in [0, 3, 5, 8, 13] {
        let pair = Pair::new(None, |x, y| (x, y + lag(parts, y)));
        let step = measure_bands(pair.inputs(), &pair.points, (0, 26), &[])
            .unwrap_or_else(|| panic!("a lag in {parts} parts"));
        assert_eq!(step.delta.0, 0, "{parts} parts");
        assert!(
            (18..=35).contains(&step.delta.1),
            "{parts} parts: {:?}",
            step.delta
        );
    }
}

fn scaled(v: usize, center: f64, scale: f64) -> usize {
    (center + (v as f64 - center) * scale).round() as usize
}

/// A lag that grows with the distance from the middle row: the rows move by 15 to 25.
const STRETCH: f64 = 1.035;

#[test]
fn a_lag_that_grows_with_the_distance_from_a_row_is_measured() {
    let pair = Pair::new(None, |x, y| (x, scaled(y, 128.0, STRETCH) + 20));
    let step = measure_bands(pair.inputs(), &pair.points, (0, 20), &[])
        .expect("a lag that grows with the distance from a row");
    assert_eq!(step.delta.0, 0);
    assert!((15..=25).contains(&step.delta.1), "{:?}", step.delta);
}

#[test]
fn a_slow_zoom_about_a_point_inside_the_region_is_not_a_row_lag() {
    // Under a pixel at the outermost columns: the rows near the fixed point stand still and count against the step.
    let pair = Pair::new(None, |x, y| {
        (scaled(x, 80.0, 1.0074), scaled(y, 128.0, 1.0074))
    });
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 1), &[]).is_none());
}

#[test]
fn strips_whose_content_changed_count_against_the_step() {
    // Three strips of eight follow the lag, far enough apart; the other five show new content.
    let pair = Pair::new(None, |x, y| {
        if [2, 4, 6].contains(&(y / BAND_HEIGHT)) {
            (x, lagged_row(y))
        } else {
            (x, y + 4096)
        }
    });
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 26), &[]).is_none());
}

#[test]
fn strips_that_stood_still_count_against_the_step() {
    let pair = Pair::new(None, |x, y| {
        if [2, 4, 6].contains(&(y / BAND_HEIGHT)) {
            (x, lagged_row(y))
        } else {
            (x, y)
        }
    });
    assert!(measure_bands(pair.inputs(), &pair.points, (0, 26), &[]).is_none());
}
