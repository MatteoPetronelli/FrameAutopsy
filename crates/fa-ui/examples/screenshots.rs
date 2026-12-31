//! Drives the real window with keys only and saves each view as a BMP: `screenshots DIR`. Run it with `ProgramData` and
//! `LOCALAPPDATA` set to a demo folder (see `demo_store`), so that no user data is shown.

use eframe::egui::{self, Event, Key, Modifiers, UserData, ViewportCommand};
use fa_core::matrix::Matrix;
use fa_ui::app::App;
use fa_win::procs::games_running;
use std::path::PathBuf;

/// The bar (3), back, the five timeline buttons, the four plot axes, then the first incident.
const INCIDENT: [Key; 15] = {
    let mut k = [Key::Tab; 15];
    k[14] = Key::Enter;
    k
};

/// Keys sent before each picture, and its name.
const STEPS: [(&str, &[Key]); 5] = [
    ("sessions", &[]),
    (
        "session",
        &[Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Enter],
    ),
    ("incident", &INCIDENT),
    (
        "health",
        &[Key::Escape, Key::Escape, Key::Tab, Key::Tab, Key::Enter],
    ),
    ("live", &[Key::Tab, Key::Enter]),
];

struct Shots {
    app: App,
    dir: PathBuf,
    step: usize,
    keys: Vec<Key>,
    wait: u32,
}

impl eframe::App for Shots {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        // The real mouse may be over the window.
        input
            .events
            .retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. }));
        if self.wait.is_multiple_of(4) && !self.keys.is_empty() {
            let key = self.keys.remove(0);
            for pressed in [true, false] {
                input.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
            self.wait = 1;
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.show(ui);
        let ctx = ui.ctx().clone();
        self.wait += 1;
        if self.keys.is_empty() && self.wait == 90 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let name = STEPS[self.step].0;
            std::fs::write(self.dir.join(format!("{name}.bmp")), bmp(&image)).expect("write");
            self.step += 1;
            self.wait = 1;
            match STEPS.get(self.step) {
                Some((_, keys)) => self.keys = keys.to_vec(),
                None => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
        ctx.request_repaint();
    }
}

/// 32-bit top-down BMP.
fn bmp(i: &egui::ColorImage) -> Vec<u8> {
    let (w, h) = (i.size[0] as i32, i.size[1] as i32);
    let mut out = b"BM".to_vec();
    for v in [
        54 + w * h * 4,
        0,
        54,
        40,
        w,
        -h,
        1 | (32 << 16),
        0,
        0,
        0,
        0,
        0,
        0,
    ] {
        out.extend(v.to_le_bytes());
    }
    for p in &i.pixels {
        out.extend([p.b(), p.g(), p.r(), 255]);
    }
    out
}

fn main() -> eframe::Result {
    // Never open a window while a game runs.
    let matrix = Matrix::embedded().expect("compliance matrix");
    let running = games_running(&matrix).expect("process list");
    if !running.is_empty() {
        let names: Vec<&str> = running.iter().map(|(_, n)| n.as_str()).collect();
        eprintln!(
            "screenshots: not opening a window while a game runs: {}",
            names.join(", ")
        );
        std::process::exit(1);
    }
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: screenshots DIR"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1100.0, 760.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FrameAutopsy",
        options,
        Box::new(|cc| {
            Ok(Box::new(Shots {
                app: App::new(&cc.egui_ctx),
                dir,
                step: 0,
                keys: vec![],
                wait: 1,
            }))
        }),
    )
}
