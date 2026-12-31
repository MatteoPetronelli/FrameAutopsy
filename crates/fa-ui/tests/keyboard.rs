//! The window without a window: egui runs headless, only keys are sent, and the drawn text is checked.

mod common;

use eframe::egui::{self, epaint::Shape, Event, Key, Modifiers, RawInput};
use fa_ui::app::{marker_look, moved, time_marks, value_marks, App};
use fa_ui::data::{Marker, Reader};
use std::time::{Duration, Instant};

struct Window {
    ctx: egui::Context,
    app: App,
    time: f64,
}

fn texts(s: &Shape, out: &mut String) {
    match s {
        Shape::Text(t) => {
            out.push_str(t.galley.text());
            out.push('\n');
        }
        Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
        _ => {}
    }
}

impl Window {
    fn run(&mut self, events: Vec<Event>) -> Vec<egui::epaint::ClippedShape> {
        self.time += 0.02;
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1100.0, 1400.0),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.show(ui)).shapes
    }

    fn frame(&mut self, events: Vec<Event>) -> String {
        let shapes = self.run(events);
        let mut s = String::new();
        shapes.iter().for_each(|c| texts(&c.shape, &mut s));
        s
    }

    fn key(&mut self, key: Key) -> String {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![])
    }

    fn wait(&mut self, text: &str) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let s = self.frame(vec![]);
            if s.contains(text) {
                return s;
            }
            assert!(Instant::now() < end, "never shown: {text}\n{s}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Text drawn inside the focused control.
    fn focused(&mut self) -> String {
        let out = self.run(vec![]);
        let rect = self
            .ctx
            .memory(|m| m.focused())
            .and_then(|id| self.ctx.read_response(id))
            .map(|r| r.rect);
        let mut s = String::new();
        for c in &out {
            if let (Shape::Text(t), Some(r)) = (&c.shape, rect) {
                if r.expand(2.0).contains(t.pos) {
                    s.push_str(t.galley.text());
                }
            }
        }
        s
    }

    /// Presses Tab until the control named `name` has the focus. Returns the controls met on the way.
    fn tab_to(&mut self, name: &str) -> Vec<String> {
        let mut met = Vec::new();
        for _ in 0..60 {
            self.key(Key::Tab);
            met.push(self.focused());
            if met.last().unwrap().contains(name) {
                return met;
            }
        }
        panic!("{name} is not reachable with Tab, only {met:?}");
    }

    fn open(&mut self, name: &str, then: &str) -> String {
        self.tab_to(name);
        self.key(Key::Enter);
        self.wait(then)
    }
}

#[test]
fn every_view_opens_with_the_keyboard_alone() {
    let dir = std::env::temp_dir().join(format!("fa-ui-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("health")).unwrap();
    let mut s = common::open(&dir.join("store.db"));
    common::session_with(&mut s, "Jeu test", 1_797_000_000_000, 5_000, 2_000, true);
    let ctx = egui::Context::default();
    let app = App::with_reader(
        &ctx,
        Reader {
            store: dir.join("store.db"),
            health: dir.join("health"),
        },
    );
    let mut w = Window {
        ctx,
        app,
        time: 0.0,
    };

    w.wait("Jeu test");
    let first_session = fa_ui::data::date(1_797_000_000_000);
    w.open(&first_session, "Incident 1");
    let s = w.frame(vec![]);
    assert!(s.contains("Attention : 2 incident(s)") && s.contains("mesure incertaine"));
    let met = w.tab_to("JSON");
    let met = met.join("|");
    for want in [
        "Zoom avant",
        "Zoom arrière",
        "Avancer",
        "Reculer",
        "Toute la session",
        "Incident 1",
        "Incident 2",
        "Markdown",
    ] {
        assert!(met.contains(want), "{want} not reachable: {met}");
    }
    // The zoom works from the keyboard.
    w.open("Zoom avant", "de 0:0");
    assert!(!w.frame(vec![]).contains("de 0:00 à 0:35"));
    let s = w.open("Incident 2", "Processus présents");
    assert!(s.contains("Mesure incertaine"));
    assert!(s.contains("Pire image : 80,0 ms") && s.contains("Changements de contexte"));
    w.key(Key::Escape);
    w.wait("Retour aux sessions");
    w.key(Key::Escape);
    w.wait("Actualiser");
    w.open("Bilan de santé", "Aucun bilan");
    w.open("En direct", "ollecteur");
}

#[test]
fn incident_markers_differ_by_shape_and_label() {
    let m = |worst_ms, uncertain| Marker {
        id: 4,
        ts_ms: 0,
        at_s: 1.0,
        worst_ms,
        spikes: 1,
        uncertain,
    };
    let (ok, bad) = (
        marker_look(&m(Some(30.0), false)),
        marker_look(&m(None, false)),
    );
    let doubt = marker_look(&m(Some(30.0), true));
    assert!(doubt.0 != ok.0 && doubt.0 != bad.0 && doubt.1.contains("incertaine"));
    assert!(ok.0 != bad.0 && ok.1 != bad.1);
    assert!(ok.1.contains('4') && bad.1.contains("illisible"));
}

#[test]
fn time_marks_are_round_and_few() {
    let v = |a, b| -> Vec<f64> { time_marks(a, b).iter().map(|m| m.value).collect() };
    assert_eq!(
        v(0.0, 1806.0),
        [0.0, 300.0, 600.0, 900.0, 1200.0, 1500.0, 1800.0]
    );
    assert_eq!(v(61.5, 64.0), [62.0, 63.0, 64.0]);
    assert!(v(0.0, 1e9).len() <= 200);
    let y = |to| -> Vec<f64> { value_marks(0.0, to).iter().map(|m| m.value).collect() };
    assert_eq!(y(138.0), [0.0, 50.0, 100.0]);
    assert_eq!(y(4.7), [0.0, 1.0, 2.0, 3.0, 4.0]);
}

#[test]
fn the_timeline_range_stays_inside_the_session() {
    let full = (0.0, 100.0);
    assert_eq!(moved(full, full, 0.5, 50.0, 0.0), (25.0, 75.0));
    assert_eq!(moved((25.0, 75.0), full, 1.0, 50.0, 0.5), (50.0, 100.0));
    assert_eq!(moved((50.0, 100.0), full, 1.0, 75.0, 0.5), (50.0, 100.0));
    assert_eq!(moved((40.0, 60.0), full, 100.0, 50.0, 0.0), full);
    let (a, b) = moved((50.0, 50.06), full, 0.01, 50.0, 0.0);
    assert!((b - a - 0.05).abs() < 1e-9);
}
