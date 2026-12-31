//! Export of a session or an incident, as Markdown (French, decimal commas) or JSON (plain numbers), to a path the user
//! typed. An existing file is never replaced.

use crate::data::{date, duration, power, IncidentView, Lows, SessionView, UNCERTAIN};
use fa_core::health::fr_num;
use serde_json::{json, Value};
use std::fmt::Write;
use std::io;
use std::path::Path;

/// `|` would split a table cell and a line break would end the row.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

pub fn session_markdown(v: &SessionView) -> String {
    let r = &v.row;
    let mut s = String::new();
    let w = &mut s;
    let _ = writeln!(w, "# Session {} du {}\n", cell(&r.game), date(r.session));
    let _ = writeln!(
        w,
        "- Durée : {}",
        duration(r.end_ms.saturating_sub(r.session))
    );
    match &r.lows {
        Lows::Known(l) => {
            let _ = writeln!(w, "- Images : {}", l.frames);
            let _ = writeln!(w, "- FPS moyens : {}", fr_num(l.avg_fps, 1));
            let _ = writeln!(w, "- 1 % low : {}", fr_num(l.low1_fps, 1));
            let _ = writeln!(w, "- 0,1 % low : {}", fr_num(l.low01_fps, 1));
            let _ = writeln!(w, "- P99 : {} ms", fr_num(l.p99_ms, 1));
        }
        _ => {
            let _ = writeln!(w, "- Frametimes non enregistrés pour cette session");
        }
    }
    if let Some(x) = v.warning() {
        let _ = writeln!(w, "- {x}");
    }
    let _ = writeln!(w, "\n## Tranches de 10 minutes\n");
    let _ = writeln!(
        w,
        "| Fin | FPS moyens | 1 % low | 0,1 % low | P99 (ms) | Saccades |\n|---|---|---|---|---|---|"
    );
    for p in &r.periods {
        let _ = match &p.summary {
            Some(x) => writeln!(
                w,
                "| {} | {} | {} | {} | {} | {} |",
                date(p.ts_ms),
                fr_num(x.avg_fps, 1),
                fr_num(x.low1_fps, 1),
                fr_num(x.low01_fps, 1),
                fr_num(x.p99_ms, 1),
                x.stutters
            ),
            None => writeln!(w, "| {} | illisible | | | | |", date(p.ts_ms)),
        };
    }
    let _ = writeln!(w, "\n## Incidents\n");
    if v.markers.is_empty() {
        let _ = writeln!(w, "Aucun incident.");
    } else {
        let _ = writeln!(
            w,
            "| Numéro | Position (s) | Pire image (ms) | Pics | Remarque |\n|---|---|---|---|---|"
        );
    }
    for m in &v.markers {
        let _ = writeln!(
            w,
            "| {} | {} | {} | {} | {} |",
            m.id,
            fr_num(m.at_s, 1),
            m.worst_ms.map_or("illisible".into(), |x| fr_num(x, 1)),
            m.spikes,
            if m.uncertain { "mesure incertaine" } else { "" }
        );
    }
    s
}

pub fn session_json(v: &SessionView) -> Value {
    let summary = |s: &fa_core::summary::Summary| {
        json!({
            "frames": s.frames, "avg_fps": s.avg_fps, "low1_fps": s.low1_fps,
            "low01_fps": s.low01_fps, "p99_ms": s.p99_ms, "stutters": s.stutters,
        })
    };
    let mut whole = match &v.row.lows {
        Lows::Known(l) => summary(l),
        _ => Value::Null,
    };
    if let Some(o) = whole.as_object_mut() {
        // Stutters are counted by the collector, in the 10-minute periods.
        o.remove("stutters");
    }
    json!({
        "game": v.row.game,
        "start_unix_ms": v.row.session,
        "end_unix_ms": v.row.end_ms,
        "whole_session": whole,
        "periods": v.row.periods.iter().map(|p| json!({
            "end_unix_ms": p.ts_ms, "summary": p.summary.as_ref().map(summary),
        })).collect::<Vec<_>>(),
        "incidents": v.markers.iter().map(|m| json!({
            "id": m.id, "unix_ms": m.ts_ms, "at_s": m.at_s, "worst_ms": m.worst_ms, "spikes": m.spikes,
            "uncertain": m.uncertain,
        })).collect::<Vec<_>>(),
        "uncertain_incidents": v.markers.iter().filter(|m| m.uncertain).count(),
        "frames": { "at_s": v.xs, "frametime_ms": v.ys },
        "unreadable_blocks": v.unreadable,
    })
}

pub fn incident_markdown(v: &IncidentView) -> String {
    let mut s = String::new();
    let w = &mut s;
    let _ = writeln!(
        w,
        "# Incident {} : {}, {}\n",
        v.id,
        cell(&v.game),
        date(v.ts_ms)
    );
    let _ = writeln!(w, "- Pire image : {} ms", fr_num(v.worst_ms, 1));
    if v.uncertain {
        let _ = writeln!(w, "- {UNCERTAIN}");
    }
    let _ = writeln!(w, "- Pics regroupés : {}", v.spikes);
    let _ = writeln!(w, "- Alimentation : {}", power(&v.context.power));
    let _ = writeln!(w, "- Cause : pas encore diagnostiquée\n");
    let _ = writeln!(w, "## Activité du système, de -10 s à +2 s\n");
    let _ = writeln!(w, "| Mesure | Maximum |\n|---|---|");
    for (name, points) in &v.series {
        let max = points.iter().map(|p| p[1]).fold(0.0, f64::max);
        let _ = writeln!(w, "| {name} | {} |", fr_num(max, 2));
    }
    let _ = writeln!(w, "\n## Processus présents\n");
    for (pid, name) in &v.context.processes {
        let _ = writeln!(w, "- {} ({pid})", cell(name));
    }
    s
}

pub fn incident_json(v: &IncidentView) -> Value {
    json!({
        "id": v.id,
        "game": v.game,
        "session_unix_ms": v.session,
        "unix_ms": v.ts_ms,
        "worst_ms": v.worst_ms,
        "spikes": v.spikes,
        "uncertain": v.uncertain,
        "frames": v.frames,
        "series": v.series.iter().map(|(n, p)| json!({ "name": n, "points": p })).collect::<Vec<_>>(),
        "probe_ghz": v.probes,
        "context": v.context,
    })
}

/// Writes next to `path`, then renames: no half-written file is ever left at `path`.
pub fn write_new(path: &Path, text: &str) -> io::Result<()> {
    if path.exists() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    let mut tmp = path.to_owned().into_os_string();
    tmp.push(".tmp");
    let done = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}
