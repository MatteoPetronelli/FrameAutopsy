//! `fa install` / `fa uninstall` (ELEVATED terminal) and `fa collector status` (no admin).
//!
//! Install copies the binaries to `%ProgramFiles%\FrameAutopsy` (admin-only write), hardens
//! `%ProgramData%\FrameAutopsy` (owner Administrators, SYSTEM and Administrators full, Users read and execute), records
//! the installing user's SID in its `config`, and registers the task "FrameAutopsy Collector" from an XML that `fa`
//! writes itself (no user-supplied path in it). The system tools are called by full path from `%SystemRoot%`.

use fa_collector::run::{data_dir, PIPE_NAME};
use fa_collector::status::{self, SHM_NAME};
use fa_core::command::{decode_reply, encode, Command, MAX_MESSAGE};
use fa_storage::Store;
use fa_sync::layout::STATUS_WORDS;
use fa_sync::shared::Subscriber;
use fa_win::pipe;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as Proc, ExitCode};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TASK: &str = "FrameAutopsy Collector";
const COLLECTOR: &str = "fa-collector.exe";
const UI: &str = "fa-ui.exe";

fn sys32(tool: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
        .join("System32")
        .join(tool)
}

fn install_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into()))
        .join("FrameAutopsy")
}

fn run_tool(tool: &str, args: &[&std::ffi::OsStr]) -> io::Result<String> {
    let out = Proc::new(sys32(tool)).args(args).output()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        Err(io::Error::other(format!(
            "{tool} a échoué ({}) : {}{}",
            out.status,
            text.trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

fn os(s: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(s)
}

/// `"DOMAIN\user","S-1-5-21-..."` (the output of `whoami /user /fo csv /nh`).
pub fn parse_whoami(csv: &str) -> Option<(String, String)> {
    let line = csv.lines().find(|l| l.starts_with('"'))?;
    let mut parts = line.trim().trim_matches('"').split("\",\"");
    let user = parts.next()?.to_string();
    let sid = parts.next()?.to_string();
    (parts.next().is_none() && fa_collector::config::valid_sid(&sid) && !user.is_empty())
        .then_some((user, sid))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The task definition: at logon of `user`, highest run level, one instance, no time limit, no battery stop. Priority 6 is
/// the normal class: 7, the default, is below normal and starves the collector when the CPU is saturated.
pub fn task_xml(user: &str, exe: &Path) -> String {
    let (u, e) = (xml_escape(user), xml_escape(&exe.to_string_lossy()));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>FrameAutopsy collector (observation only)</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{u}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{u}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>6</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{e}</Command></Exec></Actions>
</Task>
"#
    )
}

fn utf16_bom(text: &str) -> Vec<u8> {
    let mut v = vec![0xFF, 0xFE];
    for u in text.encode_utf16() {
        v.extend_from_slice(&u.to_le_bytes());
    }
    v
}

fn is_reparse(p: &Path) -> io::Result<bool> {
    use std::os::windows::fs::MetadataExt;
    Ok(std::fs::symlink_metadata(p)?.file_attributes() & 0x400 != 0)
}

/// Creates or hardens the data directory (threat T03).
fn harden_data_dir(dir: &Path) -> io::Result<()> {
    if dir.exists() {
        if is_reparse(dir)? || !dir.is_dir() {
            return Err(io::Error::other(
                "le dossier de données existe déjà mais n'est pas un dossier ordinaire (lien ou fichier) : supprimez-le à la main",
            ));
        }
    } else {
        std::fs::create_dir_all(dir)?;
    }
    let d = dir.as_os_str();
    run_tool("icacls.exe", &[d, os("/setowner"), os("*S-1-5-32-544")])?;
    run_tool(
        "icacls.exe",
        &[
            d,
            os("/inheritance:r"),
            os("/grant:r"),
            os("*S-1-5-18:(OI)(CI)F"),
            os("*S-1-5-32-544:(OI)(CI)F"),
            os("*S-1-5-32-545:(OI)(CI)RX"),
        ],
    )?;
    Ok(())
}

fn ui_open(names: &[String]) -> bool {
    names.iter().any(|n| n.eq_ignore_ascii_case(UI))
}

/// Windows locks a running executable: stop before anything is changed. Names only, no process handle.
fn refuse_if_ui_open() -> io::Result<()> {
    if ui_open(&fa_win::procs::process_names()?) {
        return Err(io::Error::other(
            "la fenêtre FrameAutopsy (fa-ui.exe) est ouverte : fermez-la puis relancez la commande, rien n'a été modifié",
        ));
    }
    Ok(())
}

pub fn install() -> io::Result<()> {
    let here = std::env::current_exe()?;
    let src_dir = here
        .parent()
        .ok_or_else(|| io::Error::other("pas de dossier"))?;
    refuse_if_ui_open()?;
    let (collector_src, ui_src) = (src_dir.join(COLLECTOR), src_dir.join(UI));
    for (src, name) in [(&collector_src, COLLECTOR), (&ui_src, UI)] {
        if !src.is_file() {
            return Err(io::Error::other(format!(
                "{name} introuvable à côté de fa.exe : lancez `cargo build --release -p fa -p fa-collector -p fa-ui`"
            )));
        }
    }
    let who = run_tool(
        "whoami.exe",
        &[os("/user"), os("/fo"), os("csv"), os("/nh")],
    )?;
    let (user, sid) = parse_whoami(&who).ok_or_else(|| {
        io::Error::other("whoami n'a pas donné un utilisateur et un SID lisibles")
    })?;

    // Stop a running collector first (a running executable cannot be replaced).
    let _ = run_tool("schtasks.exe", &[os("/End"), os("/TN"), os(TASK)]);
    let prog = install_dir();
    std::fs::create_dir_all(&prog).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "impossible de créer {} ({e}) : ouvrez un PowerShell administrateur",
                prog.display()
            ),
        )
    })?;
    for (from, name) in [
        (collector_src.as_path(), COLLECTOR),
        (ui_src.as_path(), UI),
        (here.as_path(), "fa.exe"),
    ] {
        let to = prog.join(name);
        let mut last = Ok(0);
        for _ in 0..10 {
            last = std::fs::copy(from, &to);
            if last.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        last.map_err(|e| io::Error::new(e.kind(), format!("copie vers {} : {e}", to.display())))?;
    }

    let data = data_dir();
    harden_data_dir(&data)?;
    let cfg = data.join(fa_collector::config::CONFIG_FILE);
    let _ = std::fs::remove_file(&cfg); // never trust a pre-existing one
    std::fs::write(&cfg, format!("sid={sid}\n"))?;

    let xml = data.join("task.xml");
    std::fs::write(&xml, utf16_bom(&task_xml(&user, &prog.join(COLLECTOR))))?;
    let created = run_tool(
        "schtasks.exe",
        &[
            os("/Create"),
            os("/TN"),
            os(TASK),
            os("/XML"),
            xml.as_os_str(),
            os("/F"),
        ],
    );
    let _ = std::fs::remove_file(&xml);
    created?;
    run_tool("schtasks.exe", &[os("/Run"), os("/TN"), os(TASK)])?;
    println!(
        "Installé : {} ; tâche « {TASK} » (à l'ouverture de session de {user}, droits maximaux) ; données dans {}.",
        prog.display(),
        data.display()
    );
    Ok(())
}

pub fn uninstall(purge_data: bool) -> io::Result<()> {
    refuse_if_ui_open()?;
    let _ = run_tool("schtasks.exe", &[os("/End"), os("/TN"), os(TASK)]);
    match run_tool(
        "schtasks.exe",
        &[os("/Delete"), os("/TN"), os(TASK), os("/F")],
    ) {
        Ok(_) => println!("Tâche « {TASK} » supprimée."),
        Err(e) => println!("Tâche non supprimée (absente ?) : {e}"),
    }
    let prog = install_dir();
    let mut last = Ok(());
    for _ in 0..20 {
        last = match std::fs::remove_dir_all(&prog) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        };
        if last.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    last?;
    println!("{} supprimé.", prog.display());
    if purge_data {
        let data = data_dir();
        if data.exists() && !is_reparse(&data)? {
            std::fs::remove_dir_all(&data)?;
            println!("{} supprimé.", data.display());
        }
    } else {
        println!(
            "Données conservées dans {} (--purge-data pour les supprimer).",
            data_dir().display()
        );
    }
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// `fa collector status`: reads the shared memory (read-only) and asks `GetStatus` over the pipe.
/// `fa collector store`: what the collector recorded. Run elevated (the database may be open in WAL mode).
pub fn store_cmd() -> io::Result<()> {
    let store = Store::open_read_only(&data_dir().join("store.db")).map_err(io::Error::other)?;
    for row in store.summaries().map_err(io::Error::other)? {
        let Some(s) = row.summary else {
            println!(
                "session {} #{} : illisible (autre format)",
                row.game, row.session
            );
            continue;
        };
        println!(
            "session {} #{} : {} frames, {:.1} FPS moyens, 1 % low {:.1}, 0,1 % low {:.1}, P99 {:.1} ms, {} stutters",
            row.game, row.session, s.frames, s.avg_fps, s.low1_fps, s.low01_fps, s.p99_ms, s.stutters
        );
    }
    let entries = store.incidents().map_err(io::Error::other)?;
    println!("{} incidents", entries.len());
    for e in entries {
        let Ok(i) = store.load(e.id) else {
            println!("#{} {} octets, illisible (autre format)", e.id, e.size);
            continue;
        };
        let worst = i.frames.iter().map(|f| f.frametime).max().unwrap_or(0);
        println!(
            "#{} {} octets, {} frames, {} pics, pire frame {:.1} ms, {} tranches, {} sondes, {} processus",
            e.id,
            e.size,
            i.frames.len(),
            i.spikes,
            worst as f64 * 1000.0 / i.tick_hz.max(1) as f64,
            i.buckets.len(),
            i.probes.len(),
            i.context.processes.len(),
        );
    }
    Ok(())
}

pub fn status_cmd() -> ExitCode {
    let sub = match Subscriber::open(SHM_NAME) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
            eprintln!(
                "Versions différentes : ce programme et le collecteur ne viennent pas de la même version. Relancez « fa install »."
            );
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!(
                "Collecteur injoignable (mémoire partagée : {e}). Est-il installé et lancé ?"
            );
            return ExitCode::FAILURE;
        }
    };
    let mut w = [0u64; STATUS_WORDS];
    if sub.reader.read_status(&mut w, 100_000).is_err() {
        eprintln!("Instantané périmé : le collecteur n'écrit plus.");
        return ExitCode::FAILURE;
    }
    println!("{}", status::describe(&w, now_ms()));
    match ask_status() {
        Ok(line) => println!("pipe : {line}"),
        Err(e) => println!("pipe : échec ({e})"),
    }
    ExitCode::SUCCESS
}

fn ask_status() -> io::Result<String> {
    let mut c = pipe::connect(PIPE_NAME)?;
    let body = encode(&Command::GetStatus);
    let mut frame = (body.len() as u32).to_le_bytes().to_vec();
    frame.extend(body);
    c.write_all(&frame)?;
    let mut head = [0u8; 4];
    c.read_exact(&mut head)?;
    let len = u32::from_le_bytes(head) as usize;
    if len > MAX_MESSAGE {
        return Err(io::Error::other("réponse trop grande"));
    }
    let mut buf = vec![0u8; len];
    c.read_exact(&mut buf)?;
    let reply = decode_reply(&buf).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(format!("{reply:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_ui_is_found_by_its_exact_name() {
        let l = |n: &str| vec!["explorer.exe".to_string(), n.to_string()];
        assert!(ui_open(&l("fa-ui.exe")) && ui_open(&l("FA-UI.EXE")));
        assert!(!ui_open(&l("fa-ui.exe.bak")) && !ui_open(&l("fa.exe")));
    }

    #[test]
    fn whoami_output_is_parsed_and_junk_is_refused() {
        let ok = "\"PC\\PC\",\"S-1-5-21-1-2-3-1001\"\r\n";
        assert_eq!(
            parse_whoami(ok),
            Some(("PC\\PC".into(), "S-1-5-21-1-2-3-1001".into()))
        );
        assert_eq!(parse_whoami("INFO: nothing"), None);
        assert_eq!(parse_whoami("\"a\",\"S-1-5-)(A;;GA;;;WD\""), None);
    }

    #[test]
    fn the_task_xml_points_only_at_the_given_exe_and_escapes_the_user() {
        let x = task_xml(
            "PC\\a&b<c",
            Path::new(r"C:\Program Files\FrameAutopsy\fa-collector.exe"),
        );
        assert!(x.contains("<Command>C:\\Program Files\\FrameAutopsy\\fa-collector.exe</Command>"));
        assert!(x.contains("PC\\a&amp;b&lt;c"));
        assert!(
            x.contains("<RunLevel>HighestAvailable</RunLevel>") && x.contains("<LogonTrigger>")
        );
        assert_eq!(x.matches("<Command>").count(), 1);
        assert!(!x.contains("target"), "no build directory in the task");
        assert!(x.contains("<Priority>6</Priority>"), "normal class");
    }
}
