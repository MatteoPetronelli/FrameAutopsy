//! The UI-to-collector command channel (spec `collector-service`, "Command channel"; threats T05, T07).
//!
//! A frame body is MessagePack of the whitelist enum `Command`. Parsing is strict (`deny_unknown_fields`, trailing bytes
//! refused, 64 KiB cap) and `IdTable::validate` then checks every id against what the collector itself issued, so a
//! forged id never reaches an action. No field can carry a PID, a path or an argument. In lot 7 only `GetStatus` has an
//! effect; the others are parsed, validated and logged.
//!
//! Errors and logs name the kind of rejection, never the bytes received.

use crate::matrix::GameId;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Largest frame body, checked before the body is read (the pipe and this parser share it).
pub const MAX_MESSAGE: usize = 64 * 1024;
/// Longest accepted `rule_id`.
const RULE_ID_MAX: usize = 64;

/// Opaque id issued by the collector (a proposal or an experiment); the UI only echoes it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Ask,
    Auto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Command {
    GetStatus,
    ApplyProposal {
        id: Id,
    },
    RejectProposal {
        id: Id,
    },
    SetAutonomy {
        rule_id: String,
        game_id: GameId,
        mode: Mode,
    },
    StartExperiment {
        rule_id: String,
        game_id: GameId,
    },
    StopExperiment {
        id: Id,
    },
    EmergencyStop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Reject {
    #[error("message larger than the cap")]
    TooLarge,
    #[error("message does not match the command schema")]
    Malformed,
    #[error("id was never issued by the collector")]
    UnissuedId,
    #[error("rule id is not one of the embedded rules")]
    UnknownRule,
}

/// What the collector answers on the pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Status {
        pid: u32,
        uptime_s: u64,
        frames: u64,
    },
    /// Parsed and validated; in lot 7 only `GetStatus` has an effect.
    Accepted,
    Rejected {
        reason: String,
    },
}

pub fn encode_reply(r: &Reply) -> Vec<u8> {
    rmp_serde::to_vec_named(r).expect("a reply always serialises")
}

pub fn decode_reply(bytes: &[u8]) -> Result<Reply, Reject> {
    if bytes.len() > MAX_MESSAGE {
        return Err(Reject::TooLarge);
    }
    rmp_serde::from_slice(bytes).map_err(|_| Reject::Malformed)
}

/// Wire form of a command (named fields), for the UI and tests.
pub fn encode(cmd: &Command) -> Vec<u8> {
    rmp_serde::to_vec_named(cmd).expect("a command always serialises")
}

/// Strict parse: whole buffer consumed, size capped, schema exact.
pub fn decode(bytes: &[u8]) -> Result<Command, Reject> {
    if bytes.len() > MAX_MESSAGE {
        return Err(Reject::TooLarge);
    }
    let mut cursor = bytes;
    let mut de = rmp_serde::Deserializer::new(&mut cursor);
    let cmd = Command::deserialize(&mut de).map_err(|_| Reject::Malformed)?;
    if !cursor.is_empty() {
        return Err(Reject::Malformed);
    }
    Ok(cmd)
}

/// What the collector issued: proposals, experiments, and the rules it knows.
#[derive(Debug, Default)]
pub struct IdTable {
    proposals: HashSet<u64>,
    experiments: HashSet<u64>,
    rules: HashSet<String>,
    next: u64,
    salt: u64,
}

impl IdTable {
    /// `rules` are the embedded rule ids (lot 10); `salt` makes ids unguessable (per-run random in the collector).
    pub fn new(rules: impl IntoIterator<Item = String>, salt: u64) -> Self {
        Self {
            rules: rules.into_iter().collect(),
            salt,
            ..Self::default()
        }
    }

    fn fresh(&mut self) -> u64 {
        self.next += 1;
        // A bijection of the counter (odd multiplier) xor the salt: unique, and not a plain counter on the wire.
        self.next.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.salt
    }

    pub fn issue_proposal(&mut self) -> Id {
        let v = self.fresh();
        self.proposals.insert(v);
        Id(v)
    }

    pub fn issue_experiment(&mut self) -> Id {
        let v = self.fresh();
        self.experiments.insert(v);
        Id(v)
    }

    /// Checks every id and rule of `cmd` against the table.
    pub fn validate(&self, cmd: Command) -> Result<Command, Reject> {
        match &cmd {
            Command::ApplyProposal { id } | Command::RejectProposal { id }
                if !self.proposals.contains(&id.0) =>
            {
                Err(Reject::UnissuedId)
            }
            Command::StopExperiment { id } if !self.experiments.contains(&id.0) => {
                Err(Reject::UnissuedId)
            }
            Command::SetAutonomy { rule_id, .. } | Command::StartExperiment { rule_id, .. }
                if rule_id.len() > RULE_ID_MAX || !self.rules.contains(rule_id) =>
            {
                Err(Reject::UnknownRule)
            }
            _ => Ok(cmd),
        }
    }

    /// One frame body in, one validated command out.
    pub fn handle(&self, body: &[u8]) -> Result<Command, Reject> {
        self.validate(decode(body)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn table() -> IdTable {
        IdTable::new(["stutter.dpc".to_string()], 0xDEAD_BEEF)
    }

    #[test]
    fn every_command_round_trips_and_validates_with_issued_ids() {
        let mut t = table();
        let p = t.issue_proposal();
        let e = t.issue_experiment();
        for c in [
            Command::GetStatus,
            Command::ApplyProposal { id: p },
            Command::RejectProposal { id: p },
            Command::SetAutonomy {
                rule_id: "stutter.dpc".into(),
                game_id: GameId::Lol,
                mode: Mode::Ask,
            },
            Command::StartExperiment {
                rule_id: "stutter.dpc".into(),
                game_id: GameId::FaLab,
            },
            Command::StopExperiment { id: e },
            Command::EmergencyStop,
        ] {
            assert_eq!(decode(&encode(&c)).unwrap(), c);
            assert_eq!(t.handle(&encode(&c)).unwrap(), c);
        }
    }

    #[test]
    fn an_id_of_the_wrong_kind_or_never_issued_is_refused() {
        let mut t = table();
        let p = t.issue_proposal();
        let e = t.issue_experiment();
        assert_eq!(
            t.handle(&encode(&Command::StopExperiment { id: p })),
            Err(Reject::UnissuedId)
        );
        assert_eq!(
            t.handle(&encode(&Command::ApplyProposal { id: e })),
            Err(Reject::UnissuedId)
        );
        assert_eq!(
            t.handle(&encode(&Command::ApplyProposal { id: Id(0) })),
            Err(Reject::UnissuedId)
        );
    }

    #[test]
    fn an_unknown_rule_is_refused() {
        let t = table();
        let c = Command::StartExperiment {
            rule_id: "nope".into(),
            game_id: GameId::Lol,
        };
        assert_eq!(t.handle(&encode(&c)), Err(Reject::UnknownRule));
    }

    #[test]
    fn an_unknown_variant_an_extra_field_or_a_pid_or_path_is_malformed() {
        // {"Format": null}
        let unknown = rmp_serde::to_vec_named(&serde_json::json!({ "Format": null })).unwrap();
        // {"ApplyProposal": {"id": 1, "pid": 4242}}
        let extra = rmp_serde::to_vec_named(
            &serde_json::json!({ "ApplyProposal": { "id": 1, "pid": 4242 } }),
        )
        .unwrap();
        // {"ApplyProposal": {"id": "C:\\Windows\\System32\\cmd.exe"}}
        let path =
            rmp_serde::to_vec_named(&serde_json::json!({ "ApplyProposal": { "id": "C:\\x.exe" } }))
                .unwrap();
        // {"GetStatus": {"cmd": "calc"}} (unit variant with a payload)
        let payload =
            rmp_serde::to_vec_named(&serde_json::json!({ "GetStatus": { "cmd": "calc" } }))
                .unwrap();
        for bad in [unknown, extra, path, payload] {
            assert_eq!(decode(&bad), Err(Reject::Malformed));
        }
    }

    #[test]
    fn trailing_bytes_and_an_oversized_message_are_refused() {
        let mut ok = encode(&Command::GetStatus);
        assert!(decode(&ok).is_ok());
        ok.push(0);
        assert_eq!(decode(&ok), Err(Reject::Malformed));
        assert_eq!(decode(&vec![0u8; MAX_MESSAGE + 1]), Err(Reject::TooLarge));
        assert!(decode(&vec![0u8; MAX_MESSAGE]).is_err_and(|e| e == Reject::Malformed));
    }

    proptest! {
        /// Arbitrary bytes never panic; with an empty table nothing carrying an id or a rule is ever validated.
        #[test]
        fn arbitrary_bytes_never_panic_and_never_yield_an_unissued_id(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            if let Ok(c) = IdTable::default().handle(&bytes) {
                prop_assert!(matches!(c, Command::GetStatus | Command::EmergencyStop));
            }
        }

        /// Structured forgery: any id the table did not issue is refused, any issued id is accepted.
        #[test]
        fn only_issued_ids_pass(id in any::<u64>(), n in 1usize..8) {
            let mut t = IdTable::new([], 7);
            let issued: Vec<Id> = (0..n).map(|_| t.issue_proposal()).collect();
            let r = t.handle(&encode(&Command::ApplyProposal { id: Id(id) }));
            prop_assert_eq!(r.is_ok(), issued.contains(&Id(id)));
        }
    }
}
