//! Flop and latch kernels.
//!
//! These follow the `always` blocks in Yosys `simlib.v` exactly, including
//! how they treat unknowns. A control input is compared with its active
//! level first, giving 1, 0 or X, and an edge is Verilog's `posedge` of
//! that: 0 to 1, 0 to X, or X to 1. A condition that is X does not hold.
//!
//! A step sees all of its input changes at once. When several inputs of the
//! Yosys model change in the same instant its result depends on the order
//! the simulator happens to process them in; the kernels take the new value
//! of every input, which is the result with no such race.

use creda_core::{Bit, Value};

use crate::logic::known;

/// `signal == active level`, as a single bit.
fn level(bit: Bit, active: bool) -> Bit {
    match bit {
        Bit::Zero => known(!active),
        Bit::One => known(active),
        Bit::X | Bit::Z => Bit::X,
    }
}

/// Verilog `posedge` between two levels.
fn rises(before: Bit, after: Bit) -> bool {
    matches!(
        (before, after),
        (Bit::Zero, Bit::One | Bit::X) | (Bit::X, Bit::One)
    )
}

/// What a flop has besides clock, data and an optional enable.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Control {
    None,
    /// `ARST`: an edge on it, or a clock edge while it is active, loads
    /// `value`.
    AsyncReset {
        active: bool,
        value: Value,
    },
    /// `SRST`: loads `value` on a clock edge. With `enable_gates_reset` the
    /// enable must also be active for the reset to happen.
    SyncReset {
        active: bool,
        value: Value,
        enable_gates_reset: bool,
    },
    /// `ALOAD AD`: like an asynchronous reset to the value on `AD`.
    AsyncLoad {
        active: bool,
    },
    /// `SET CLR`: one bit each per data bit; clear wins.
    SetClear {
        set_active: bool,
        clear_active: bool,
    },
}

/// An edge triggered cell. Inputs are `CLK`, then the control inputs named
/// on [`Control`], then `EN` if the flop has an enable, then `D`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FlopOp {
    pub clock_rising: bool,
    /// The enable's active level, if the flop has one.
    pub enable: Option<bool>,
    pub control: Control,
}

impl FlopOp {
    /// Applies a change of inputs from `prev` to `now`.
    pub fn step(&self, prev: &[&Value], now: &[&Value], q: &mut Value) {
        let data = now[now.len() - 1];
        let enabled = match self.enable {
            Some(active) => level(now[now.len() - 2].bit(0), active) == Bit::One,
            None => true,
        };
        let edge = |index: usize, active: bool| {
            let after = level(now[index].bit(0), active);
            (
                rises(level(prev[index].bit(0), active), after),
                after == Bit::One,
            )
        };
        let (clock, _) = edge(0, self.clock_rising);

        match &self.control {
            Control::None => {
                if clock && enabled {
                    *q = data.clone();
                }
            }
            Control::SyncReset {
                active,
                value,
                enable_gates_reset,
            } => {
                let (_, reset) = edge(1, *active);
                if clock && (enabled || (reset && !enable_gates_reset)) {
                    *q = if reset { value.clone() } else { data.clone() };
                }
            }
            Control::AsyncReset { active, value } => {
                let (reset_edge, reset) = edge(1, *active);
                if clock || reset_edge {
                    if reset {
                        *q = value.clone();
                    } else if enabled {
                        *q = data.clone();
                    }
                }
            }
            Control::AsyncLoad { active } => {
                let (load_edge, load) = edge(1, *active);
                if clock || load_edge {
                    if load {
                        *q = now[2].clone();
                    } else if enabled {
                        *q = data.clone();
                    }
                }
            }
            Control::SetClear {
                set_active,
                clear_active,
            } => {
                for bit in 0..q.width() {
                    let per_bit = |index: usize, active: bool| {
                        let after = level(now[index].bit(bit), active);
                        (
                            rises(level(prev[index].bit(bit), active), after),
                            after == Bit::One,
                        )
                    };
                    let (set_edge, set) = per_bit(1, *set_active);
                    let (clear_edge, clear) = per_bit(2, *clear_active);
                    if clock || set_edge || clear_edge {
                        if clear {
                            q.set_bit(bit, Bit::Zero);
                        } else if set {
                            q.set_bit(bit, Bit::One);
                        } else if enabled {
                            q.set_bit(bit, data.bit(bit));
                        }
                    }
                }
            }
        }
    }
}

/// A level sensitive cell. The comment on each variant gives its inputs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LatchOp {
    /// `EN D`
    Data { enable_active: bool },
    /// `EN ARST D`
    AsyncReset {
        enable_active: bool,
        reset_active: bool,
        value: Value,
    },
    /// `SET CLR`, one bit each per stored bit; clear wins.
    SetClear {
        set_active: bool,
        clear_active: bool,
    },
    /// `EN SET CLR D`
    DataSetClear {
        enable_active: bool,
        set_active: bool,
        clear_active: bool,
    },
}

impl LatchOp {
    /// Brings `q` up to date with the inputs.
    pub fn step(&self, now: &[&Value], q: &mut Value) {
        let on =
            |index: usize, bit: u32, active: bool| level(now[index].bit(bit), active) == Bit::One;
        match self {
            LatchOp::Data { enable_active } => {
                if on(0, 0, *enable_active) {
                    *q = now[1].clone();
                }
            }
            LatchOp::AsyncReset {
                enable_active,
                reset_active,
                value,
            } => {
                if on(1, 0, *reset_active) {
                    *q = value.clone();
                } else if on(0, 0, *enable_active) {
                    *q = now[2].clone();
                }
            }
            LatchOp::SetClear {
                set_active,
                clear_active,
            } => {
                for bit in 0..q.width() {
                    if on(1, bit, *clear_active) {
                        q.set_bit(bit, Bit::Zero);
                    } else if on(0, bit, *set_active) {
                        q.set_bit(bit, Bit::One);
                    }
                }
            }
            LatchOp::DataSetClear {
                enable_active,
                set_active,
                clear_active,
            } => {
                for bit in 0..q.width() {
                    if on(2, bit, *clear_active) {
                        q.set_bit(bit, Bit::Zero);
                    } else if on(1, bit, *set_active) {
                        q.set_bit(bit, Bit::One);
                    } else if on(0, 0, *enable_active) {
                        q.set_bit(bit, now[3].bit(bit));
                    }
                }
            }
        }
    }
}
