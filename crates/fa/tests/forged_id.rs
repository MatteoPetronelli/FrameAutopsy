//! Task 4.3: a forged id sent over the real command pipe is rejected and nothing is applied.

use fa_core::command::{encode, Command, IdTable, Reject};
use fa_win::pipe::{connect, PipeServer};
use std::io::Write;
use std::time::Duration;

const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;WD)";
const T: Duration = Duration::from_secs(5);

#[test]
fn a_forged_id_over_the_pipe_is_rejected_and_an_issued_one_is_accepted() {
    let name = format!("FaForged{}", std::process::id());
    let server = PipeServer::create(&name, SDDL).unwrap();
    let mut table = IdTable::new([], 1);
    let issued = table.issue_proposal();
    let t = std::thread::spawn(move || {
        let mut applied = Vec::new();
        let mut rejected = Vec::new();
        for _ in 0..2 {
            assert!(server.accept(T).unwrap());
            let body = server.read_message(T).unwrap();
            match table.handle(&body) {
                Ok(c) => applied.push(c),
                Err(r) => rejected.push(r),
            }
            server.disconnect();
        }
        (applied, rejected)
    });
    for cmd in [
        Command::ApplyProposal {
            id: fa_core::command::Id(0xFEED_FACE),
        },
        Command::ApplyProposal { id: issued },
    ] {
        let mut c = connect(&name).unwrap();
        let body = encode(&cmd);
        let mut frame = (body.len() as u32).to_le_bytes().to_vec();
        frame.extend(body);
        c.write_all(&frame).unwrap();
        // Wait until the server has dropped this client before connecting again.
        std::thread::sleep(Duration::from_millis(100));
    }
    let (applied, rejected) = t.join().unwrap();
    assert_eq!(rejected, vec![Reject::UnissuedId]);
    assert_eq!(applied, vec![Command::ApplyProposal { id: issued }]);
}
