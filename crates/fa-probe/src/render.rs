//! The rendering lives in `fa-core` (the UI shows the same text); here, its golden tests.

pub use fa_core::health_text::{render_fr, to_json};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::fixtures;
    use crate::health::HealthReport;
    use std::path::PathBuf;

    /// Compares `actual` with `tests/golden/<name>`; `UPDATE_GOLDEN=1` rewrites the file (review the diff before commit).
    fn golden(name: &str, actual: &str) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden")
            .join(name);
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, actual).unwrap();
        }
        let want = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "{}: {e} (run with UPDATE_GOLDEN=1 to create it)",
                path.display()
            )
        });
        // golden files may be checked out with CRLF
        assert_eq!(
            want.replace("\r\n", "\n"),
            actual,
            "golden mismatch: {name}"
        );
    }

    #[test]
    fn the_healthy_report_text_is_stable_and_lists_what_was_checked() {
        let t = render_fr(&fixtures::healthy());
        assert!(t.contains("Aucun problème trouvé. Ce qui a été vérifié :"));
        golden("healthy.txt", &t);
    }

    #[test]
    fn the_throttling_report_text_is_stable_and_names_the_onset() {
        let t = render_fr(&fixtures::throttling_laptop());
        assert!(t.contains("bridage après 25 s, −26 %"));
        assert!(t.contains("[!] "));
        golden("throttling.txt", &t);
    }

    #[test]
    fn the_json_is_stable_and_round_trips() {
        for (name, r) in [
            ("healthy.json", fixtures::healthy()),
            ("throttling.json", fixtures::throttling_laptop()),
        ] {
            let j = to_json(&r);
            golden(name, &j);
            assert_eq!(serde_json::from_str::<HealthReport>(&j).unwrap(), r);
        }
    }

    #[test]
    fn missing_inputs_are_printed_as_unknown_not_hidden() {
        let mut r = fixtures::healthy();
        r.memory.modules = None;
        r.memory.modules_error = Some("WMI did not answer within 3 s".into());
        r.memory.read_gbs = None;
        r.scheduling = None;
        r.gpu = None;
        let t = render_fr(&r);
        assert!(t.contains("modules (WMI) : inconnu (WMI did not answer within 3 s)"));
        assert!(t.contains("lecture inconnu"));
        assert!(t.contains(
            "Ordonnancement
  non mesuré"
        ));
        assert!(!t.contains("GPU"));
    }

    #[test]
    fn a_battery_run_says_so_in_capitals() {
        let mut r = fixtures::healthy();
        r.power.source = "battery".into();
        assert!(render_fr(&r).contains("BATTERIE"));
    }
}
