//! The window: navigation, views, keyboard. Every widget is reachable with Tab or the arrows and activated with Enter
//! (egui's own focus handling); Esc goes back.

use crate::data::{
    date, duration, power, start, IncidentView, Marker, Reader, Reply, Request, SessionRow,
    SessionView,
};
use crate::decimate::decimate;
use crate::export;
use crate::live::Source;
use eframe::egui::{self, Color32, Key, RichText, Ui};
use egui_plot::{GridMark, HoverPosition, Line, MarkerShape, Plot, PlotPoint, Points, Text, VLine};
use fa_core::health::fr_num;
use fa_core::status;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LIVE_EVERY: Duration = Duration::from_millis(100);
/// Shortest visible span of a timeline.
const MIN_SPAN_S: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Sessions,
    Session(u64),
    Incident(i64, u64),
    Health,
    Live,
}

/// The decimated line of the last drawing, reused until the range or the width changes.
#[derive(Default)]
struct Cache {
    key: Option<((f64, f64), usize)>,
    points: Vec<[f64; 2]>,
}

struct Timeline {
    view: SessionView,
    range: (f64, f64),
    cache: Cache,
}

impl Timeline {
    fn full(v: &SessionView) -> (f64, f64) {
        let last = v.markers.iter().map(|m| m.at_s).fold(0.0, f64::max);
        (0.0, v.xs.last().copied().unwrap_or(0.0).max(last).max(1.0))
    }
}

/// `range` scaled by `factor` around `center` and moved by `shift` spans, kept inside `full`.
pub fn moved(
    range: (f64, f64),
    full: (f64, f64),
    factor: f64,
    center: f64,
    shift: f64,
) -> (f64, f64) {
    let whole = full.1 - full.0;
    let span = ((range.1 - range.0) * factor).clamp(MIN_SPAN_S.min(whole), whole);
    let ratio = ((center - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
    let from = center - ratio * span + shift * span;
    let from = from.clamp(full.0, full.1 - span);
    (from, from + span)
}

/// The export box of the session and incident views.
#[derive(Default)]
struct Export {
    path: String,
    message: String,
}

impl Export {
    fn for_name(name: &str) -> Self {
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let dir = std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Documents"));
        Self {
            path: dir
                .unwrap_or_default()
                .join(format!("frameautopsy-{safe}"))
                .display()
                .to_string(),
            message: String::new(),
        }
    }

    fn ui(&mut self, ui: &mut Ui, markdown: impl Fn() -> String, json: impl Fn() -> String) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Exporter vers (sans extension) :");
            ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(420.0))
                .labelled_by(label.id);
            for (name, ext, text) in [
                ("Markdown", "md", &markdown as &dyn Fn() -> String),
                ("JSON", "json", &json),
            ] {
                if ui.button(name).clicked() {
                    let path = PathBuf::from(format!("{}.{ext}", self.path.trim()));
                    self.message = match export::write_new(&path, &text()) {
                        Ok(()) => format!("Écrit : {}", path.display()),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                            format!("{} existe déjà : choisissez un autre nom.", path.display())
                        }
                        Err(e) => format!("Écriture impossible dans {} : {e}", path.display()),
                    };
                }
            }
        });
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
}

pub struct App {
    tx: Sender<Request>,
    rx: Receiver<Reply>,
    view: View,
    rows: Option<Result<Vec<SessionRow>, String>>,
    session: Option<Result<Timeline, String>>,
    incident: Option<Result<Box<IncidentView>, String>>,
    series: usize,
    export: Export,
    reports: Option<Vec<PathBuf>>,
    report: Option<(PathBuf, Option<Result<String, String>>)>,
    live: Source,
    live_pid: Option<u32>,
    frames_shown: u32,
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn clock(s: f64) -> String {
    let t = s.max(0.0) as u64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, t % 3600 / 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

/// A plot with French numbers whose range is set by the caller: no built-in drag or zoom.
fn plot<'a>(id: &'static str, height: f32, x_name: &'a str, y_name: &'a str) -> Plot<'a> {
    let number = |v: f64, step: f64| {
        fr_num(
            v,
            if step < 0.1 {
                2
            } else {
                usize::from(step < 1.0)
            },
        )
    };
    Plot::new(id)
        .height(height)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .allow_axis_zoom_drag(false)
        .allow_double_click_reset(false)
        .y_grid_spacer(|i| value_marks(i.bounds.0, i.bounds.1))
        // Not focusable: Tab goes to the buttons that do the same moves.
        .sense(egui::Sense::DRAG)
        .x_axis_label(x_name)
        .y_axis_label(y_name)
        .x_axis_formatter(move |m, _| number(m.value, m.step_size))
        .y_axis_formatter(move |m, _| number(m.value, m.step_size))
        .label_formatter(|p| {
            let (HoverPosition::NearDataPoint { position, .. }
            | HoverPosition::Elsewhere { position }) = p;
            Some(format!(
                "{} s\n{}",
                fr_num(position.x, 3),
                fr_num(position.y, 2)
            ))
        })
}

/// Round time steps (1 s, 5 min...) with at most ten labels.
pub fn time_marks(from: f64, to: f64) -> Vec<GridMark> {
    const STEPS: [f64; 13] = [
        0.01, 0.1, 1.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0, 7200.0,
    ];
    let step = STEPS
        .into_iter()
        .find(|s| (to - from) / s <= 10.0)
        .unwrap_or(36_000.0);
    ((from / step).ceil() as i64..=(to / step).floor() as i64)
        .take(200)
        .map(|i| GridMark {
            value: i as f64 * step,
            step_size: step,
        })
        .collect()
}

/// Marks at 1, 2 or 5 times a power of ten, at most six.
pub fn value_marks(from: f64, to: f64) -> Vec<GridMark> {
    let raw = ((to - from) / 6.0).max(1e-9);
    let power = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * power)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * power);
    ((from / step).ceil() as i64..=(to / step).floor() as i64)
        .take(10)
        .map(|i| GridMark {
            value: i as f64 * step,
            step_size: step,
        })
        .collect()
}

/// `m:ss`, with decimals when zoomed below the second.
fn mark(m: GridMark) -> String {
    if m.step_size < 1.0 {
        fr_num(m.value, 2)
    } else {
        clock(m.value)
    }
}

/// Neither red nor orange: a frametime is not an error.
fn ui_line(ui: &Ui) -> Color32 {
    ui.visuals().hyperlink_color
}

fn top(points: &[[f64; 2]]) -> f64 {
    points.iter().map(|p| p[1]).fold(0.0, f64::max).max(1e-3) * 1.15
}

/// Incident markers: a shape and the number, so they do not rely on their colour. Diamond, cross when unreadable, plus
/// when the measurement is uncertain.
pub fn marker_look(m: &Marker) -> (MarkerShape, String) {
    match m.worst_ms {
        Some(_) if m.uncertain => (
            MarkerShape::Plus,
            format!("incident {} (mesure incertaine)", m.id),
        ),
        Some(_) => (MarkerShape::Diamond, format!("incident {}", m.id)),
        None => (MarkerShape::Cross, format!("incident {} (illisible)", m.id)),
    }
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        Self::with_reader(ctx, Reader::default())
    }

    pub fn with_reader(ctx: &egui::Context, reader: Reader) -> Self {
        let wake = ctx.clone();
        let (tx, rx) = start(reader, move || wake.request_repaint());
        let _ = tx.send(Request::Sessions);
        Self {
            tx,
            rx,
            view: View::Sessions,
            rows: None,
            session: None,
            incident: None,
            series: 0,
            export: Export::default(),
            reports: None,
            report: None,
            live: Source::default(),
            live_pid: None,
            frames_shown: 0,
        }
    }

    fn receive(&mut self) {
        while let Ok(reply) = self.rx.try_recv() {
            match reply {
                Reply::Sessions(r) => self.rows = Some(r),
                Reply::Lows(session, l) => {
                    if let Some(Ok(rows)) = &mut self.rows {
                        if let Some(r) = rows.iter_mut().find(|r| r.session == session) {
                            r.lows = l;
                        }
                    }
                }
                Reply::Session(id, r) => {
                    if self.session_id() == Some(id) {
                        self.session = Some(r.map(|v| Timeline {
                            range: Timeline::full(&v),
                            view: *v,
                            cache: Cache::default(),
                        }));
                    }
                }
                Reply::Incident(id, r) => {
                    if matches!(self.view, View::Incident(i, _) if i == id) {
                        self.incident = Some(r);
                    }
                }
                Reply::Reports(list) => {
                    if self.report.is_none() {
                        if let Some(p) = list.first() {
                            self.open_report(p.clone());
                        }
                    }
                    self.reports = Some(list);
                }
                Reply::Report(p, r) => {
                    if let Some((open, text)) = &mut self.report {
                        if *open == p {
                            *text = Some(r);
                        }
                    }
                }
            }
        }
    }

    fn session_id(&self) -> Option<u64> {
        match self.view {
            View::Session(s) | View::Incident(_, s) => Some(s),
            _ => None,
        }
    }

    fn open_report(&mut self, p: PathBuf) {
        let _ = self.tx.send(Request::Report(p.clone()));
        self.report = Some((p, None));
    }

    fn go(&mut self, view: View) {
        match view {
            View::Session(s) if self.session_id() != Some(s) => {
                self.session = None;
                let _ = self.tx.send(Request::Session(s));
            }
            View::Incident(i, _) => {
                self.incident = None;
                let _ = self.tx.send(Request::Incident(i));
            }
            View::Sessions => {
                self.session = None;
                let _ = self.tx.send(Request::Sessions);
            }
            View::Health => {
                self.report = None;
                let _ = self.tx.send(Request::Reports);
            }
            _ => {}
        }
        self.view = view;
        self.export = match view {
            View::Session(s) => Export::for_name(&format!("session-{}", date(s))),
            View::Incident(i, _) => Export::for_name(&format!("incident-{i}")),
            _ => Export::default(),
        };
    }

    fn body(&mut self, ui: &mut Ui) {
        let tab = match self.view {
            View::Session(_) | View::Incident(..) => View::Sessions,
            v => v,
        };
        let mut next = None;
        ui.horizontal(|ui| {
            for (v, name) in [
                (View::Sessions, "Sessions"),
                (View::Health, "Bilan de santé"),
                (View::Live, "En direct"),
            ] {
                if ui.selectable_label(tab == v, name).clicked() {
                    next = Some(v);
                }
            }
        });
        ui.separator();
        // Esc in a text field only leaves the field.
        let back =
            ui.input(|i| i.key_pressed(Key::Escape)) && !ui.ctx().egui_wants_keyboard_input();
        let shown = match self.view {
            View::Sessions => self.sessions_ui(ui),
            View::Session(_) => self.session_ui(ui, back),
            View::Incident(_, s) => self.incident_ui(ui, s, back),
            View::Health => {
                self.health_ui(ui);
                None
            }
            View::Live => {
                self.live_ui(ui);
                None
            }
        };
        if let Some(v) = next.or(shown) {
            self.go(v);
            ui.ctx().request_repaint();
        }
    }

    fn sessions_ui(&mut self, ui: &mut Ui) -> Option<View> {
        let rows = match &self.rows {
            None => {
                ui.label("Chargement…");
                return None;
            }
            Some(Err(e)) => {
                ui.label(e);
                return ui.button("Réessayer").clicked().then_some(View::Sessions);
            }
            Some(Ok(rows)) if rows.is_empty() => {
                ui.label("Aucune session enregistrée pour l'instant.");
                return ui.button("Actualiser").clicked().then_some(View::Sessions);
            }
            Some(Ok(rows)) => rows,
        };
        let mut next = None;
        ui.horizontal(|ui| {
            ui.heading("Sessions");
            if ui.button("Actualiser").clicked() {
                next = Some(View::Sessions);
            }
        });
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new("sessions")
                .striped(true)
                .spacing([24.0, 6.0])
                .show(ui, |ui| {
                    for c in SessionRow::COLUMNS {
                        ui.strong(c);
                    }
                    ui.end_row();
                    for r in rows {
                        for (i, c) in r.cells().into_iter().enumerate() {
                            if i == 0 {
                                let b = ui.button(c);
                                if b.gained_focus() {
                                    b.scroll_to_me(None);
                                }
                                if b.clicked() {
                                    next = Some(View::Session(r.session));
                                }
                            } else {
                                ui.label(c);
                            }
                        }
                        ui.end_row();
                    }
                });
        });
        next
    }

    fn session_ui(&mut self, ui: &mut Ui, back: bool) -> Option<View> {
        let mut next = back.then_some(View::Sessions);
        if ui.button("Retour aux sessions").clicked() {
            next = Some(View::Sessions);
        }
        let t = match &mut self.session {
            None => {
                ui.label("Chargement…");
                return next;
            }
            Some(Err(e)) => {
                ui.label(&*e);
                return next;
            }
            Some(Ok(t)) => t,
        };
        let id = t.view.row.session;
        ui.heading(format!("{}, {}", t.view.row.game, date(id)));
        ui.horizontal_wrapped(|ui| {
            for (name, value) in SessionRow::COLUMNS.iter().zip(t.view.row.cells()).skip(2) {
                ui.label(format!("{name} :"));
                ui.strong(value);
                ui.add_space(8.0);
            }
        });
        if let Some(w) = t.view.warning() {
            ui.label(w);
        }
        if t.view.unreadable > 0 {
            ui.label(format!(
                "{} bloc(s) de frametimes illisible(s) : la courbe a des trous.",
                t.view.unreadable
            ));
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            if t.view.xs.is_empty() {
                ui.label("Les frametimes de cette session n'ont pas été enregistrés. Résumés par tranche de 10 minutes :");
                periods_ui(ui, &t.view.row);
            } else {
                timeline_ui(ui, t);
            }
            ui.add_space(8.0);
            ui.strong("Incidents");
            if t.view.markers.is_empty() {
                ui.label("Aucun incident dans cette session.");
            }
            egui::Grid::new("incidents").striped(true).spacing([24.0, 6.0]).show(ui, |ui| {
                for m in &t.view.markers {
                    let b = ui.button(format!("Incident {}", m.id));
                    if b.gained_focus() {
                        b.scroll_to_me(None);
                    }
                    if b.clicked() {
                        next = Some(View::Incident(m.id, id));
                    }
                    ui.label(format!("à {}", clock(m.at_s)));
                    ui.label(match m.worst_ms {
                        Some(w) => format!("pire image : {} ms", fr_num(w, 1)),
                        None => "illisible (autre format)".into(),
                    });
                    ui.label(format!("{} pic(s)", m.spikes));
                    ui.label(if m.uncertain { "mesure incertaine" } else { "" });
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            let v = &t.view;
            self.export.ui(ui, || export::session_markdown(v), || export::session_json(v).to_string());
        });
        next
    }

    fn incident_ui(&mut self, ui: &mut Ui, session: u64, back: bool) -> Option<View> {
        let mut next = back.then_some(View::Session(session));
        if ui.button("Retour à la session").clicked() {
            next = Some(View::Session(session));
        }
        let v = match &self.incident {
            None => {
                ui.label("Chargement…");
                return next;
            }
            Some(Err(e)) => {
                ui.label(e);
                return next;
            }
            Some(Ok(v)) => v,
        };
        ui.heading(format!("Incident {} : {}, {}", v.id, v.game, date(v.ts_ms)));
        ui.label(format!(
            "Pire image : {} ms ; pics regroupés : {} ; alimentation : {}",
            fr_num(v.worst_ms, 1),
            v.spikes,
            power(&v.context.power)
        ));
        if v.uncertain {
            ui.label(crate::data::UNCERTAIN);
        }
        ui.label("Cause : le diagnostic automatique n'existe pas encore.");
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                let x_name = "secondes autour du pic";
                let line = ui_line(ui);
                let vline = VLine::new("pic", 0.0).color(ui_marker(ui));
                plot("incident_frames", 220.0, x_name, "frametime (ms)").show(ui, |p| {
                    p.set_plot_bounds_x(-10.0..=2.0);
                    p.set_plot_bounds_y(0.0..=top(&v.frames));
                    p.vline(vline);
                    p.line(Line::new("frametime", v.frames.clone()).color(line));
                });
                ui.label("Activité du système :");
                ui.horizontal_wrapped(|ui| {
                    for (i, (name, _)) in v.series.iter().enumerate() {
                        ui.radio_value(&mut self.series, i, *name);
                    }
                });
                if let Some((name, points)) = v.series.get(self.series) {
                    let vline = VLine::new("pic", 0.0).color(ui_marker(ui));
                    plot("incident_series", 180.0, x_name, "").show(ui, |p| {
                        p.set_plot_bounds_x(-10.0..=2.0);
                        p.set_plot_bounds_y(0.0..=top(points));
                        p.vline(vline);
                        p.line(Line::new(*name, points.clone()).color(line));
                    });
                }
                if !v.probes.is_empty() {
                    probes_ui(ui, &v.probes, (-10.0, 2.0), false);
                }
                ui.collapsing(
                    format!("Processus présents ({})", v.context.processes.len()),
                    |ui| {
                        for (pid, name) in &v.context.processes {
                            ui.label(format!("{name} ({pid})"));
                        }
                    },
                );
                self.export.ui(
                    ui,
                    || export::incident_markdown(v),
                    || export::incident_json(v).to_string(),
                );
            });
        next
    }

    fn health_ui(&mut self, ui: &mut Ui) {
        let Some(reports) = &self.reports else {
            ui.label("Chargement…");
            return;
        };
        if reports.is_empty() {
            ui.label("Aucun bilan. Lancez « fa check » dans un terminal pour en créer un.");
            return;
        }
        let mut open = None;
        let current = self.report.as_ref().map(|(p, _)| p);
        ui.horizontal_wrapped(|ui| {
            ui.label("Bilans (heure UTC) :");
            for p in reports.iter().take(12) {
                let name = p.file_stem().unwrap_or_default().to_string_lossy();
                if ui.selectable_label(current == Some(p), name).clicked() {
                    open = Some(p.clone());
                }
            }
        });
        egui::ScrollArea::both()
            .auto_shrink(false)
            .show(ui, |ui| match &self.report {
                Some((_, Some(Ok(text)))) => {
                    ui.label(RichText::new(text).monospace());
                }
                Some((_, Some(Err(e)))) => {
                    ui.label(e);
                }
                _ => {
                    ui.label("Chargement…");
                }
            });
        if let Some(p) = open {
            self.open_report(p);
        }
    }

    fn live_ui(&mut self, ui: &mut Ui) {
        ui.ctx().request_repaint_after(LIVE_EVERY);
        let Some(live) = self.live.read(unix_ms()) else {
            if self.live.other_version {
                ui.label("Versions différentes : cette fenêtre et le collecteur ne viennent pas de la même version. Relancez « fa install ».");
                return;
            }
            ui.label("Collecteur arrêté : pas de données en direct. Les sessions enregistrées restent consultables.");
            return;
        };
        let w = &live.status;
        ui.label(format!(
            "Collecteur actif depuis {} ; observation : {} ; incidents enregistrés : {} (perdus : {})",
            duration(w[status::UPTIME_S] * 1000),
            if w[status::OBSERVING] == 1 { "oui" } else { "non" },
            w[status::INCIDENTS] >> 32,
            w[status::INCIDENTS] & 0xffff_ffff,
        ));
        ui.label(format!(
            "Coût du collecteur : {} % d'un processeur logique, {} Mio",
            fr_num(w[status::CPU_PERMILLE] as f64 / 10.0, 1),
            w[status::PRIVATE_KIB] / 1024
        ));
        ui.label(format!(
            "Pertes : images {} ; activité du noyau {} ; dans ETW {} événement(s) et {} tampon(s) ; plus longue attente {} ms",
            w[status::FRAMES_DROPPED],
            w[status::HOT_DROPPED],
            w[status::ETW_EVENTS_LOST],
            w[status::ETW_BUFFERS_LOST],
            w[status::LONGEST_WAIT_US].div_ceil(1000),
        ));
        if live.games.is_empty() {
            ui.label("Aucune image affichée pour l'instant.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Programme :");
            for (pid, _) in live.games.iter().take(8) {
                let on = self.live_pid == Some(*pid);
                let name = format!("{} ({pid})", self.live.name(*pid));
                if ui.selectable_label(on, name).clicked() {
                    self.live_pid = Some(*pid);
                }
            }
        });
        // Without a choice, or when the chosen program is gone: the busiest one, but not the desktop compositor.
        if !live.games.iter().any(|(p, _)| Some(*p) == self.live_pid) {
            self.live_pid = live
                .games
                .iter()
                .map(|(p, _)| *p)
                .find(|p| self.live.name(*p) != "dwm.exe");
        }
        let (pid, times) = live
            .games
            .iter()
            .find(|(p, _)| Some(*p) == self.live_pid)
            .unwrap_or(&live.games[0]);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        ui.heading(format!(
            "{} : {} FPS ({} ms) sur les {} dernières images",
            self.live.name(*pid),
            fr_num(1000.0 / mean.max(1e-6), 0),
            fr_num(mean, 2),
            times.len()
        ));
        let line = ui_line(ui);
        let points: Vec<[f64; 2]> = times
            .iter()
            .enumerate()
            .map(|(i, &y)| [i as f64, y])
            .collect();
        plot("live", 320.0, "dernières images", "frametime (ms)")
            .label_formatter(|_| None)
            .show(ui, |p| {
                p.set_plot_bounds_x(0.0..=(points.len().max(2) - 1) as f64);
                p.set_plot_bounds_y(0.0..=top(&points));
                p.line(Line::new("frametime", points).color(line));
            });
    }
}

/// A colour that contrasts with the plot background in both themes.
fn ui_marker(ui: &Ui) -> Color32 {
    ui.visuals().warn_fg_color
}

fn periods_ui(ui: &mut Ui, row: &SessionRow) {
    egui::Grid::new("periods")
        .striped(true)
        .spacing([24.0, 6.0])
        .show(ui, |ui| {
            for c in [
                "Fin",
                "FPS moyens",
                "1 % low",
                "0,1 % low",
                "P99 (ms)",
                "Saccades",
            ] {
                ui.strong(c);
            }
            ui.end_row();
            for p in &row.periods {
                ui.label(date(p.ts_ms));
                match &p.summary {
                    Some(s) => {
                        for v in [s.avg_fps, s.low1_fps, s.low01_fps, s.p99_ms] {
                            ui.label(fr_num(v, 1));
                        }
                        ui.label(s.stutters.to_string());
                    }
                    None => {
                        ui.label("illisible");
                    }
                }
                ui.end_row();
            }
        });
}

fn probes_ui(ui: &mut Ui, probes: &[[f64; 2]], range: (f64, f64), clocked: bool) {
    let x_name = if clocked {
        "temps"
    } else {
        "secondes autour du pic"
    };
    ui.label("Fréquence mesurée du processeur (GHz) :");
    let color = ui_line(ui);
    plot("probes", 130.0, x_name, "GHz")
        .x_axis_formatter(move |m, _| if clocked { mark(m) } else { fr_num(m.value, 0) })
        .x_grid_spacer(|i| time_marks(i.bounds.0, i.bounds.1))
        .show(ui, |p| {
            p.set_plot_bounds_x(range.0..=range.1);
            p.set_plot_bounds_y(0.0..=top(probes));
            p.points(
                Points::new("sonde", probes.to_vec())
                    .shape(MarkerShape::Square)
                    .radius(2.5)
                    .color(color),
            );
        });
}

fn timeline_ui(ui: &mut Ui, t: &mut Timeline) {
    let full = Timeline::full(&t.view);
    let middle = (t.range.0 + t.range.1) / 2.0;
    ui.horizontal(|ui| {
        for (name, factor, shift) in [
            ("Reculer", 1.0, -0.5),
            ("Avancer", 1.0, 0.5),
            ("Zoom avant", 0.5, 0.0),
            ("Zoom arrière", 2.0, 0.0),
        ] {
            if ui.button(name).clicked() {
                t.range = moved(t.range, full, factor, middle, shift);
            }
        }
        if ui.button("Toute la session").clicked() {
            t.range = full;
        }
        ui.label(format!("de {} à {}", clock(t.range.0), clock(t.range.1)));
    });
    let columns = ui.available_width().max(1.0) as usize;
    if t.cache.key != Some((t.range, columns)) {
        t.cache.points = decimate(&t.view.xs, &t.view.ys, t.range, columns);
        t.cache.key = Some((t.range, columns));
    }
    let y = top(&t.cache.points);
    let (color, line) = (ui_marker(ui), ui_line(ui));
    let r = plot("timeline", 300.0, "temps", "frametime (ms)")
        .x_axis_formatter(|m, _| mark(m))
        .x_grid_spacer(|i| time_marks(i.bounds.0, i.bounds.1))
        .show(ui, |p| {
            p.set_plot_bounds_x(t.range.0..=t.range.1);
            p.set_plot_bounds_y(0.0..=y);
            p.line(Line::new("frametime", t.cache.points.clone()).color(line));
            let visible: Vec<&Marker> = t
                .view
                .markers
                .iter()
                .filter(|m| (t.range.0..=t.range.1).contains(&m.at_s))
                .collect();
            for m in &visible {
                let (shape, text) = marker_look(m);
                p.points(
                    Points::new(text.clone(), vec![[m.at_s, y * 0.93]])
                        .shape(shape)
                        .radius(6.0)
                        .color(color),
                );
                // Labels would overlap: past 12, the shape and the list below carry the number.
                if visible.len() <= 12 {
                    p.text(Text::new(
                        text,
                        PlotPoint::new(m.at_s, y * 0.98),
                        m.id.to_string(),
                    ));
                }
            }
        });
    let span = t.range.1 - t.range.0;
    let width = f64::from(r.response.rect.width().max(1.0));
    let drag = f64::from(r.response.drag_delta().x);
    if drag != 0.0 {
        t.range = moved(t.range, full, 1.0, middle, -drag / width);
    }
    if let Some(at) = r.response.hover_pos() {
        // Ctrl + wheel, so that the plain wheel still scrolls the page.
        let zoom = f64::from(ui.input(|i| i.zoom_delta()));
        if zoom != 1.0 {
            let x = t.range.0 + f64::from(at.x - r.response.rect.left()) / width * span;
            t.range = moved(t.range, full, 1.0 / zoom, x, 0.0);
        }
    }
    ui.label("Glisser pour se déplacer, Ctrl + molette pour zoomer. Losange : incident ; plus : mesure incertaine ; croix : incident illisible.");
    if !t.view.probes.is_empty() {
        probes_ui(ui, &t.view.probes, t.range, true);
    }
}

impl App {
    /// One frame of the window, without eframe (the tests drive it headless).
    pub fn show(&mut self, ui: &mut Ui) {
        self.receive();
        egui::CentralPanel::default().show(ui, |ui| self.body(ui));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
        // Measurement hook: the time at which the first frame has been shown, that is, when the second one starts.
        self.frames_shown = self.frames_shown.saturating_add(1);
        if self.frames_shown <= 2 && std::env::var_os("FA_UI_TIMING").is_some() {
            if self.frames_shown == 2 {
                println!("{}", unix_ms());
            }
            ui.ctx().request_repaint();
        }
    }
}
