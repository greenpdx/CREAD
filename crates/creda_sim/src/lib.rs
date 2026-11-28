//! Hybrid 4-state simulator on Yosys style cells.
//!
//! This crate does no file, clock or thread access, so it builds for
//! `wasm32-unknown-unknown` unchanged.
//!
//! The kernels here are the reference implementation of every cell. They
//! favor being obviously the same as the Yosys models over speed; fast
//! paths are added beside them and checked against them.

pub mod alu;
pub mod bench;
mod big;
pub mod comb;
pub mod engine;
mod fast;
pub mod kernel;
mod logic;
pub mod mem;
pub mod state;

pub use engine::{Delay, Engine, Options, PowerUp, Sim, SimError, Snapshot};
pub use kernel::{Kernel, KernelError, State};
