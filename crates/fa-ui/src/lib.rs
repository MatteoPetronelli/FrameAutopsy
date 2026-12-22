//! The FrameAutopsy window (lot 9): reads what the collector recorded. It never writes the store or the shared memory,
//! sends no command, opens no process and never asks for the foreground. UI text is French.
#![forbid(unsafe_code)]

pub mod app;
pub mod data;
pub mod decimate;
pub mod export;
pub mod live;
