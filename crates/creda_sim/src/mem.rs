//! The `$mem_v2` kernel: a memory with any number of read and write ports.
//!
//! This follows the model in Yosys `simlib.v` step for step. On a change of
//! its inputs it does, in order: clocked reads of the old contents, writes,
//! unclocked reads of the new contents, then read port resets.

use creda_core::{Bit, Value};

/// Input order of the kernel.
pub const INPUTS: [&str; 9] = [
    "RD_CLK", "RD_EN", "RD_ARST", "RD_SRST", "RD_ADDR", "WR_CLK", "WR_EN", "WR_ADDR", "WR_DATA",
];
const RD_CLK: usize = 0;
const RD_EN: usize = 1;
const RD_ARST: usize = 2;
const RD_SRST: usize = 3;
const RD_ADDR: usize = 4;
const WR_CLK: usize = 5;
const WR_EN: usize = 6;
const WR_ADDR: usize = 7;
const WR_DATA: usize = 8;
/// The inputs whose change makes the model run. A change of only `RD_EN`
/// or `RD_SRST` does nothing until a clock moves.
const WATCHED: [usize; 7] = [RD_CLK, RD_ARST, RD_ADDR, WR_CLK, WR_EN, WR_ADDR, WR_DATA];

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MemOp {
    pub size: u32,
    pub offset: i64,
    pub abits: u32,
    pub width: u32,
    pub init: Value,
    pub rd_ports: u32,
    pub wr_ports: u32,
    /// One bit per read port.
    pub rd_clk_enable: Value,
    pub rd_clk_polarity: Value,
    pub rd_ce_over_srst: Value,
    /// One bit per read port and write port pair.
    pub rd_transparency: Value,
    pub rd_collision_x: Value,
    /// One word per read port.
    pub rd_arst_value: Value,
    pub rd_srst_value: Value,
    pub rd_init_value: Value,
    /// One bit per write port.
    pub wr_clk_enable: Value,
    pub wr_clk_polarity: Value,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MemState {
    pub words: Vec<Value>,
    pub rd_data: Value,
    /// True until the first step. The model evaluates once at power-up, so
    /// the first step always runs, and read ports with no clock show the
    /// contents from the start.
    pub fresh: bool,
}

/// A parameter bit; bits beyond the parameter's width are zero.
fn param(value: &Value, index: u32) -> Bit {
    if index < value.width() {
        value.bit(index)
    } else {
        Bit::Zero
    }
}

/// Whether a port acts now. A port with no clock always does; a clocked
/// port does on a clean edge of the right direction, 0 to 1 or 1 to 0 with
/// both values known.
///
/// This departs from the Yosys model in one place. The model tests the
/// clock with `casez`, in which a Z clock matches anything, so a floating
/// clock makes the port act on every evaluation, and the model then
/// retriggers itself forever. Here a Z clock is like X: no edge.
fn port_active(enable: Bit, polarity: Bit, last: Bit, this: Bit) -> bool {
    match (enable, polarity) {
        (Bit::Zero, _) => true,
        (Bit::One, Bit::One) => last == Bit::Zero && this == Bit::One,
        (Bit::One, Bit::Zero) => last == Bit::One && this == Bit::Zero,
        _ => false,
    }
}

impl MemOp {
    pub fn init(&self) -> MemState {
        // The model shifts INIT arithmetically, so past its top bit it
        // reads as that bit.
        let top = match self.init.width() {
            0 => Bit::X,
            width => self.init.bit(width - 1),
        };
        let word = |index: u32| {
            Value::from_bits((0..self.width).map(|bit| {
                let at = u64::from(index) * u64::from(self.width) + u64::from(bit);
                if at < u64::from(self.init.width()) {
                    self.init.bit(at as u32)
                } else {
                    top
                }
            }))
        };
        let total = self.rd_ports * self.width;
        MemState {
            words: (0..self.size).map(word).collect(),
            rd_data: Value::from_bits((0..total).map(|bit| param(&self.rd_init_value, bit))),
            fresh: true,
        }
    }

    /// The word an address selects, if the address is known and in range.
    fn index(&self, addresses: &Value, port: u32) -> Option<usize> {
        let address = addresses.slice(port * self.abits, self.abits).to_u64()?;
        let index = i64::try_from(address).ok()?.checked_sub(self.offset)?;
        (0..i64::from(self.size))
            .contains(&index)
            .then_some(index as usize)
    }

    fn read(&self, state: &MemState, addresses: &Value, port: u32) -> Value {
        match self.index(addresses, port) {
            Some(index) => state.words[index].clone(),
            None => Value::filled(self.width, Bit::X),
        }
    }

    /// Applies a change of inputs from `prev` to `now`.
    pub fn step(&self, prev: &[&Value], now: &[&Value], state: &mut MemState) {
        let fresh = std::mem::take(&mut state.fresh);
        if !fresh && WATCHED.iter().all(|&input| prev[input] == now[input]) {
            return;
        }
        let before = state.rd_data.clone();
        self.pass(prev[RD_CLK], prev[WR_CLK], now, state);
        // The model also runs when its own read data changes. By then the
        // clocks are no longer at an edge, so only ports with no clock act
        // again; a write port with no clock thereby wins over a clocked one
        // at the same address. A third run would change nothing.
        if state.rd_data != before {
            self.pass(now[RD_CLK], now[WR_CLK], now, state);
        }
    }

    /// One evaluation of the model, with the clock values it last saw.
    fn pass(&self, last_rd_clk: &Value, last_wr_clk: &Value, now: &[&Value], state: &mut MemState) {
        let width = self.width;
        let is_one = |input: usize, bit: u32| now[input].bit(bit) == Bit::One;
        let rd_active = |port: u32| {
            port_active(
                param(&self.rd_clk_enable, port),
                param(&self.rd_clk_polarity, port),
                last_rd_clk.bit(port),
                now[RD_CLK].bit(port),
            )
        };
        let wr_active = |port: u32| {
            port_active(
                param(&self.wr_clk_enable, port),
                param(&self.wr_clk_polarity, port),
                last_wr_clk.bit(port),
                now[WR_CLK].bit(port),
            )
        };
        let mut rd_data = state.rd_data.clone();
        let set_word = |rd_data: &mut Value, port: u32, word: &Value| {
            for bit in 0..width {
                rd_data.set_bit(
                    port * width + bit,
                    if bit < word.width() {
                        word.bit(bit)
                    } else {
                        Bit::Zero
                    },
                );
            }
        };

        // Clocked reads see the contents from before this step's writes,
        // unless the port is transparent to a write port at the same
        // address.
        for port in 0..self.rd_ports {
            let clocked = param(&self.rd_clk_enable, port) == Bit::One;
            if !(clocked && is_one(RD_EN, port) && rd_active(port)) {
                continue;
            }
            set_word(&mut rd_data, port, &self.read(state, now[RD_ADDR], port));
            for writer in 0..self.wr_ports {
                let read_address = now[RD_ADDR].slice(port * self.abits, self.abits);
                let write_address = now[WR_ADDR].slice(writer * self.abits, self.abits);
                let same = read_address.is_known() && read_address == write_address;
                if !(wr_active(writer) && same) {
                    continue;
                }
                let pair = port * self.wr_ports + writer;
                for bit in (0..width).filter(|&bit| is_one(WR_EN, writer * width + bit)) {
                    if param(&self.rd_transparency, pair) == Bit::One {
                        rd_data.set_bit(port * width + bit, now[WR_DATA].bit(writer * width + bit));
                    }
                    if param(&self.rd_collision_x, pair) == Bit::One {
                        rd_data.set_bit(port * width + bit, Bit::X);
                    }
                }
            }
        }

        // Writes, bit by bit under the write enable. A write to an unknown
        // or out of range address does nothing.
        for writer in (0..self.wr_ports).filter(|&writer| wr_active(writer)) {
            let Some(index) = self.index(now[WR_ADDR], writer) else {
                continue;
            };
            for bit in (0..width).filter(|&bit| is_one(WR_EN, writer * width + bit)) {
                state.words[index].set_bit(bit, now[WR_DATA].bit(writer * width + bit));
            }
        }

        // Unclocked reads see this step's writes.
        for port in 0..self.rd_ports {
            if param(&self.rd_clk_enable, port) == Bit::Zero {
                set_word(&mut rd_data, port, &self.read(state, now[RD_ADDR], port));
            }
        }

        for port in 0..self.rd_ports {
            let reset_allowed =
                is_one(RD_EN, port) || param(&self.rd_ce_over_srst, port) == Bit::Zero;
            let word = |values: &Value| {
                Value::from_bits((0..width).map(|bit| param(values, port * width + bit)))
            };
            if is_one(RD_SRST, port) && rd_active(port) && reset_allowed {
                set_word(&mut rd_data, port, &word(&self.rd_srst_value));
            }
            if is_one(RD_ARST, port) {
                set_word(&mut rd_data, port, &word(&self.rd_arst_value));
            }
        }
        state.rd_data = rd_data;
    }
}
