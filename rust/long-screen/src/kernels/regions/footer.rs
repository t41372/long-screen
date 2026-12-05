//! An inset footer can leave moving page below it. The ordinary edge walk has
//! no seed there. Look for the two stationary rims of a rounded control with
//! room for two glyph groups, and for independently stationary glyphs inside.

use super::bands::{
    FIXED_PIXEL_SHARE, FIXED_ROW_SAMPLES, STATIONARY_VOTE_RATIO, STATIONARY_VOTE_SHARE,
};
use super::Rgba;

/// Minimum channel range of an ink footprint on the four-analysis-pixel sampling interval.
pub(super) const INK_CONTRAST: u8 = 24;
/// Smallest summed channel step that counts as a horizontal edge.
const EDGE: i32 = 9;

/// Evidence for an inset control: its recurring native edges and moving page ink in the margin.
/// Each sign is counted separately: a thin rim has one edge of each sign.
#[derive(Default)]
pub struct FooterOutlines {
    /// Per row of the lower 45 % from `first`, per sign, per edge sample: the informative frames in which the sample
    /// lay in a straight edge of that sign.
    edges: Vec<u32>,
    first: usize,
    samples: usize,
    step: usize,
    size: (usize, usize),
    frames: u32,
    margin: super::margin::MarginInk,
    /// The latest earlier view that showed a bar at the rims held so far ([`FooterOutlines::keep`]), and whether
    /// the last view did.
    pub(crate) view: Vec<u8>,
    last_shows: bool,
}

/// A learned floating bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Footer {
    /// The first native row of its band.
    pub top: usize,
    /// The bar was read from the kept view and the last view shows it displaced or not at all, not in another
    /// layout: what the frames after the kept view show in the band is not the bar.
    pub stops: bool,
}

/// An upper and a lower rim of opposite sign that stayed at their screen rows, and the straight section they share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outline {
    /// First and last row of each rim.
    upper: (usize, usize),
    lower: (usize, usize),
    left: usize,
    right: usize,
}

impl Outline {
    fn height(&self) -> usize {
        self.lower.1 - self.upper.0
    }

    /// Whether `view` shows this outline: at the upper rim an edge of one sign and at the lower rim one of the
    /// other, each along at least the outline's height of the shared section. A thin rim has both signs, and the
    /// page behind glass can break one of them in a single view.
    fn shown_in(&self, view: &Rgba, step: usize) -> bool {
        let h = self.height();
        let rim = |(a, b): (usize, usize), sign: usize| {
            (a..=b).any(|y| {
                horizontal_runs(view, y, step, h)
                    .into_iter()
                    .any(|(s, l, r)| {
                        usize::from(s > 0) == sign
                            && r.min(self.right).saturating_sub(l.max(self.left)) >= h
                    })
            })
        };
        (0..2).any(|sign| rim(self.upper, sign) && rim(self.lower, 1 - sign))
    }
}

impl FooterOutlines {
    /// Counts one informative native view's edges. Returns whether the view shows a bar where the views so far have
    /// held one, so the region learner can keep the latest such view for [`FooterOutlines::footer`] to read: a
    /// recording can stop while the window still springs, and its last view then shows the bar moved or not at all.
    pub fn observe(
        &mut self,
        rgba: &[u8],
        width: usize,
        height: usize,
        factor: usize,
        cell: usize,
    ) -> bool {
        if self.size != (width, height) {
            if self.size != (0, 0) {
                self.margin = Default::default();
            }
            self.view.clear();
            self.last_shows = false;
            self.size = (width, height);
            self.step = (width / 160).max(1); // stationary_boundary's cross-axis sampling
            self.samples = width.div_ceil(self.step);
            self.first = (height * 55 / 100).max(1);
            self.edges = vec![0; (height - self.first.min(height)) * 2 * self.samples];
            self.frames = 0;
        }
        self.frames += 1;
        let view = Rgba {
            width,
            height,
            data: rgba,
        };
        // A sample counts only inside a straight edge of this view: a same-sign run at least as long as the
        // shortest outline is tall. On a busy page every sample of a row can hold an edge in a quarter of the
        // frames, each in other frames, without the row ever holding a straight edge.
        let minimum = 6 * factor.max(1);
        for y in self.first..height {
            let row = (y - self.first) * 2 * self.samples;
            for (sign, left, right) in horizontal_runs(&view, y, self.step, minimum) {
                let at = row + usize::from(sign > 0) * self.samples;
                for count in &mut self.edges[at + left / self.step..at + right.div_ceil(self.step)]
                {
                    *count += 1;
                }
            }
        }
        self.last_shows = self
            .silhouette(factor.max(1), cell)
            .is_some_and(|o| o.shown_in(&view, self.step));
        self.last_shows
    }

    /// Whether the last view [`FooterOutlines::observe`] counted showed the bar at its rims.
    pub fn last_shows(&self) -> bool {
        self.last_shows
    }

    /// Takes the buffer of the last view, which showed the bar, before the next view overwrites it, and hands back
    /// the buffer of the view it kept before.
    pub fn keep(&mut self, reference: &mut Vec<u8>) {
        std::mem::swap(reference, &mut self.view);
    }

    pub(crate) fn observe_margin(
        &mut self,
        previous: &[u8],
        current: &[u8],
        learner: &crate::kernels::layers::Learner,
    ) {
        self.margin.observe(
            previous,
            current,
            learner.width,
            learner.height,
            learner.cell,
            learner.last_page_step,
        );
    }

    /// The bar's outline. A rim is a straight edge that stays at its screen row while the page moves: on one row,
    /// a run of samples each persistently part of a straight edge of that sign. Runs are measured row by row, never
    /// on a union of rows, since scrolling text leaves short persistent pieces on every row. An outline is an upper and a lower run of
    /// opposite sign whose shared section is at least as long as the outline is tall: a rounded control with room for
    /// two glyph groups, which a round button is not. Both runs are one control's, so neither runs past the shared
    /// section by more than the outline's height: a full-width separator over a short home indicator is not an
    /// outline. It is at least 6 analysis rows tall with its lower run within one analysis cell of the bottom. Glyph
    /// edges inside a bar pair up too, so the bar is the outline with the longest shared section. Each rim then takes
    /// in the rows next to it (within one analysis row) that hold an edge along at least the outline's height of the
    /// shared section: a soft or thin rim spans a few rows, of either sign.
    fn silhouette(&self, factor: usize, cell: usize) -> Option<Outline> {
        let (n, step) = (self.samples, self.step);
        let height = self.size.1;
        let minimum = 6 * factor;
        // Per row of the lower region, its persistent runs of each sign, in native columns of their first and last
        // sample, with the longest kept only when an outline could rest on it.
        let rows: Vec<[Vec<(usize, usize)>; 2]> = self
            .edges
            .chunks_exact(2 * n)
            .map(|counts| {
                [0, 1].map(|sign| {
                    let mut out = Vec::new();
                    let mut start = None;
                    let marks = counts[sign * n..(sign + 1) * n]
                        .iter()
                        .map(|&c| self.persistent(c));
                    for (i, m) in marks.chain(std::iter::once(false)).enumerate() {
                        match (m, start) {
                            (true, None) => start = Some(i),
                            (false, Some(a)) => {
                                if (i - 1 - a) * step >= minimum {
                                    out.push((a * step, (i - 1) * step));
                                }
                                start = None;
                            }
                            _ => {}
                        }
                    }
                    out
                })
            })
            .collect();
        let row = |y: usize| &rows[y - self.first];
        let mut best: Option<(usize, usize, usize, usize, usize, usize)> = None;
        for yl in (self.first..height).rev() {
            if height - yl > cell * factor {
                break;
            }
            for yu in self.first..yl.saturating_sub(minimum - 1) {
                let h = yl - yu;
                for sign in 0..2 {
                    for &(a, b) in &row(yu)[sign] {
                        for &(c, d) in &row(yl)[1 - sign] {
                            let (left, right) = (a.max(c), b.min(d));
                            let shared = right.saturating_sub(left);
                            let one_control = b - a <= shared + h && d - c <= shared + h;
                            let better =
                                best.is_none_or(|(s, l, hh, ..)| (shared, yl, h) > (s, l, hh));
                            if shared >= h && one_control && better {
                                best = Some((shared, yl, h, yu, left, right));
                            }
                        }
                    }
                }
            }
        }
        let (_, yl, h, yu, left, right) = best?;
        // The rows of one rim: from `y`, while a row within one analysis row holds an edge of either sign along at
        // least `h` of the shared section.
        let along = |y: usize| {
            row(y)
                .iter()
                .flatten()
                .any(|&(a, b)| b.min(right).saturating_sub(a.max(left)) >= h)
        };
        let rim = |y: usize, low: usize, high: usize| {
            let (mut first, mut last) = (y, y);
            while let Some(next) =
                (first.saturating_sub(factor).max(low)..first).find(|&r| along(r))
            {
                first = next;
            }
            while let Some(next) = (last + 1..(last + factor + 1).min(high))
                .rev()
                .find(|&r| along(r))
            {
                last = next;
            }
            (first, last)
        };
        Some(Outline {
            upper: rim(yu, self.first, yl),
            lower: rim(yl, yu + 1, height),
            left,
            right,
        })
    }

    fn persistent(&self, n: u32) -> bool {
        n >= 2 && n as f64 >= self.frames as f64 * FIXED_PIXEL_SHARE
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn footer(
        &self,
        image: &Rgba,
        cell: usize,
        factor: usize,
        width: usize,
        votes: (&[f64], &[f64]),
        frames: f64,
        change: &[f64],
    ) -> Option<Footer> {
        if self.frames < 2 || self.size != (image.width, image.height) || width < 5 || factor == 0 {
            return None;
        }
        let outline = self.silhouette(factor, cell)?;
        let (mut top, mut bottom) = (outline.upper.0, outline.lower.1);
        // The extent is the straight section the rims share across the recording, not one view's.
        let (left, right) = (outline.left, outline.right);
        let step = self.step;
        // Read the bar from the latest view that shows it at its rims, when that is not the last view: the last
        // view can have caught it mid-bounce.
        let kept = Rgba {
            width: image.width,
            height: image.height,
            data: &self.view,
        };
        let view = (!self.last_shows && self.view.len() == image.data.len())
            .then_some(&kept)
            .filter(|v| outline.shown_in(v, step));
        let read = view.unwrap_or(image);
        let evidence = FooterEvidence {
            image: read,
            width,
            factor,
            fixed: votes.0,
            moving: votes.1,
            frames,
        };
        // The scan can finish with another layout, which region learning has no epochs for: the band then also
        // covers the bar as the last view shows it. The same control moved by a bounce (the same height and ends)
        // is not another layout.
        let mut stops = false;
        if !outline.shown_in(image, step) {
            let last = FooterEvidence { image, ..evidence };
            stops = view.is_some();
            if let Some((a, b, l, r)) = last.alternate_outline(top, bottom, cell) {
                let moved = (b - a).abs_diff(bottom - top) <= factor
                    && l.abs_diff(left) <= 2 * step
                    && r.abs_diff(right) <= 2 * step;
                if !moved {
                    top = top.min(a);
                    bottom = bottom.max(b);
                    stops = false;
                }
            }
        }
        // The straight section stops before the rounded ends. Allow a half-height
        // cap and one adjacent button diameter, so a separate corner toolbar
        // cannot lend its glyphs to an empty field across a stretch of page.
        let diameter = bottom - top;
        let reach = diameter + diameter.div_ceil(2);
        let group_left = left.saturating_sub(reach);
        let group_right = right.saturating_add(reach).min(image.width);
        let margin = bottom.div_ceil(factor);
        if !change.get(margin..)?.iter().any(|v| v / frames >= 0.9)
            || evidence.moving_text(margin, change.len())
            || !evidence.glyph_groups(top, bottom, group_left, group_right, (left + right) / 2)
        {
            return None;
        }
        // A neighbouring button can protrude above the field. Texture inside
        // its straight rim does not extend that rim onto the page.
        while top >= factor
            && evidence.columns().any(|x| {
                let sx = evidence.native_x(x);
                (group_left..group_right).contains(&sx)
                    && (sx < left || sx > right)
                    && evidence.ink(x, top / factor - 1, true)
            })
        {
            top = (top / factor - 1) * factor;
        }
        // Use the complete upper extent, including neighbouring buttons, when
        // deciding whether the moving pane could expose an earlier stroke.
        (!self
            .margin
            .unrevealed(margin, top / factor, width, change.len()))
        .then_some(Footer { top, stops })
    }
}

struct FooterEvidence<'a> {
    image: &'a Rgba<'a>,
    width: usize,
    factor: usize,
    fixed: &'a [f64],
    moving: &'a [f64],
    frames: f64,
}
impl FooterEvidence<'_> {
    fn columns(&self) -> impl Iterator<Item = usize> {
        (2..self.width - 2).step_by(4)
    }
    fn native_x(&self, x: usize) -> usize {
        (x * self.factor + self.factor / 2).min(self.image.width - 1)
    }
    fn held(&self, x: usize, y: usize) -> bool {
        let i = y * self.width + x;
        self.fixed[i] >= FIXED_PIXEL_SHARE * self.frames
            && self.fixed[i] >= STATIONARY_VOTE_RATIO * self.moving[i]
    }
    fn ink(&self, x: usize, y: usize, stationary: bool) -> bool {
        let i = y * self.width + x;
        let supported = if stationary {
            self.held(x, y)
        } else {
            self.moving[i] >= STATIONARY_VOTE_SHARE * self.frames && self.moving[i] > self.fixed[i]
        };
        let sy = (y * self.factor + self.factor / 2).min(self.image.height - 1);
        supported && texture(self.image, self.native_x(x), sy, self.factor, false)
    }
    fn moving_text(&self, from: usize, to: usize) -> bool {
        (from..to)
            .any(|y| self.columns().filter(|&x| self.ink(x, y, false)).count() >= FIXED_ROW_SAMPLES)
    }
    /// Whether stationary glyphs stand on both sides of `middle`, the control's centre, within `left..right`.
    fn glyph_groups(
        &self,
        top: usize,
        bottom: usize,
        left: usize,
        right: usize,
        middle: usize,
    ) -> bool {
        let mut rows = [0; 2];
        let mut columns = vec![false; self.width];
        for y in top / self.factor + 3..(bottom / self.factor).saturating_sub(2) {
            let mut ink = [false; 2];
            for x in self.columns() {
                let sx = self.native_x(x);
                if !(left..right).contains(&sx) {
                    continue;
                }
                let sy = (y * self.factor + self.factor / 2).min(self.image.height - 1);
                if self.ink(x, y, true) && texture(self.image, sx, sy, self.factor, true) {
                    ink[usize::from(sx >= middle)] = true;
                    columns[x] = true;
                }
            }
            for side in 0..2 {
                rows[side] += usize::from(ink[side]);
            }
        }
        let mut counts = [0; 2];
        for x in self.columns().filter(|&x| columns[x]) {
            counts[usize::from(self.native_x(x) >= middle)] += 1;
        }
        let lines = super::merge::VISIBLE_STRUCTURE_LINES as usize;
        rows.into_iter().chain(counts).all(|n| n >= lines)
    }

    fn alternate_outline(
        &self,
        top: usize,
        bottom: usize,
        cell: usize,
    ) -> Option<(usize, usize, usize, usize)> {
        let f = self.factor;
        let mut first = top / f;
        while first > 0
            && top / f - first < cell
            && self.columns().filter(|&x| self.held(x, first - 1)).count() >= FIXED_ROW_SAMPLES
        {
            first -= 1;
        }
        let middle = (top + bottom) / 2;
        let lower_from = self.image.height.saturating_sub(cell * f).max(middle);
        let width = self.image.width;
        let step = (width / 160).max(1);
        let mut lower = Vec::new();
        for y in lower_from..self.image.height {
            for line in horizontal_runs(self.image, y, step, bottom - top) {
                lower.push((y, line));
            }
        }
        for y in (first * f).max(1)..middle {
            for (sign, l, r) in horizontal_runs(self.image, y, step, bottom - top) {
                for &(end, (other, lo, hi)) in &lower {
                    let (left, right) = (l.max(lo), r.min(hi));
                    // The common straight section spans at least a diameter:
                    // the enclosing rounded control has room for two groups.
                    if sign != other
                        && right.saturating_sub(left) >= end - y
                        && self.glyph_groups(y, end, left, right, left + (right - left) / 2)
                    {
                        // Include the outside stroke if the matched edge was the
                        // second side of a narrow rim in this observation.
                        let start = ((y.saturating_sub(f)).max(1)..y)
                            .find(|&row| {
                                horizontal_runs(self.image, row, step, bottom - top)
                                    .into_iter()
                                    .any(|(s, l, r)| {
                                        s != sign
                                            && r.min(right).saturating_sub(l.max(left)) >= end - y
                                    })
                            })
                            .unwrap_or(y);
                        return Some((start, end, left, right));
                    }
                }
            }
        }
        None
    }
}

/// Continuous signed horizontal transitions in a native reference row.
fn horizontal_runs(
    image: &Rgba,
    y: usize,
    step: usize,
    minimum: usize,
) -> Vec<(i32, usize, usize)> {
    let mut runs = Vec::new();
    let mut start = 0;
    let mut sign = 0;
    for x in (0..image.width)
        .step_by(step)
        .chain(std::iter::once(image.width))
    {
        let next = if x == image.width {
            0
        } else {
            let d = delta(image.data, image.width, x, y);
            if d.abs() > EDGE {
                d.signum()
            } else {
                0
            }
        };
        if next != sign {
            if sign != 0 && x - start >= minimum {
                runs.push((sign, start, x));
            }
            start = x;
            sign = next;
        }
    }
    runs
}

fn delta(rgba: &[u8], width: usize, x: usize, y: usize) -> i32 {
    let i = (y * width + x) * 4;
    let j = i - width * 4;
    (0..3)
        .map(|k| rgba[i + k] as i32 - rgba[j + k] as i32)
        .sum()
}

/// Contrast across one four-analysis-pixel sampling interval, including its
/// endpoints so a thin glyph between two vote samples still has an edge.
fn texture(image: &Rgba, x: usize, y: usize, factor: usize, vertical: bool) -> bool {
    let mut lo = [255; 3];
    let mut hi = [0; 3];
    for k in -2..=2 {
        let at =
            |v: usize, limit: usize| v.saturating_add_signed(k * factor as isize).min(limit - 1);
        let (sx, sy) = if vertical {
            (x, at(y, image.height))
        } else {
            (at(x, image.width), y)
        };
        let p = (sy * image.width + sx) * 4;
        for c in 0..3 {
            lo[c] = lo[c].min(image.data[p + c]);
            hi[c] = hi[c].max(image.data[p + c]);
        }
    }
    (0..3).any(|c| hi[c] - lo[c] >= INK_CONTRAST)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 320;
    const H: usize = 200;
    const FRAMES: usize = 20;
    /// The resting bar: top row, height, left, right.
    const REST: (usize, usize, usize, usize) = (160, 30, 40, 280);

    /// Flat page with a control on it: filled at 200 from `top` for `height` rows over `left..right`, with a
    /// checkerboard glyph group near each end.
    fn paint(pixels: &mut [u8], (top, height, left, right): (usize, usize, usize, usize)) {
        for y in top..(top + height).min(H) {
            for x in left..right {
                let glyph = (top + 8..top + height - 8).contains(&y)
                    && ((left + 8..left + 32).contains(&x) || (right - 32..right - 8).contains(&x));
                let dark = glyph && (x / 4 + y / 4) % 2 == 0;
                let p = (y * W + x) * 4;
                pixels[p..p + 3].fill(if dark { 32 } else { 200 });
            }
        }
    }

    fn page(controls: &[(usize, usize, usize, usize)]) -> Vec<u8> {
        let mut pixels = vec![230; W * H * 4];
        for &c in controls {
            paint(&mut pixels, c);
        }
        pixels
    }

    /// Feeds `views` to `FooterOutlines` as the region learner does, handing over the reference buffer before each
    /// new view when the previous one showed the bar, and asks for the footer with the last view as the reference. `held`:
    /// the rows whose fixed votes say the screen stood still there across the recording.
    fn footer_of(views: &[Vec<u8>], held: std::ops::Range<usize>) -> Option<usize> {
        bar_of(views, held).map(|f| f.top)
    }

    /// Whether the bar's canvas stops at the kept view: None when no bar is learned.
    fn stops_of(views: &[Vec<u8>], held: std::ops::Range<usize>) -> Option<bool> {
        bar_of(views, held).map(|f| f.stops)
    }

    fn bar_of(views: &[Vec<u8>], held: std::ops::Range<usize>) -> Option<Footer> {
        let mut outlines = FooterOutlines::default();
        let mut reference = Vec::new();
        for v in views {
            if outlines.last_shows() {
                outlines.keep(&mut reference);
            }
            reference.clone_from(v);
            outlines.observe(v, W, H, 1, 24);
        }
        let still = |y: usize| held.contains(&y);
        let fixed: Vec<f64> = (0..W * H)
            .map(|i| if still(i / W) { FRAMES as f64 } else { 0. })
            .collect();
        let moving: Vec<f64> = fixed.iter().map(|&f| FRAMES as f64 - f).collect();
        let change: Vec<f64> = (0..H)
            .map(|y| if still(y) { 0. } else { FRAMES as f64 })
            .collect();
        let rgba = |data| Rgba {
            width: W,
            height: H,
            data,
        };
        outlines.footer(
            &rgba(&reference),
            24,
            1,
            W,
            (&fixed, &moving),
            views.len() as f64,
            &change,
        )
    }

    fn rest_then(last: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let mut views = vec![page(&[REST]); FRAMES - last.len()];
        views.extend_from_slice(last);
        views
    }

    /// A filled circle of radius `r` centred at (`cx`, `cy`), with a glyph across its middle.
    fn round_button(pixels: &mut [u8], cx: usize, cy: usize, r: usize) {
        for y in cy - r..=cy + r {
            for x in cx - r..=cx + r {
                let (dx, dy) = (x.abs_diff(cx), y.abs_diff(cy));
                if dx * dx + dy * dy <= r * r {
                    let glyph = dx < r / 2 && dy < r / 2 && (x / 4 + y / 4) % 2 == 0;
                    let p = (y * W + x) * 4;
                    pixels[p..p + 3].fill(if glyph { 32 } else { 200 });
                }
            }
        }
    }

    /// A page of small text (3 ink rows in every 6, words of 4-pixel strokes) over `rows`, scrolled by `offset`:
    /// dense enough that a screen row sees an edge in about a third of the frames.
    fn text_page(offset: usize, rows: std::ops::Range<usize>) -> Vec<u8> {
        let mut pixels = page(&[]);
        for y in rows {
            let (line, row) = ((y + offset) / 6, (y + offset) % 6);
            for x in 0..W {
                let word = (x / 6 + line * 7).wrapping_mul(2654435761) >> 13;
                if row < 3 && x % 6 < 4 && word % 3 != 0 {
                    let p = (y * W + x) * 4;
                    pixels[p..p + 3].fill(40);
                }
            }
        }
        pixels
    }

    /// The resting bar over text scrolling 5 rows a frame above it; `extra` paints more on each view.
    fn bar_over_text(extra: impl Fn(&mut [u8])) -> Vec<Vec<u8>> {
        (0..FRAMES)
            .map(|i| {
                let mut v = text_page(5 * i, 0..REST.0);
                paint(&mut v, REST);
                extra(&mut v);
                v
            })
            .collect()
    }

    #[test]
    fn scrolling_text_is_not_an_outline() {
        let views: Vec<_> = (0..FRAMES).map(|i| text_page(5 * i, 0..H)).collect();
        assert_eq!(footer_of(&views, 0..0), None);
    }

    #[test]
    fn text_scrolling_up_to_the_bar_does_not_move_its_top() {
        assert_eq!(footer_of(&bar_over_text(|_| {}), 160..190), Some(160));
    }

    #[test]
    fn glyph_rows_under_a_rim_do_not_join_the_rims() {
        // Label strokes on every other row from the row under the upper rim to the row above the lower one, so
        // every row from rim to rim holds an edge that stands still with the bar (bc_ip3's labels lie within one
        // analysis row of its rims).
        let views = bar_over_text(|v| {
            for y in 161..190 {
                for x in (48..72).chain(248..272) {
                    let p = (y * W + x) * 4;
                    v[p..p + 3].fill(if (y - 161) % 2 == 0 && x % 6 < 4 {
                        32
                    } else {
                        200
                    });
                }
            }
        });
        assert_eq!(footer_of(&views, 160..190), Some(160));
    }

    #[test]
    fn speckle_above_the_rim_is_not_the_rim() {
        // Two rows above the rim, every sample is dark in every other frame, its neighbours in the frames between
        // (bc_ip5: page content passing rows 2617 and 2618 above a rim at 2619). Each sample alone holds an edge in
        // half the frames; no frame holds a straight edge there.
        let views: Vec<_> = (0..FRAMES)
            .map(|i| {
                let mut v = page(&[REST]);
                for x in 0..W {
                    if (x / 2 + i) % 2 == 0 {
                        let p = (158 * W + x) * 4;
                        v[p..p + 3].fill(40);
                    }
                }
                v
            })
            .collect();
        assert_eq!(footer_of(&views, 160..190), Some(160));
    }

    /// A filled pill over `rows` and `cols` with one checkerboard label over `label` columns.
    fn pill(
        pixels: &mut [u8],
        rows: std::ops::Range<usize>,
        cols: std::ops::Range<usize>,
        label: std::ops::Range<usize>,
    ) {
        for y in rows.clone() {
            for x in cols.clone() {
                let glyph = (rows.start + 8..rows.end - 8).contains(&y) && label.contains(&x);
                let p = (y * W + x) * 4;
                pixels[p..p + 3].fill(if glyph && (x / 4 + y / 4) % 2 == 0 {
                    32
                } else {
                    200
                });
            }
        }
    }

    #[test]
    fn a_pill_with_one_label_over_moving_text_is_not_a_bar() {
        // new_ip_5: Safari's compact address pill, one centred label, the page's text moving on every side of it.
        let views: Vec<_> = (0..FRAMES)
            .map(|i| {
                let mut v = text_page(5 * i, 0..H);
                pill(&mut v, 160..190, 120..200, 148..172);
                v
            })
            .collect();
        assert_eq!(footer_of(&views, 160..190), None);
    }

    #[test]
    fn a_bubble_docked_over_a_still_page_is_not_a_bar() {
        // own_g: a link's status bubble in the bottom corner, its text across it, and nothing moving below it.
        let mut view = page(&[]);
        pill(&mut view, 170..198, 4..140, 12..132);
        assert_eq!(footer_of(&vec![view; FRAMES], 170..H), None);
    }

    #[test]
    fn a_separator_over_a_short_indicator_is_not_one_control() {
        // A full-width line at 150, tab icons below it on both sides, and a short indicator at 190..196: the
        // indicator's lower edge and the line share a straight section longer than the gap, but the line runs on
        // far past it.
        let mut view = page(&[]);
        for (rows, cols) in [(150..151, 0..W), (190..196, 120..200)] {
            for y in rows {
                for x in cols.clone() {
                    let p = (y * W + x) * 4;
                    view[p..p + 3].fill(40);
                }
            }
        }
        for y in 160..180 {
            for x in (60..90).chain(230..260) {
                if (x / 4 + y / 4) % 2 == 0 {
                    let p = (y * W + x) * 4;
                    view[p..p + 3].fill(32);
                }
            }
        }
        assert_eq!(footer_of(&vec![view; FRAMES], 150..197), None);
    }

    #[test]
    fn a_capsule_narrower_than_half_the_window_is_a_bar() {
        // A quarter of the width, centred: its straight section holds both glyph groups.
        let views = vec![page(&[(160, 30, 120, 200)]); FRAMES];
        assert_eq!(footer_of(&views, 160..190), Some(160));
    }

    #[test]
    fn a_capsule_beside_the_centre_is_a_bar() {
        let views = vec![page(&[(160, 30, 20, 140)]); FRAMES];
        assert_eq!(footer_of(&views, 160..190), Some(160));
    }

    #[test]
    fn a_round_button_is_not_a_bar() {
        let mut view = page(&[]);
        round_button(&mut view, 160, 175, 15);
        assert_eq!(footer_of(&vec![view; FRAMES], 160..191), None);
    }

    #[test]
    fn a_bar_is_read_by_its_rims_not_by_its_glyphs() {
        // Long straight glyph edges (a text line 60 px wide and 6 rows tall) also pair up; the bar's rims are
        // the longest straight edges.
        let mut view = page(&[REST]);
        for y in 172..178 {
            for x in 130..190 {
                let p = (y * W + x) * 4;
                view[p..p + 3].fill(32);
            }
        }
        assert_eq!(footer_of(&vec![view; FRAMES], 160..190), Some(160));
    }

    #[test]
    fn a_bar_read_at_rest_is_read_the_same_way() {
        assert_eq!(footer_of(&rest_then(&[]), 160..190), Some(160));
    }

    #[test]
    fn a_recording_that_stops_mid_bounce_keeps_its_bar() {
        // The window springs: its last views show the bar far from where it rested, out of the outline search's
        // reach. The bar the other frames established is still there.
        let away = page(&[(64, 30, 40, 280)]);
        let views = rest_then(&[away.clone(), away.clone(), away.clone(), away]);
        assert_eq!(footer_of(&views, 160..190), Some(160));
    }

    #[test]
    fn the_same_bar_moved_by_a_bounce_does_not_move_the_band() {
        // Within reach of the search, 6 rows up: the same control, not another layout.
        let moved = page(&[(154, 30, 40, 280)]);
        assert_eq!(footer_of(&rest_then(&[moved]), 136..190), Some(160));
    }

    #[test]
    fn the_bars_canvas_stops_at_the_kept_view_only_when_the_last_view_lost_the_bar() {
        let rest = vec![page(&[REST]); FRAMES];
        assert_eq!(
            stops_of(&rest, 160..190),
            Some(false),
            "the last view shows the bar"
        );
        let displaced = rest_then(&[page(&[(64, 30, 40, 280)])]);
        assert_eq!(
            stops_of(&displaced, 160..190),
            Some(true),
            "mid-bounce, out of reach"
        );
        let nudged = rest_then(&[page(&[(154, 30, 40, 280)])]);
        assert_eq!(
            stops_of(&nudged, 136..190),
            Some(true),
            "the same control moved"
        );
        let gone = rest_then(&vec![page(&[]); 6]);
        assert_eq!(stops_of(&gone, 160..190), Some(true), "dismissed");
        let compact = page(&[(150, 45, 20, 140)]);
        let relaid = rest_then(&[compact.clone(), compact]);
        assert_eq!(
            stops_of(&relaid, 140..195),
            Some(false),
            "another layout is a real last state"
        );
    }

    #[test]
    fn a_bar_that_leaves_for_good_is_still_learned() {
        // Today's behaviour, pinned, not endorsed: to the detector a bar that is dismissed for the rest of the
        // recording looks like one caught mid-bounce, so it is learned from the views that showed it and its band
        // stays fixed in the frames after it left. No recording has this; no guard was added.
        let views = rest_then(&vec![page(&[]); 6]);
        assert_eq!(footer_of(&views, 160..190), Some(160));
    }

    #[test]
    fn a_last_view_with_another_layout_widens_the_band() {
        // A taller compact capsule left of the centre, as the scan ends.
        let compact = page(&[(150, 45, 20, 140)]);
        assert_eq!(
            footer_of(&rest_then(&[compact.clone(), compact]), 140..195),
            Some(150)
        );
    }

    #[test]
    fn page_content_does_not_widen_the_band() {
        // The last view is mid-bounce and shows a card of the page where the search looks; its glyphs are not on
        // rows that stood still.
        let card = page(&[(64, 30, 40, 280), (120, 36, 10, 310)]);
        assert_eq!(
            footer_of(&rest_then(&[card.clone(), card]), 160..190),
            Some(160)
        );
    }

    #[test]
    fn a_compact_replacement_needs_both_ends_and_glyphs_in_their_shared_span() {
        const W: usize = 240;
        const H: usize = 168;
        let fixed = vec![20.; W * H];
        let moving = vec![0.; W * H];
        let detect = |right: usize, second_group: bool, close: bool| {
            let mut pixels = vec![240; W * H * 4];
            for y in 100..if close { 154 } else { H } {
                for x in 8..right {
                    let icon = ((12..36).contains(&x) || (second_group && (68..92).contains(&x)))
                        && (114..132).contains(&y)
                        && x % 8 < 4;
                    let p = (y * W + x) * 4;
                    pixels[p..p + 3].fill(if icon { 32 } else { 200 });
                }
            }
            let image = Rgba {
                width: W,
                height: H,
                data: &pixels,
            };
            FooterEvidence {
                image: &image,
                width: W,
                factor: 1,
                fixed: &fixed,
                moving: &moving,
                frames: 20.,
            }
            .alternate_outline(110, 150, 24)
        };

        assert_eq!(detect(108, true, true), Some((100, 154, 8, 108)));
        assert_eq!(detect(108, false, true), None);
        assert_eq!(detect(108, true, false), None);
        assert_eq!(detect(50, true, true), None);
    }
}
