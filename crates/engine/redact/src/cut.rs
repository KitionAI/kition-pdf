//! Cutting the covered part out of a path. A clip alone hides what a path draws under a region
//! but leaves its coordinates in the file, and outlined words, handwriting and signatures are
//! nothing but coordinates: the part of an outline that runs inside a region is taken out.
//!
//! What is left draws the same outside the regions, and is drawn with the regions clipped out:
//! - a filled (or clipping) outline is closed along a straight line between the points where it
//!   goes in and comes out. Both lines lie in the region, so nothing outside it changes;
//! - a stroked one is interrupted there.
//!
//! An outline that only surrounds a region (a page background) keeps its coordinates: they tell
//! nothing of what is inside.

use kition_pdf_content::{Matrix, Op, num};

/// What the outline is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    /// Filling or clipping: every subpath counts as closed.
    Area,
    /// Stroking.
    Line,
}

/// The distance in points a flattened curve may leave the curve.
const FLATNESS: f64 = 0.02;

type Xy = (f64, f64);

/// A point in the content's space (as written) and in the regions' space.
#[derive(Clone, Copy, Debug)]
struct Point {
    own: Xy,
    page: Xy,
}

fn mix(a: Xy, b: Xy, t: f64) -> Xy {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

impl Point {
    fn mix(a: Point, b: Point, t: f64) -> Point {
        Point { own: mix(a.own, b.own, t), page: mix(a.page, b.page, t) }
    }

    fn same(self, other: Point) -> bool {
        self.own == other.own
    }
}

#[derive(Clone, Copy, Debug)]
enum Segment {
    Line(Point),
    Curve(Point, Point, Point),
}

impl Segment {
    fn end(&self) -> Point {
        match self {
            Segment::Line(p) | Segment::Curve(_, _, p) => *p,
        }
    }
}

#[derive(Clone, Debug)]
struct Subpath {
    start: Point,
    segments: Vec<Segment>,
    closed: bool,
}

/// Adds a segment to the last subpath, or to a new one from `resume`.
fn add(out: &mut Vec<Subpath>, resume: &mut Option<Point>, segment: Segment) -> Option<()> {
    if let Some(start) = resume.take() {
        out.push(Subpath { start, segments: Vec::new(), closed: false });
    }
    out.last_mut().map(|s| s.segments.push(segment))
}

/// The path's subpaths, or `None` when an operator's operands can't be read.
fn subpaths(ops: &[Op], ctm: &Matrix) -> Option<Vec<Subpath>> {
    let at = |x: f64, y: f64| Point { own: (x, y), page: ctm.apply(x, y) };
    let mut out: Vec<Subpath> = Vec::new();
    // Where the next segment starts when no `m` comes first (after `h` or `re`).
    let mut resume: Option<Point> = None;
    for op in ops {
        match op.op.as_slice() {
            b"m" => {
                let [x, y] = op.nums::<2>()?;
                resume = None;
                out.push(Subpath { start: at(x, y), segments: Vec::new(), closed: false });
            }
            b"l" => {
                let [x, y] = op.nums::<2>()?;
                add(&mut out, &mut resume, Segment::Line(at(x, y)))?;
            }
            b"c" => {
                let [a, b, c, d, e, f] = op.nums::<6>()?;
                add(&mut out, &mut resume, Segment::Curve(at(a, b), at(c, d), at(e, f)))?;
            }
            b"v" => {
                let [c, d, e, f] = op.nums::<4>()?;
                let from = resume.or_else(|| out.last().map(end_of))?;
                add(&mut out, &mut resume, Segment::Curve(from, at(c, d), at(e, f)))?;
            }
            b"y" => {
                let [a, b, e, f] = op.nums::<4>()?;
                add(&mut out, &mut resume, Segment::Curve(at(a, b), at(e, f), at(e, f)))?;
            }
            b"h" => {
                if resume.is_none() {
                    let s = out.last_mut()?;
                    s.closed = true;
                    resume = Some(s.start);
                }
            }
            b"re" => {
                let [x, y, w, h] = op.nums::<4>()?;
                let start = at(x, y);
                out.push(Subpath {
                    start,
                    segments: vec![Segment::Line(at(x + w, y)), Segment::Line(at(x + w, y + h)), Segment::Line(at(x, y + h))],
                    closed: true,
                });
                resume = Some(start);
            }
            _ => {}
        }
    }
    Some(out)
}

fn end_of(s: &Subpath) -> Point {
    s.segments.last().map_or(s.start, Segment::end)
}

/// The part of the line `a`–`b` inside the region (its border is outside), as a range of `t`.
fn inside(a: Xy, b: Xy, r: &[f64; 4]) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, d, lo, hi) in [(a.0, b.0 - a.0, r[0], r[2]), (a.1, b.1 - a.1, r[1], r[3])] {
        if d == 0.0 {
            if p <= lo || p >= hi {
                return None;
            }
            continue;
        }
        let (u, v) = ((lo - p) / d, (hi - p) / d);
        t0 = t0.max(u.min(v));
        t1 = t1.min(u.max(v));
    }
    (t0 < t1).then_some((t0, t1))
}

/// The curve as lines, when it may run inside the region.
fn flattened(from: Point, segment: Segment, r: &[f64; 4]) -> Option<Vec<Point>> {
    let Segment::Curve(b, c, d) = segment else { return None };
    let pts = [from.page, b.page, c.page, d.page];
    let x = pts.iter().map(|p| p.0);
    let y = pts.iter().map(|p| p.1);
    let low = (x.clone().fold(f64::MAX, f64::min), y.clone().fold(f64::MAX, f64::min));
    let high = (x.fold(f64::MIN, f64::max), y.fold(f64::MIN, f64::max));
    if high.0 <= r[0] || low.0 >= r[2] || high.1 <= r[1] || low.1 >= r[3] {
        return None;
    }
    let bend = |p: Xy, q: Xy, s: Xy| ((p.0 - 2.0 * q.0 + s.0).powi(2) + (p.1 - 2.0 * q.1 + s.1).powi(2)).sqrt();
    let steps = (0.75 * bend(pts[0], pts[1], pts[2]).max(bend(pts[1], pts[2], pts[3])) / FLATNESS).sqrt().ceil().clamp(1.0, 400.0) as usize;
    let on = |t: f64| {
        let (ab, bc, cd) = (Point::mix(from, b, t), Point::mix(b, c, t), Point::mix(c, d, t));
        Point::mix(Point::mix(ab, bc, t), Point::mix(bc, cd, t), t)
    };
    Some((1..=steps).map(|i| if i == steps { d } else { on(i as f64 / steps as f64) }).collect())
}

/// One run of a subpath outside the region.
struct Run {
    start: Point,
    segments: Vec<Segment>,
}

/// `s` without what runs inside the region, or `None` when nothing of it does.
fn cut(s: &Subpath, r: &[f64; 4], usage: Use) -> Option<Vec<Subpath>> {
    let closed = s.closed || usage == Use::Area;
    // The segments as they are drawn: curves that may enter the region as lines.
    let mut segments: Vec<Segment> = Vec::new();
    let mut from = s.start;
    for seg in &s.segments {
        match flattened(from, *seg, r) {
            Some(points) => segments.extend(points.into_iter().map(Segment::Line)),
            None => segments.push(*seg),
        }
        from = seg.end();
    }
    if closed && !from.same(s.start) {
        segments.push(Segment::Line(s.start));
    }
    let mut runs: Vec<Run> = Vec::new();
    let mut entered = false;
    // Is the last run still being drawn?
    let mut open = false;
    let mut from = s.start;
    for seg in segments {
        let to = seg.end();
        let mut go_on = |start: Point, seg: Segment, open: &mut bool| {
            if !*open {
                runs.push(Run { start, segments: Vec::new() });
                *open = true;
            }
            if let Some(run) = runs.last_mut() {
                run.segments.push(seg);
            }
        };
        match seg {
            Segment::Line(_) => match inside(from.page, to.page, r) {
                None => go_on(from, seg, &mut open),
                Some((t0, t1)) => {
                    entered = true;
                    if t0 > 0.0 {
                        go_on(from, Segment::Line(Point::mix(from, to, t0)), &mut open);
                    }
                    open = false;
                    if t1 < 1.0 {
                        go_on(Point::mix(from, to, t1), seg, &mut open);
                    }
                }
            },
            Segment::Curve(..) => go_on(from, seg, &mut open),
        }
        from = to;
    }
    if !entered {
        // A lone point inside the region draws a dot (round caps), and names a place.
        let dot = s.segments.is_empty() && s.start.page.0 > r[0] && s.start.page.0 < r[2] && s.start.page.1 > r[1] && s.start.page.1 < r[3];
        return dot.then(Vec::new);
    }
    // A closed outline has no beginning: what runs up to its start point goes on from there.
    if closed && runs.len() > 1 && open && runs.first().is_some_and(|f| f.start.same(s.start)) {
        let first = runs.remove(0);
        if let Some(last) = runs.last_mut() {
            last.segments.extend(first.segments);
        }
    }
    Some(match usage {
        Use::Line => runs.into_iter().map(|run| Subpath { start: run.start, segments: run.segments, closed: false }).collect(),
        Use::Area => {
            let mut runs = runs.into_iter();
            match runs.next() {
                None => Vec::new(),
                Some(first) => {
                    let mut whole = Subpath { start: first.start, segments: first.segments, closed: true };
                    for run in runs {
                        whole.segments.push(Segment::Line(run.start));
                        whole.segments.extend(run.segments);
                    }
                    vec![whole]
                }
            }
        }
    })
}

fn write(paths: &[Subpath]) -> Vec<Op> {
    let xy = |p: &Point| [num(p.own.0), num(p.own.1)];
    let mut out = Vec::new();
    for s in paths {
        out.push(Op::new("m", xy(&s.start).to_vec()));
        for seg in &s.segments {
            out.push(match seg {
                Segment::Line(p) => Op::new("l", xy(p).to_vec()),
                Segment::Curve(b, c, d) => Op::new("c", [xy(b), xy(c), xy(d)].concat()),
            });
        }
        if s.closed {
            out.push(Op::new("h", Vec::new()));
        }
    }
    out
}

/// The path `ops` (construction operators only) without what of its outline runs inside the
/// regions, or `None` when none of it does. `close`: the painting operator closes the last
/// subpath first (`s`, `b`, `b*`).
pub(crate) fn cut_out(ops: &[Op], ctm: &Matrix, regions: &[[f64; 4]], usage: Use, close: bool) -> Option<Vec<Op>> {
    let Some(mut paths) = subpaths(ops, ctm) else {
        // Operands no reader could follow: nothing of it is kept.
        return Some(Vec::new());
    };
    if close && let Some(last) = paths.last_mut() {
        last.closed = true;
    }
    let mut changed = false;
    for r in regions {
        let mut next = Vec::with_capacity(paths.len());
        for s in paths {
            match cut(&s, r, usage) {
                None => next.push(s),
                Some(parts) => {
                    changed = true;
                    next.extend(parts);
                }
            }
        }
        paths = next;
    }
    changed.then(|| write(&paths))
}

/// How many of the path's points lie inside a region, further than `slack` from its border.
/// Points on the border of another region don't count: that is where outlines were cut and
/// where the clips turn that cut the regions out.
pub(crate) fn points_inside(ops: &[Op], ctm: &Matrix, regions: &[[f64; 4]], slack: f64) -> usize {
    let deep = |p: Xy, r: &[f64; 4]| p.0 > r[0] + slack && p.0 < r[2] - slack && p.1 > r[1] + slack && p.1 < r[3] - slack;
    let near = |p: Xy, r: &[f64; 4]| p.0 >= r[0] - slack && p.0 <= r[2] + slack && p.1 >= r[1] - slack && p.1 <= r[3] + slack;
    let within = |p: Xy| regions.iter().any(|r| deep(p, r)) && !regions.iter().any(|r| near(p, r) && !deep(p, r));
    subpaths(ops, ctm)
        .unwrap_or_default()
        .iter()
        .flat_map(|s| std::iter::once(s.start).chain(s.segments.iter().map(Segment::end)))
        .filter(|p| within(p.page))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(src: &str) -> Vec<Op> {
        kition_pdf_content::parse(src.as_bytes()).ops
    }

    fn cut_str(src: &str, regions: &[[f64; 4]], usage: Use) -> Option<String> {
        cut_out(&path(src), &Matrix::IDENTITY, regions, usage, false)
            .map(|ops| String::from_utf8(kition_pdf_content::serialize_ops(&ops)).unwrap().replace('\n', " ").trim_end().to_owned())
    }

    const R: [f64; 4] = [10.0, 10.0, 20.0, 20.0];

    #[test]
    fn outlines_outside_or_around_a_region_stay_as_they_are() {
        assert_eq!(cut_str("0 0 m 30 0 l", &[R], Use::Line), None);
        assert_eq!(cut_str("0 0 30 30 re", &[R], Use::Area), None, "it surrounds the region");
        assert_eq!(cut_str("10 0 m 10 30 l", &[R], Use::Line), None, "along the border");
        assert_eq!(cut_str("0 0 m 0 40 40 40 40 0 c", &[R], Use::Line), None, "a curve around it");
    }

    #[test]
    fn lines_are_interrupted_under_a_region() {
        assert_eq!(cut_str("0 15 m 30 15 l", &[R], Use::Line).unwrap(), "0 15 m 10 15 l 20 15 m 30 15 l");
        assert_eq!(cut_str("0 15 m 14 16 l 13 12 l 30 12 l", &[R], Use::Line).unwrap(), "0 15 m 10 15.7143 l 20 12 m 30 12 l");
        assert_eq!(cut_str("12 12 m 18 18 l", &[R], Use::Line).unwrap(), "", "all of it is under the region");
        assert_eq!(cut_str("12 12 m 12 12 l", &[R], Use::Line).unwrap(), "", "a dot, with round caps");
        assert_eq!(cut_str("15 15 m", &[R], Use::Line).unwrap(), "");
        // Two regions, one after the other.
        assert_eq!(cut_str("0 15 m 60 15 l", &[R, [30.0, 10.0, 40.0, 20.0]], Use::Line).unwrap(), "0 15 m 10 15 l 20 15 m 30 15 l 40 15 m 60 15 l");
    }

    #[test]
    fn a_closed_line_keeps_its_first_corner_joined() {
        // The square's right side runs through the region; its start corner stays inside a run.
        assert_eq!(cut_str("0 0 15 30 re", &[R], Use::Line).unwrap(), "15 20 m 15 30 l 0 30 l 0 0 l 15 0 l 15 10 l");
    }

    #[test]
    fn areas_are_closed_straight_under_a_region() {
        // An arrow whose tip and notch are under the region.
        assert_eq!(cut_str("0 12 m 15 12 l 13 15 l 15 18 l 0 18 l h", &[R], Use::Area).unwrap(), "10 18 m 0 18 l 0 12 l 10 12 l h");
        // Two dips into it from below: each is closed on its own, the outside keeps its shape.
        assert_eq!(
            cut_str("0 0 m 11 15 l 12 0 l 18 15 l 30 0 l h", &[R], Use::Area).unwrap(),
            "11.3333 10 m 12 0 l 16 10 l 20 12.5 l 30 0 l 0 0 l 10 13.6364 l h"
        );
        assert_eq!(cut_str("12 12 2 2 re 0 0 5 5 re", &[R], Use::Area).unwrap(), "0 0 m 5 0 l 5 5 l 0 5 l h");
    }

    #[test]
    fn curves_that_enter_a_region_lose_what_is_inside() {
        let ops = cut_out(&path("0 15 m 5 40 25 -10 30 15 c"), &Matrix::IDENTITY, &[R], Use::Line, false).unwrap();
        assert!(ops.iter().all(|o| o.is("m") || o.is("l")), "lines, not the curve they came from");
        assert_eq!(points_inside(&ops, &Matrix::IDENTITY, &[R], 0.001), 0);
        assert_eq!(ops.iter().filter(|o| o.is("m")).count(), 2, "before and after the region");
        assert_eq!(ops.first().unwrap().nums::<2>(), Some([0.0, 15.0]));
        assert_eq!(ops.last().unwrap().nums::<2>(), Some([30.0, 15.0]));
    }

    #[test]
    fn overlapping_regions_leave_nothing_inside_either() {
        let regions = [R, [10.0, 18.0, 20.0, 28.0]];
        let zigzag = "0 14 m 15 14 l 12 22 l 17 25 l 30 25 l 30 0 l h";
        for usage in [Use::Area, Use::Line] {
            let ops = cut_out(&path(zigzag), &Matrix::IDENTITY, &regions, usage, false).unwrap();
            assert_eq!(points_inside(&ops, &Matrix::IDENTITY, &regions, 0.001), 0, "{ops:?}");
            for gone in [[15.0, 14.0], [12.0, 22.0], [17.0, 25.0]] {
                assert!(ops.iter().all(|o| o.nums::<2>() != Some(gone)), "{gone:?}");
            }
        }
        assert_eq!(points_inside(&path(zigzag), &Matrix::IDENTITY, &regions, 0.001), 3);
    }

    #[test]
    fn the_region_is_in_page_space_whatever_the_matrix() {
        let ctm = Matrix([0.0, 2.0, -2.0, 0.0, 30.0, 0.0]);
        // (x, y) lands on (30 - 2y, 2x): the line x = 7.5 runs along page y = 15.
        let ops = cut_out(&path("7.5 0 m 7.5 15 l"), &ctm, &[R], Use::Line, false).unwrap();
        let s = String::from_utf8(kition_pdf_content::serialize_ops(&ops)).unwrap().replace('\n', " ");
        assert_eq!(s.trim_end(), "7.5 0 m 7.5 5 l 7.5 10 m 7.5 15 l");
    }

    #[test]
    fn a_path_going_on_after_it_was_closed_is_read() {
        // The line after `h` starts at the rectangle's corner, which is not written.
        assert_eq!(cut_str("0 0 5 5 re 30 30 l", &[R], Use::Line).unwrap(), "0 0 m 5 0 l 5 5 l 0 5 l h 0 0 m 10 10 l 20 20 m 30 30 l");
        assert_eq!(cut_str("0 0 m 5 0 l h 15 0 15 15 v", &[R], Use::Line).unwrap().matches('m').count(), 2);
    }
}
