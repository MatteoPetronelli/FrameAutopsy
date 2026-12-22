//! Min/max decimation: one low and one high point per pixel column, so a one-frame spike survives any zoom level.

/// The points to draw for `range` of the series `(xs, ys)` on `columns` pixels: at most `2 * columns + 2`, in order.
/// `xs` never decreases. The nearest point on each side of the range is kept so the line reaches the edges.
pub fn decimate(xs: &[f64], ys: &[f32], range: (f64, f64), columns: usize) -> Vec<[f64; 2]> {
    let point = |i: usize| [xs[i], f64::from(ys[i])];
    let n = xs.len().min(ys.len());
    let from = xs[..n].partition_point(|&x| x < range.0);
    let to = xs[..n].partition_point(|&x| x <= range.1);
    let mut out = Vec::with_capacity(2 * columns + 2);
    if from > 0 {
        out.push(point(from - 1));
    }
    if to - from <= 2 * columns {
        out.extend((from..to).map(point));
    } else {
        let width = (range.1 - range.0) / columns as f64;
        let column = |i: usize| (((xs[i] - range.0) / width) as usize).min(columns - 1);
        let mut i = from;
        while i < to {
            let c = column(i);
            let (mut low, mut high) = (i, i);
            while i < to && column(i) == c {
                if ys[i] < ys[low] {
                    low = i;
                }
                if ys[i] > ys[high] {
                    high = i;
                }
                i += 1;
            }
            out.push(point(low.min(high)));
            if low != high {
                out.push(point(low.max(high)));
            }
        }
    }
    if to < n {
        out.push(point(to));
    }
    out
}
