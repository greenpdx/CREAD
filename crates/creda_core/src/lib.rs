//! Design IR, 4-state values and elaboration.
//!
//! This crate does no file, clock or thread access, so it builds for
//! `wasm32-unknown-unknown` unchanged.

pub mod analyze;
pub mod cell;
pub mod elab;
pub mod ir;
pub mod netlist;
pub mod ops;
pub mod value;

pub use value::{Bit, Value};
