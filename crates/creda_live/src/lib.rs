//! A drawn project being simulated by hand.
//!
//! A [`Session`] holds the simulator for a project's top module, what
//! drives each of its inputs, and the log of everything done to it. The
//! log, a [`Bench`], is the whole stimulus of a run: played again on the
//! same project it gives the same values at every instant, here or in a
//! browser.
//!
//! Nothing here knows about a browser, a worker or a file.

pub mod bench;
pub mod breaks;
pub mod console;
pub mod cover;
pub mod history;
pub mod session;
pub mod testbench;
pub mod vcd;
pub mod wave;

pub use bench::{Bench, Step, What, parse_value};
pub use history::{Column, History};
pub use session::{Drive, Input, Memory, Session, Signal, key};
