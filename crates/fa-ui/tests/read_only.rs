//! Source test (spec `dashboard`, "Read-only data access"): the UI cannot write the store or the shared memory, and it
//! does not pull the collector or the probes in. `fa-core`'s source test covers process handles.

use std::fs;
use std::path::Path;

const FORBIDDEN: [&str; 7] = [
    "Store::open(",
    "rusqlite",
    "Connection",
    "Publisher",
    "ShmWriter",
    "pipe::",
    "Focus",
];

#[test]
fn the_ui_sources_have_no_writer_and_no_command() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut seen = 0;
    for f in fs::read_dir(src).unwrap() {
        let path = f.unwrap().path();
        let text = fs::read_to_string(&path).unwrap();
        for word in FORBIDDEN {
            assert!(!text.contains(word), "{word} in {}", path.display());
        }
        seen += 1;
    }
    assert!(seen >= 6);
}

#[test]
fn the_ui_depends_neither_on_the_collector_nor_on_the_probes() {
    let toml =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    for name in ["fa-collector", "fa-probe", "rusqlite"] {
        assert!(!toml.contains(name), "{name}");
    }
}
