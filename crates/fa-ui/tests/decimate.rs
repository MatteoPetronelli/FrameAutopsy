use fa_ui::decimate::decimate;

fn series(n: usize) -> (Vec<f64>, Vec<f32>) {
    let xs = (0..n).map(|i| i as f64 * 0.007).collect();
    let ys = (0..n).map(|i| 6.9 + (i * 7919 % 100) as f32 / 1000.0);
    (xs, ys.collect())
}

fn check(points: &[[f64; 2]], columns: usize) {
    assert!(points.len() <= 2 * columns + 2, "{}", points.len());
    assert!(points.windows(2).all(|w| w[0][0] <= w[1][0]), "x goes back");
}

#[test]
fn a_one_frame_spike_and_dip_survive_at_every_width() {
    let (xs, mut ys) = series(100_000);
    ys[54_321] = 80.0;
    ys[54_322] = 0.5;
    for columns in [1, 10, 333, 1000, 3000] {
        let p = decimate(&xs, &ys, (0.0, *xs.last().unwrap()), columns);
        check(&p, columns);
        assert!(p.contains(&[xs[54_321], 80.0]) && p.contains(&[xs[54_322], 0.5]));
    }
}

#[test]
fn a_zoom_keeps_one_neighbour_on_each_side_and_every_point_when_they_fit() {
    let (xs, ys) = series(1000);
    let p = decimate(&xs, &ys, (xs[100], xs[109]), 50);
    check(&p, 50);
    assert_eq!((p.len(), p[0][0], p[11][0]), (12, xs[99], xs[110]));
    let p = decimate(&xs, &ys, (xs[100], xs[899]), 50);
    check(&p, 50);
    assert_eq!((p[0][0], p[p.len() - 1][0]), (xs[99], xs[900]));
}

#[test]
fn empty_and_out_of_range_series_do_not_panic() {
    assert!(decimate(&[], &[], (0.0, 1.0), 10).is_empty());
    let (xs, ys) = series(10);
    assert_eq!(decimate(&xs, &ys, (100.0, 200.0), 10).len(), 1);
    // Frames sharing one timestamp.
    let p = decimate(&[1.0; 100], &[2.0; 100], (1.0, 1.0), 10);
    check(&p, 10);
}
