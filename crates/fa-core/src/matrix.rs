//! Compliance matrix: which observer or action may run for which game (`compliance.toml`, spec `compliance-matrix`).
//! Fails safe: a missing or malformed entry is a load error, an invalid override is ignored as a whole.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const EMBEDDED: &str = include_str!("../../../compliance.toml");
/// Cap on an override file: it comes from a user-writable path, so it is untrusted input.
pub const OVERRIDE_MAX_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Allowed,
    Gray,
    Forbidden,
    Unverified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum GameId {
    #[serde(rename = "lol")]
    Lol,
    #[serde(rename = "valorant")]
    Valorant,
    #[serde(rename = "fortnite")]
    Fortnite,
    #[serde(rename = "overwatch2")]
    Overwatch2,
    #[serde(rename = "minecraft-java")]
    MinecraftJava,
    #[serde(rename = "fa-lab")]
    FaLab,
    #[serde(rename = "unknown")]
    Unknown,
}

impl GameId {
    pub const ALL: [GameId; 7] = [
        GameId::Lol,
        GameId::Valorant,
        GameId::Fortnite,
        GameId::Overwatch2,
        GameId::MinecraftJava,
        GameId::FaLab,
        GameId::Unknown,
    ];
}

/// Observers O1..O7 and actions A1..A5, A7, A8 (A6, timer resolution, is dropped).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub enum Item {
    O1,
    O2,
    O3,
    O4,
    O5,
    O6,
    O7,
    A1,
    A2,
    A3,
    A4,
    A5,
    A7,
    A8,
}

impl Item {
    pub const ALL: [Item; 14] = [
        Item::O1,
        Item::O2,
        Item::O3,
        Item::O4,
        Item::O5,
        Item::O6,
        Item::O7,
        Item::A1,
        Item::A2,
        Item::A3,
        Item::A4,
        Item::A5,
        Item::A7,
        Item::A8,
    ];
    /// Baseline observers: on for every game unless `forbidden` (present events, kernel events, probes, counters).
    pub const BASELINE: [Item; 4] = [Item::O1, Item::O2, Item::O4, Item::O5];
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub verdict: Verdict,
    #[serde(default)]
    pub sources: Vec<String>,
    pub date: Option<String>,
    pub test_record: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AntiCheat {
    pub label: String,
    #[serde(default)]
    pub processes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub name: String,
    #[serde(default)]
    pub detect: Vec<String>,
    /// Image names of the processes whose windows identify the game (empty when the game has an image name).
    #[serde(default)]
    pub window_images: Vec<String>,
    /// Window class of the game window, read on the user machine.
    pub window_class: Option<String>,
    pub anti_cheat: Option<AntiCheat>,
    pub items: BTreeMap<Item, Cell>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MatrixError {
    #[error("compliance matrix does not parse: {0}")]
    Parse(String),
    #[error("game {0:?} has no entry in the matrix")]
    MissingGame(GameId),
    #[error("game {0:?} has no entry for item {1:?}")]
    MissingItem(GameId, Item),
    #[error("{0:?}/{1:?} is `allowed` without a source URL or a valid ISO date")]
    AllowedWithoutSource(GameId, Item),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OverrideError {
    #[error("override file is larger than {OVERRIDE_MAX_BYTES} bytes")]
    TooLarge,
    #[error("override does not parse (unknown game or item, or wrong shape) at byte {0:?}")]
    Parse(Option<usize>),
    #[error("override file is unusable: {0}")]
    File(#[from] crate::untrusted::UntrustedError),
    #[error("override may only set `forbidden`; {0:?}/{1:?} tries {2:?}")]
    CannotEnable(GameId, Item, Verdict),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    games: BTreeMap<GameId, Game>,
}

#[derive(Debug, Clone)]
pub struct Matrix {
    games: BTreeMap<GameId, Game>,
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

impl Matrix {
    /// The matrix compiled into the binary; not replaceable at runtime by a non-admin user.
    pub fn embedded() -> Result<Matrix, MatrixError> {
        Matrix::parse(EMBEDDED)
    }

    fn parse(text: &str) -> Result<Matrix, MatrixError> {
        let file: File = toml::from_str(text).map_err(|e| MatrixError::Parse(e.to_string()))?;
        for g in GameId::ALL {
            let game = file.games.get(&g).ok_or(MatrixError::MissingGame(g))?;
            for it in Item::ALL {
                let cell = game.items.get(&it).ok_or(MatrixError::MissingItem(g, it))?;
                let sourced =
                    !cell.sources.is_empty() && cell.date.as_deref().is_some_and(is_iso_date);
                if cell.verdict == Verdict::Allowed && !sourced {
                    return Err(MatrixError::AllowedWithoutSource(g, it));
                }
            }
        }
        Ok(Matrix { games: file.games })
    }

    pub fn game(&self, g: GameId) -> &Game {
        &self.games[&g] // complete by construction (checked in `parse`)
    }

    /// Games whose image name appears in `image_names`: full-name, case-insensitive equality, never a prefix (the
    /// 15-byte truncation only affects classic kernel events, not a Toolhelp snapshot). Minecraft has no image name
    /// (`detect` is empty) and is found by [`Matrix::running_games_by_window`], not here.
    pub fn running_games(&self, image_names: &[String]) -> Vec<GameId> {
        GameId::ALL
            .into_iter()
            .filter(|g| {
                self.game(*g)
                    .detect
                    .iter()
                    .any(|d| image_names.iter().any(|n| n.eq_ignore_ascii_case(d)))
            })
            .collect()
    }

    /// Games found through a window: `windows` are `(owner image name, window class)` pairs of the visible top-level
    /// windows. A game matches when one window has one of its `window_images` (full name, case-insensitive) and exactly
    /// its `window_class`. The window title is not used: it varies per modpack.
    pub fn running_games_by_window(&self, windows: &[(String, String)]) -> Vec<GameId> {
        GameId::ALL
            .into_iter()
            .filter(|g| {
                let game = self.game(*g);
                game.window_class.as_ref().is_some_and(|class| {
                    windows.iter().any(|(image, c)| {
                        c == class
                            && game
                                .window_images
                                .iter()
                                .any(|i| image.eq_ignore_ascii_case(i))
                    })
                })
            })
            .collect()
    }

    pub fn verdict(&self, g: GameId, it: Item) -> Verdict {
        self.game(g).items[&it].verdict
    }

    /// Baseline observers run unless `forbidden`; everything else only when `allowed`.
    pub fn enabled(&self, g: GameId, it: Item) -> bool {
        let v = self.verdict(g, it);
        if Item::BASELINE.contains(&it) {
            v != Verdict::Forbidden
        } else {
            v == Verdict::Allowed
        }
    }

    /// Reads the override file from its user-writable path as untrusted input, then applies it. A missing file is the
    /// caller's business (`File(Io(NotFound))`): the embedded matrix stays.
    pub fn with_override_file(&self, path: &std::path::Path) -> Result<Matrix, OverrideError> {
        let bytes = crate::untrusted::read_file(path, OVERRIDE_MAX_BYTES as u64)?;
        let text = String::from_utf8(bytes)
            .map_err(|e| OverrideError::Parse(Some(e.utf8_error().valid_up_to())))?;
        self.with_override(&text)
    }

    /// Applies a user override (`[game]` tables of `ITEM = "forbidden"`). Any other value, unknown game or item,
    /// oversize or malformed file is rejected as a whole; the caller keeps the embedded matrix (fail closed).
    pub fn with_override(&self, text: &str) -> Result<Matrix, OverrideError> {
        if text.len() > OVERRIDE_MAX_BYTES {
            return Err(OverrideError::TooLarge);
        }
        let ov: BTreeMap<GameId, BTreeMap<Item, Verdict>> =
            toml::from_str(text).map_err(|e| OverrideError::Parse(e.span().map(|s| s.start)))?;
        let mut out = self.clone();
        for (g, items) in ov {
            for (it, v) in items {
                if v != Verdict::Forbidden {
                    return Err(OverrideError::CannotEnable(g, it, v));
                }
                if let Some(cell) = out
                    .games
                    .get_mut(&g)
                    .and_then(|game| game.items.get_mut(&it))
                {
                    cell.verdict = v;
                }
            }
        }
        Ok(out)
    }
}

/// Names of the matrix games that are running: by full image name, and Minecraft by window. `images` are the process
/// image names; `windows` are `(owner image name, window class)` pairs of the visible top-level windows.
pub fn running_games(
    matrix: &Matrix,
    images: &[String],
    windows: &[(String, String)],
) -> Vec<(GameId, String)> {
    let mut ids = matrix.running_games(images);
    for g in matrix.running_games_by_window(windows) {
        if !ids.contains(&g) {
            ids.push(g);
        }
    }
    ids.into_iter()
        .map(|g| (g, matrix.game(g).name.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m() -> Matrix {
        Matrix::embedded().expect("embedded matrix loads")
    }

    #[test]
    fn every_game_has_every_item() {
        let m = m();
        for g in GameId::ALL {
            assert_eq!(m.game(g).items.len(), Item::ALL.len(), "{g:?}");
        }
    }

    #[test]
    fn baseline_runs_unless_forbidden_other_items_need_allowed() {
        let mut m = m();
        for (v, base, other) in [
            (Verdict::Allowed, true, true),
            (Verdict::Unverified, true, false),
            (Verdict::Gray, true, false),
            (Verdict::Forbidden, false, false),
        ] {
            for it in [Item::O1, Item::O3, Item::A1] {
                m.games
                    .get_mut(&GameId::Lol)
                    .unwrap()
                    .items
                    .get_mut(&it)
                    .unwrap()
                    .verdict = v;
            }
            assert_eq!(m.enabled(GameId::Lol, Item::O1), base, "{v:?}");
            assert_eq!(m.enabled(GameId::Lol, Item::O3), other, "{v:?}");
            assert_eq!(m.enabled(GameId::Lol, Item::A1), other, "{v:?}");
        }
    }

    #[test]
    fn unknown_game_runs_baseline_only() {
        let m = m();
        for it in Item::ALL {
            assert_eq!(
                m.enabled(GameId::Unknown, it),
                Item::BASELINE.contains(&it),
                "{it:?}"
            );
        }
    }

    #[test]
    fn no_action_is_enabled_for_a_matrix_game() {
        let m = m();
        for g in [
            GameId::Lol,
            GameId::Valorant,
            GameId::Fortnite,
            GameId::Overwatch2,
            GameId::MinecraftJava,
        ] {
            for it in [Item::A1, Item::A2, Item::A3, Item::A4, Item::A5, Item::A7] {
                assert!(!m.enabled(g, it), "{g:?}/{it:?}");
            }
        }
    }

    #[test]
    fn allowed_cells_have_sources_and_a_date() {
        let m = m();
        for g in GameId::ALL {
            for it in Item::ALL {
                let c = &m.game(g).items[&it];
                if c.verdict == Verdict::Allowed {
                    assert!(
                        !c.sources.is_empty()
                            && c.sources.iter().all(|s| s.starts_with("https://"))
                    );
                    assert!(is_iso_date(c.date.as_deref().unwrap()));
                }
            }
        }
    }

    #[test]
    fn allowed_without_source_is_rejected() {
        let bad = EMBEDDED.replacen(
            "sources = [\"https://github.com/MatteoPetronelli/FrameAutopsy\"]",
            "sources = []",
            1,
        );
        assert!(matches!(
            Matrix::parse(&bad),
            Err(MatrixError::AllowedWithoutSource(..))
        ));
    }

    #[test]
    fn missing_item_is_a_load_error() {
        let bad = EMBEDDED.replacen("[games.lol.items.A8]", "[games.lol.items.A8_gone]", 1);
        assert!(Matrix::parse(&bad).is_err());
    }

    #[test]
    fn override_can_disable() {
        let m = m().with_override("[lol]\nO1 = \"forbidden\"\n").unwrap();
        assert!(!m.enabled(GameId::Lol, Item::O1));
        assert!(m.enabled(GameId::Valorant, Item::O1));
    }

    #[test]
    fn override_cannot_enable_and_names_the_item() {
        let err = m()
            .with_override("[valorant]\nA1 = \"allowed\"\n")
            .unwrap_err();
        assert_eq!(
            err,
            OverrideError::CannotEnable(GameId::Valorant, Item::A1, Verdict::Allowed)
        );
        assert!(err.to_string().contains("A1"));
    }

    #[test]
    fn override_rejects_unknown_game_unknown_item_and_oversize() {
        let m = m();
        assert!(matches!(
            m.with_override("[nope]\nA1 = \"forbidden\"\n"),
            Err(OverrideError::Parse(_))
        ));
        assert!(matches!(
            m.with_override("[lol]\nZ9 = \"forbidden\"\n"),
            Err(OverrideError::Parse(_))
        ));
        let big = format!("# {}\n", "x".repeat(OVERRIDE_MAX_BYTES));
        assert_eq!(m.with_override(&big).unwrap_err(), OverrideError::TooLarge);
    }

    #[test]
    fn running_games_matches_full_names_case_insensitively() {
        let m = Matrix::embedded().unwrap();
        let n = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            m.running_games(&n(&["League of Legends.exe"])),
            vec![GameId::Lol]
        );
        assert_eq!(
            m.running_games(&n(&["LEAGUE OF LEGENDS.EXE"])),
            vec![GameId::Lol]
        );
        assert!(
            m.running_games(&n(&["League of Legends"])).is_empty(),
            "no prefix match"
        );
        assert!(m
            .running_games(&n(&["League of Legends.exe.bak"]))
            .is_empty());
        assert!(m
            .running_games(&n(&["explorer.exe", "javaw.exe"]))
            .is_empty());
        assert!(m.running_games(&[]).is_empty());
    }

    fn w(image: &str, class: &str) -> (String, String) {
        (image.to_owned(), class.to_owned())
    }

    #[test]
    fn minecraft_is_found_by_a_glfw_window_of_a_java_process() {
        let m = Matrix::embedded().unwrap();
        // read on the user machine 2026-11-22
        let cobbleverse = [
            w("javaw.exe", "GLFW30"),
            w("Code.exe", "Chrome_WidgetWin_1"),
        ];
        assert_eq!(
            m.running_games_by_window(&cobbleverse),
            vec![GameId::MinecraftJava]
        );
        assert_eq!(
            m.running_games_by_window(&[w("JAVA.EXE", "GLFW30")]),
            vec![GameId::MinecraftJava]
        );
    }

    #[test]
    fn an_ide_or_another_java_program_is_not_minecraft() {
        let m = Matrix::embedded().unwrap();
        // IntelliJ as read on the user machine: idea64.exe, class SunAwtFrame
        assert!(m
            .running_games_by_window(&[w("idea64.exe", "SunAwtFrame")])
            .is_empty());
        // a Java program with a Swing window
        assert!(m
            .running_games_by_window(&[w("javaw.exe", "SunAwtFrame")])
            .is_empty());
        // the right class but not owned by Java
        assert!(m
            .running_games_by_window(&[w("glfwdemo.exe", "GLFW30")])
            .is_empty());
        // the class is compared exactly
        assert!(m
            .running_games_by_window(&[w("javaw.exe", "GLFW3")])
            .is_empty());
        assert!(m
            .running_games_by_window(&[w("javaw.exe", "glfw30")])
            .is_empty());
        assert!(m.running_games_by_window(&[]).is_empty());
    }

    #[test]
    fn games_with_an_image_name_are_not_found_by_window() {
        let m = Matrix::embedded().unwrap();
        assert!(m
            .running_games_by_window(&[w("League of Legends.exe", "GLFW30")])
            .is_empty());
    }

    #[test]
    fn an_override_file_is_read_as_untrusted_input() {
        let d = std::env::temp_dir().join(format!("fa-ovr-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let m = m();
        let w = |name: &str, bytes: &[u8]| {
            let p = d.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        // a valid file disables, an oversized one, a malformed one and an enabling one are refused as a whole
        let ok = w(
            "ok.toml",
            b"[lol]
O1 = \"forbidden\"
",
        );
        assert!(!m
            .with_override_file(&ok)
            .unwrap()
            .enabled(GameId::Lol, Item::O1));
        let big = w("big.toml", &vec![b'#'; OVERRIDE_MAX_BYTES + 1]);
        assert!(matches!(
            m.with_override_file(&big),
            Err(OverrideError::File(_))
        ));
        let bad = w(
            "bad.toml",
            b"[lol]
SECRET-CONTENT = 1
",
        );
        let err = m.with_override_file(&bad).unwrap_err();
        assert!(matches!(err, OverrideError::Parse(_)));
        assert!(
            !err.to_string().contains("SECRET"),
            "errors never quote the file: {err}"
        );
        let enable = w(
            "enable.toml",
            b"[lol]
O3 = \"allowed\"
",
        );
        assert!(matches!(
            m.with_override_file(&enable),
            Err(OverrideError::CannotEnable(..))
        ));
        assert!(matches!(
            m.with_override_file(&d.join("missing.toml")),
            Err(OverrideError::File(_))
        ));
    }
}
