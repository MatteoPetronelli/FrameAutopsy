//! Writes a store with invented sessions under `<dir>\FrameAutopsy`: for screenshots and start-up measurements, without
//! the user's data. `ProgramData=<dir> fa-ui` shows it.

#[path = "../tests/common/mod.rs"]
mod common;

fn main() {
    let dir = std::env::args().nth(1).expect("usage: demo_store DIR");
    let dir = std::path::Path::new(&dir).join("FrameAutopsy");
    std::fs::create_dir_all(&dir).expect("folder");
    let mut s = common::open(&dir.join("store.db"));
    let day = 86_400_000;
    for (i, (game, frames)) in [
        ("Démonstration A", 310_000),
        ("Démonstration B", 120_000),
        ("Démonstration C", 160_000),
        ("Démonstration D", 260_000),
    ]
    .into_iter()
    .enumerate()
    {
        let start = 1_797_000_000_000 + i as u64 * day;
        common::session(&mut s, game, start, frames, 23_000 + 4_000 * i as u64);
    }
}
