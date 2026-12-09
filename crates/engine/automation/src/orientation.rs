//! How an image on a page is turned and mirrored, as `page.listImages` reads it and `image.edit`
//! takes it: `rotation` (0, 90, 180 or 270 degrees, clockwise) and `flipH` / `flipV` (mirrored left
//! to right, top to bottom), on the page as it is displayed (after its own rotation). One
//! orientation has several spellings (mirrored both ways is turned 180 degrees): a reading says it
//! with `flipV` false, and writing any spelling back gives the same picture.
//!
//! An orientation is a signed permutation matrix `(a, b, c, d)` in PDF's order (`x' = a·x + c·y`,
//! `y' = b·x + d·y`, y up), as `kition_pdf_edit::turn_about_centre` builds them.

/// A quarter turn clockwise `q` times.
fn turn(q: i32) -> [i32; 4] {
    match q.rem_euclid(4) {
        1 => [0, -1, 1, 0],
        2 => [-1, 0, 0, -1],
        3 => [0, 1, -1, 0],
        _ => [1, 0, 0, 1],
    }
}

/// Mirrored left to right and / or top to bottom.
fn mirror(h: bool, v: bool) -> [i32; 4] {
    [if h { -1 } else { 1 }, 0, 0, if v { -1 } else { 1 }]
}

/// `m` after `n`.
fn mul(m: [i32; 4], n: [i32; 4]) -> [i32; 4] {
    [m[0] * n[0] + m[2] * n[1], m[1] * n[0] + m[3] * n[1], m[0] * n[2] + m[2] * n[3], m[1] * n[2] + m[3] * n[3]]
}

/// The inverse of a signed permutation: its transpose.
fn inverse(m: [i32; 4]) -> [i32; 4] {
    [m[0], m[2], m[1], m[3]]
}

/// The quarter turns and left-to-right mirror an orientation is (mirrored after turning).
fn split(m: [i32; 4]) -> (i32, bool) {
    let mirrored = m[0] * m[3] - m[1] * m[2] < 0;
    let turned = if mirrored { mul(mirror(true, false), m) } else { m };
    ((0..4).find(|q| turn(*q) == turned).unwrap_or(0), mirrored)
}

/// The orientation of an image placed by `matrix` (its unit square to user space), rounded to the
/// nearest quarter turn.
fn of_matrix(matrix: [f64; 6]) -> [i32; 4] {
    let sign = |v: f64| if v < 0.0 { -1 } else { 1 };
    let (a, b, c, d) = (matrix[0], matrix[1], matrix[2], matrix[3]);
    let x = if a.abs() >= b.abs() { [sign(a), 0] } else { [0, sign(b)] };
    let y = if d.abs() >= c.abs() { [0, sign(d)] } else { [sign(c), 0] };
    [x[0], x[1], y[0], y[1]]
}

/// The orientation an image placed by `matrix` shows on a page displayed turned `page_rotation`
/// degrees clockwise: `(rotation, flipH, flipV)`.
pub(crate) fn read(matrix: [f64; 6], page_rotation: i64) -> (i64, bool, bool) {
    let shown = mul(turn((page_rotation / 90) as i32), of_matrix(matrix));
    let (q, h) = split(shown);
    (i64::from(q) * 90, h, false)
}

/// The quarter turns and mirrors (`turn_about_centre`'s, in user space) that take an image placed
/// by `matrix` to show `rotation`, `flip_h` and `flip_v` on a page displayed turned
/// `page_rotation` degrees: `None` when it shows so already.
pub(crate) fn change(matrix: [f64; 6], page_rotation: i64, rotation: i64, flip_h: bool, flip_v: bool) -> Option<(i32, bool)> {
    let page = turn((page_rotation / 90) as i32);
    let now = mul(page, of_matrix(matrix));
    let want = mul(mirror(flip_h, flip_v), turn((rotation / 90) as i32));
    let shown = mul(want, inverse(now));
    let user = mul(inverse(page), mul(shown, page));
    let (q, h) = split(user);
    (q != 0 || h).then_some((q, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_orientation_reads_back_as_written() {
        for page in [0, 90, 180, 270] {
            for rotation in [0, 90, 180, 270] {
                for (h, v) in [(false, false), (true, false), (false, true), (true, true)] {
                    let upright = [10.0, 0.0, 0.0, 20.0, 5.0, 5.0];
                    let m = match change(upright, page, rotation, h, v) {
                        None => upright,
                        Some((q, mirrored)) => {
                            let t = mul(mirror(mirrored, false), turn(q));
                            let (a, b, c, d) = (f64::from(t[0]), f64::from(t[1]), f64::from(t[2]), f64::from(t[3]));
                            [a * 10.0, b * 10.0, c * 20.0, d * 20.0, 0.0, 0.0]
                        }
                    };
                    let read_back = read(m, page);
                    assert_eq!(change(m, page, read_back.0, read_back.1, read_back.2), None, "{page} {rotation} {h} {v}");
                    assert_eq!(change(m, page, rotation, h, v), None, "{page} {rotation} {h} {v}: shows what was written");
                }
            }
        }
        assert_eq!(read([10.0, 0.0, 0.0, 20.0, 0.0, 0.0], 0), (0, false, false));
        assert_eq!(read([-10.0, 0.0, 0.0, 20.0, 0.0, 0.0], 0), (0, true, false));
        assert_eq!(read([0.0, -10.0, 20.0, 0.0, 0.0, 0.0], 0), (90, false, false));
    }
}
