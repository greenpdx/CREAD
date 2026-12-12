//! Schematics: the model the editor works on, the text files it is kept
//! in, and its lowering to the netlist IR the simulator runs.
//!
//! This crate reads no files and knows no browser. It takes and gives
//! text, so everything in it is tested natively.

pub mod block;
pub mod cond;
pub mod draw;
pub mod edit;
pub mod editor;
pub mod expr;
pub mod file;
pub mod fsm;
pub mod fsm_analysis;
pub mod fsm_edit;
pub mod fsm_tables;
pub mod generate;
pub mod geometry;
pub mod hdl;
pub mod hierarchy;
pub mod index;
pub mod layout;
pub mod library;
pub mod lower;
pub mod lower_fsm;
pub mod model;
pub mod reshape;
pub mod symbol;
pub mod verilog;
pub mod view;
pub mod workspace;

pub use edit::{Command, Document};
pub use expr::{Expr, ExprError};
pub use lower::{LowerError, lower};
pub use model::{Module, Project};
pub use workspace::Workspace;
