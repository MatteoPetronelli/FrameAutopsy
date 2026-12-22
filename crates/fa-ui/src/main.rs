#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FrameAutopsy")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([640.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FrameAutopsy",
        options,
        Box::new(|cc| Ok(Box::new(fa_ui::app::App::new(&cc.egui_ctx)))),
    )
}
