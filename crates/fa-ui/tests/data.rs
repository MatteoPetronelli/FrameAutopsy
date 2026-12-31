mod common;

use fa_ui::data::{date, duration, Lows, Reader, SessionRow};
use fa_ui::export::{incident_json, incident_markdown, session_json, session_markdown, write_new};
use fa_ui::live::{by_process, fresh};
use std::path::PathBuf;

const START: u64 = 1_797_000_000_000;

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fa-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn reader(dir: &std::path::Path) -> Reader {
    Reader {
        store: dir.join("store.db"),
        health: dir.join("health"),
    }
}

#[test]
fn a_session_of_several_periods_is_one_row_with_whole_session_lows() {
    let dir = folder("rows");
    let mut s = common::open(&dir.join("store.db"));
    common::session(&mut s, "Jeu A", START, 100_000, 20_000);
    common::session(&mut s, "Jeu B", START + 86_400_000, 500, 1_000);
    let r = reader(&dir);
    let rows = r.sessions().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].game, "Jeu B", "newest first");
    let mut a = rows[1].clone();
    assert_eq!(
        (a.periods.len(), a.incidents, &a.lows),
        (2, 5, &Lows::Pending)
    );
    assert_eq!(a.cells()[4], "calcul…");
    a.lows = r.lows(a.session).unwrap();
    let Lows::Known(l) = a.lows else { panic!() };
    assert_eq!(l.frames, 100_000);
    let c = a.cells();
    assert_eq!(c[0], date(START));
    assert_eq!(
        (c[1].as_str(), c[2].as_str(), c[6].as_str()),
        ("Jeu A", "11 min", "5")
    );
    assert_eq!(c[3], "143,9");
    assert!(c[4].contains(',') && !c[4].contains('.'), "{c:?}");
}

#[test]
fn a_session_without_frametimes_says_so_and_gives_no_low() {
    let dir = folder("noframes");
    let mut s = common::open(&dir.join("store.db"));
    let mut a = fa_core::summary::Accumulator::new(1000);
    a.push(10);
    s.insert_summary("Ancien", START, START + 1000, &a.take().unwrap())
        .unwrap();
    let r = reader(&dir);
    let v = r.session(START).unwrap();
    assert_eq!(v.row.lows, Lows::Missing);
    assert!(v.xs.is_empty());
    let c = v.row.cells();
    assert_eq!((c[3].as_str(), c[4].as_str()), ("100,0", "non enregistré"));
    assert!(session_markdown(&v).contains("Frametimes non enregistrés"));
}

#[test]
fn markers_and_probes_sit_on_the_timeline() {
    let dir = folder("timeline");
    let mut s = common::open(&dir.join("store.db"));
    common::session(&mut s, "Jeu", START, 6_000, 2_000);
    let v = reader(&dir).session(START).unwrap();
    assert_eq!((v.xs.len(), v.markers.len(), v.probes.len()), (6_000, 3, 3));
    for m in &v.markers {
        let i = v.xs.partition_point(|&x| x < m.at_s - 1e-3);
        assert!(
            (f64::from(v.ys[i]) - m.worst_ms.unwrap()).abs() < 1e-2,
            "{m:?}"
        );
    }
    let i = reader(&dir).incident(v.markers[1].id).unwrap();
    assert!((i.worst_ms - 80.0).abs() < 1e-6 && i.game == "Jeu");
    let peak = i.series[0]
        .1
        .iter()
        .copied()
        .reduce(|a, b| if b[1] > a[1] { b } else { a });
    assert!(
        peak.unwrap()[0].abs() <= 0.011,
        "the DPC burst is at the spike"
    );
}

#[test]
fn missing_and_incompatible_stores_get_a_french_message() {
    let dir = folder("messages");
    let r = reader(&dir);
    assert!(r.sessions().unwrap_err().starts_with("Aucune donnée"));
    drop(common::open(&r.store));
    assert!(r.sessions().unwrap().is_empty());
    let db = std::fs::read(&r.store).unwrap();
    // `user_version` is the big-endian u32 at byte 60 of the SQLite header.
    let mut newer = db.clone();
    newer[60..64].copy_from_slice(&9u32.to_be_bytes());
    std::fs::write(&r.store, newer).unwrap();
    assert!(r
        .sessions()
        .unwrap_err()
        .starts_with("Version incompatible"));
}

#[test]
fn reports_are_listed_newest_first_without_the_baseline() {
    let dir = folder("reports");
    let h = dir.join("health");
    std::fs::create_dir_all(&h).unwrap();
    for f in [
        "20261122T101500Z.json",
        "20261222T101500Z.json",
        "baseline.json",
        "x.tmp",
    ] {
        std::fs::write(h.join(f), "{").unwrap();
    }
    let names: Vec<_> = reader(&dir)
        .reports()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["20261222T101500Z.json", "20261122T101500Z.json"]);
}

/// Compares with `tests/golden/<name>`; `UPDATE_GOLDEN=1` rewrites it. Local dates depend on the time zone.
fn golden(name: &str, actual: &str, dates: &[u64]) {
    let mut actual = actual.to_owned();
    for d in dates {
        actual = actual.replace(&date(*d), "<date>");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
    }
    let want = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(want, actual, "golden mismatch: {name}");
}

#[test]
fn exports_match_the_golden_files() {
    let dir = folder("export");
    let mut s = common::open(&dir.join("store.db"));
    common::session(&mut s, "Jeu | test", START, 40, 20);
    let r = reader(&dir);
    let v = r.session(START).unwrap();
    let i = r.incident(v.markers[0].id).unwrap();
    let dates = [START, v.row.end_ms, v.markers[0].ts_ms];
    let pretty = |j: &serde_json::Value| serde_json::to_string_pretty(j).unwrap() + "\n";
    golden("session.md", &session_markdown(&v), &dates);
    golden("session.json", &pretty(&session_json(&v)), &[]);
    golden("incident.md", &incident_markdown(&i), &dates);
    let j = incident_json(&i);
    assert_eq!(j["frames"].as_array().unwrap().len(), i.frames.len());
    assert_eq!(j["context"]["power"], "ac");
}

#[test]
fn an_incident_over_lost_events_is_marked_everywhere() {
    let dir = folder("uncertain");
    let mut s = common::open(&dir.join("store.db"));
    common::session_with(&mut s, "Jeu", START, 40, 20, true);
    common::session(&mut s, "Jeu", START + 86_400_000, 40, 20);
    let r = reader(&dir);
    let v = r.session(START).unwrap();
    assert!(v.markers.iter().all(|m| m.uncertain) && v.markers.len() == 2);
    assert!(v.warning().unwrap().contains("2 incident(s)"));
    let i = r.incident(v.markers[0].id).unwrap();
    let dates = [START, v.row.end_ms, v.markers[0].ts_ms];
    golden("session-uncertain.md", &session_markdown(&v), &dates);
    golden("incident-uncertain.md", &incident_markdown(&i), &dates);
    let j = session_json(&v);
    assert_eq!(
        (&j["uncertain_incidents"], &j["incidents"][0]["uncertain"]),
        (&2.into(), &true.into())
    );
    assert_eq!(incident_json(&i)["uncertain"], true);

    let clean = r.session(START + 86_400_000).unwrap();
    assert_eq!(clean.warning(), None);
    assert_eq!(session_json(&clean)["uncertain_incidents"], 0);
}

#[test]
fn an_export_never_replaces_a_file_and_leaves_nothing_behind_on_error() {
    let dir = folder("write");
    let p = dir.join("a.md");
    write_new(&p, "un").unwrap();
    assert!(write_new(&p, "deux").is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "un");
    assert!(write_new(&dir.join("absent").join("b.md"), "x").is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn the_live_ring_is_unrolled_per_process_and_an_old_heartbeat_is_stale() {
    let mut slot = [0u64; fa_sync::layout::FRAME_WORDS];
    let ring = slot.len() - 1;
    let total = ring + 3;
    for i in 0..total {
        let pid = if i % 4 == 0 { 9 } else { 7 };
        slot[1 + i % ring] = (pid << 32) | (i as u64 * 1_000_000);
    }
    slot[0] = total as u64;
    let g = by_process(&slot);
    assert_eq!((g[0].0, g[1].0), (7, 9));
    assert_eq!(g.iter().map(|(_, v)| v.len()).sum::<usize>(), ring);
    assert_eq!(g[0].1[0], 3.0, "oldest frame still in the ring");
    assert_eq!(*g[0].1.last().unwrap(), (total - 1) as f64);
    let mut status = [0u64; fa_sync::layout::STATUS_WORDS];
    status[0] = 10_000;
    assert!(fresh(&status, 15_000) && !fresh(&status, 15_001));
}

#[test]
fn durations_and_columns_are_french() {
    assert_eq!(duration(59_000), "59 s");
    assert_eq!(duration(3_599_000), "59 min");
    assert_eq!(duration(7_500_000), "2 h 05");
    assert_eq!(SessionRow::COLUMNS[2], "Durée");
}
