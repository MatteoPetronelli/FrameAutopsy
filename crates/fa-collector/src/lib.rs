//! The elevated, headless collector (lot 7): observes the baseline items, publishes into the shared mapping, serves the
//! command pipe. No `unsafe` here: the C boundary lives in `fa-win` and `fa-sync`.
#![forbid(unsafe_code)]

pub mod analysis;
pub mod config;
pub mod log;
pub mod overhead;
mod pace;
pub mod probes;
pub mod run;
pub use fa_core::status;
pub mod worker;
