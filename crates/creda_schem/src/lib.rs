//! Schematics: the model the editor works on, the text files it is kept
//! in, and its lowering to the netlist IR the simulator runs.
//!
//! This crate reads no files and knows no browser. It takes and gives
//! text, so everything in it is tested natively.

pub mod expr;
pub mod file;
pub mod library;
pub mod lower;
pub mod model;

pub use expr::{Expr, ExprError};
pub use lower::{LowerError, lower};
pub use model::{Module, Project};
