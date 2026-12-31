//! Pure logic: window ring, rules, compliance matrix. No `unsafe` allowed here.
#![forbid(unsafe_code)]

pub mod command;
pub mod health;
pub mod health_text;
pub mod hole;
pub mod matrix;
pub mod probe_plan;
pub mod series;
pub mod status;
pub mod summary;
pub mod untrusted;
pub mod window;

pub mod target;

pub mod clock;
