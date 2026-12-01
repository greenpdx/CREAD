//! The fast engine.
//!
//! It follows the same model of an instant as the reference engines, and
//! must give the same results; it is fuzzed against them. What differs is
//! how the work is done:
//!
//! - **One flat array holds every signal**, two bitplanes side by side, so
//!   a signal of up to 64 bits is two machine words and nothing allocates.
//! - **Each cell is compiled once** into an operation with the places of
//!   its operands already worked out.
//! - **The common case runs on plain integers.** An operation on operands
//!   of up to 64 bits with no unknown bits is ordinary machine arithmetic.
//! - **Only what changed is evaluated**, found through a bitmap kept in
//!   evaluation order, so no pass walks the whole design.
//! - **A flop is evaluated only when it could act**: on the active edge of
//!   its clock, or when its asynchronous reset changes. A change of its
//!   data or enable, or the other clock edge, needs no work.
//! - **The flops on a clock are handled together.** A clock edge is noted
//!   once, however many flops it reaches.
//! - **Operands are read where they come from.** Elaboration inserts a
//!   slice or join wherever a cell reads part of a signal or several
//!   together. Here an operation reads those bits straight from the
//!   signals they belong to, and a slice or join that nothing else reads
//!   is never evaluated at all.
//!
//! Anything else, an unknown operand, a wide arithmetic value, an unusual
//! cell, goes to the reference kernel for that cell. So the fast paths
//! only have to be right where they are simple, and every cell type works
//! from the start.

use std::collections::BTreeMap;

use creda_core::analyze::comb_order;
use creda_core::cell::{CellKind, Class};
use creda_core::ir::Param;
use creda_core::netlist::{Driver, Netlist, Part, SignalId};
use creda_core::value::words;
use creda_core::{Bit, Value};

use crate::comb::{Binary, Unary};
use crate::engine::{Options, PowerUp, SimError, Stats};
use crate::kernel::{Kernel, State};

/// Rounds allowed in one instant before the design is declared unstable.
const ROUND_LIMIT: u32 = 10_000;

/// Where a signal lives in the arena: its `a` plane, then its `b` plane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Slot {
    offset: u32,
    width: u32,
}

impl Slot {
    fn words(self) -> usize {
        words(self.width)
    }

    fn a(self) -> usize {
        self.offset as usize
    }

    fn b(self) -> usize {
        self.offset as usize + self.words()
    }
}

/// The low `width` bits set.
fn mask(width: u32) -> u64 {
    if width >= 64 {
        u64::MAX
    } else {
        (1 << width) - 1
    }
}

/// Sign extends the low `width` bits to 64.
fn sign_extend(value: u64, width: u32) -> u64 {
    if width >= 64 {
        return value;
    }
    let shift = 64 - width;
    (((value << shift) as i64) >> shift) as u64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NarrowOp {
    Unary(Unary),
    Binary(Binary),
}

/// A run of bits copied from one signal into the result.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Segment {
    from: Slot,
    from_bit: u32,
    to_bit: u32,
    len: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FlopMode {
    Plain,
    /// With `enable_gates_reset`, the reset needs the enable too.
    SyncReset {
        enable_gates_reset: bool,
    },
    AsyncReset,
}

/// A constant zero of 64 bits, at the start of the arena.
const ZERO: Slot = Slot {
    offset: 0,
    width: 64,
};

/// Where the bits of an operand of at most 64 bits are read from.
#[derive(Clone, PartialEq, Eq, Debug)]
enum View {
    /// The whole of a signal.
    Whole(Slot),
    /// One run of bits of a signal.
    Part { from: Slot, bit: u32, width: u32 },
    /// Several runs, joined.
    Pieces(Vec<Segment>),
}

impl View {
    /// The operand's bits, and which of them are unknown.
    fn read(&self, arena: &[u64]) -> (u64, u64) {
        match self {
            View::Whole(slot) => (arena[slot.a()], arena[slot.a() + 1]),
            &View::Part { from, bit, width } => (
                field(&arena[from.a()..], bit, width),
                field(&arena[from.b()..], bit, width),
            ),
            View::Pieces(segments) => {
                let mut value = (0, 0);
                for segment in segments {
                    let from = segment.from;
                    value.0 |=
                        field(&arena[from.a()..], segment.from_bit, segment.len) << segment.to_bit;
                    value.1 |=
                        field(&arena[from.b()..], segment.from_bit, segment.len) << segment.to_bit;
                }
                value
            }
        }
    }
}

/// A run of bits of a signal, or of zeros if `signal` is `NONE`, before it
/// has been given a place in an operand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Piece {
    signal: u32,
    bit: u32,
    len: u32,
}

const NONE: u32 = u32::MAX;

/// Adds a piece to a list, joining it to the last if it carries on from it.
fn push_piece(pieces: &mut Vec<Piece>, piece: Piece) {
    match pieces.last_mut() {
        Some(last)
            if last.signal == piece.signal
                && (piece.signal == NONE || last.bit + last.len == piece.bit) =>
        {
            last.len += piece.len;
        }
        _ if piece.len > 0 => pieces.push(piece),
        _ => {}
    }
}

/// What a flop's data input is read as.
#[derive(Clone, PartialEq, Eq, Debug)]
enum FlopData {
    Narrow(View),
    Wide(Slot),
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Flop {
    clock: Slot,
    clock_rising: bool,
    /// The reset input and its active level.
    control: Option<(Slot, bool)>,
    /// The enable input and its active level.
    enable: Option<(Slot, bool)>,
    data: FlopData,
    mode: FlopMode,
    /// The reset value: `a` plane then `b` plane.
    value: Vec<u64>,
}

/// A memory in the common form: clocked writes, words of at most 64 bits,
/// no read port resets in use, and nothing unknown on its controls. Other
/// memories, and this one whenever a control is unknown, go to the kernel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Memory {
    size: u32,
    offset: i64,
    abits: u32,
    width: u32,
    rd_ports: u32,
    wr_ports: u32,
    /// One bit per read port: it has a clock, and which edge.
    rd_clocked: u64,
    rd_rising: u64,
    /// One bit per write port: which edge.
    wr_rising: u64,
    rd_clk: Slot,
    rd_en: Slot,
    rd_arst: Slot,
    rd_srst: Slot,
    rd_addr: Slot,
    wr_clk: Slot,
    wr_en: Slot,
    wr_addr: Slot,
    wr_data: Slot,
}

/// Up to 64 bits of a plane, starting at any bit.
fn field(plane: &[u64], bit: u32, len: u32) -> u64 {
    let (word, shift) = ((bit / 64) as usize, bit % 64);
    let low = plane[word] >> shift;
    let value = if shift + len > 64 {
        low | plane[word + 1] << (64 - shift)
    } else {
        low
    };
    value & mask(len)
}

/// One cell, compiled.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Node {
    /// An operator on operands of at most 64 bits. A unary operator has
    /// an empty `b`.
    Narrow {
        op: NarrowOp,
        a: View,
        b: View,
        a_width: u32,
        b_width: u32,
        a_signed: bool,
        b_signed: bool,
    },
    /// Wiring that something still reads as a signal: the result is
    /// assembled from pieces of other signals, with zero where no piece
    /// lands.
    Copy(Vec<Segment>),
    /// A choice between two operands of at most 64 bits.
    Mux {
        a: View,
        b: View,
        select: View,
    },
    /// A choice among operands of at most 64 bits, by at most 64 select
    /// bits: `choices[i]` for bit `i`, `a` for none.
    Pmux {
        a: View,
        choices: Vec<View>,
        select: View,
    },
    WideMux {
        a: Slot,
        b: Slot,
        select: Slot,
    },
    /// `b` holds one word of the output's width per select bit.
    WidePmux {
        a: Slot,
        b: Slot,
        select: Slot,
    },
    Flop(Flop),
    /// A memory, with a compiled form if it has one.
    Memory(Option<Box<Memory>>),
    /// Logic or a latch, always done by its reference kernel.
    Generic,
    /// A flop, or a memory with very many ports, always done by its
    /// reference kernel.
    GenericState,
    /// Wiring that nothing reads as a signal. Never evaluated; its
    /// output signal is not kept up to date.
    Dead,
}

/// Copies `len` bits from `source` starting at `from_bit` into `target`
/// starting at `to_bit`. Both are little endian words.
fn blit(source: &[u64], mut from_bit: u32, target: &mut [u64], mut to_bit: u32, mut len: u32) {
    while len > 0 {
        let (from_word, from_shift) = ((from_bit / 64) as usize, from_bit % 64);
        let (to_word, to_shift) = ((to_bit / 64) as usize, to_bit % 64);
        let count = len.min(64 - from_shift).min(64 - to_shift);
        let bits = (source[from_word] >> from_shift) & mask(count);
        target[to_word] = (target[to_word] & !(mask(count) << to_shift)) | (bits << to_shift);
        from_bit += count;
        to_bit += count;
        len -= count;
    }
}

/// The result of a narrow operator on known operands, before it is cut to
/// the output width. These must agree with the kernels in `comb.rs`.
fn narrow(
    op: NarrowOp,
    (a, a_width, a_signed): (u64, u32, bool),
    (b, b_width, b_signed): (u64, u32, bool),
    y_width: u32,
) -> u64 {
    let flag = u64::from;
    match op {
        NarrowOp::Unary(op) => {
            let extended = if a_signed { sign_extend(a, a_width) } else { a };
            match op {
                Unary::Not => !extended,
                Unary::Pos => extended,
                Unary::Neg => extended.wrapping_neg(),
                Unary::ReduceAnd => flag(a == mask(a_width)),
                Unary::ReduceOr | Unary::ReduceBool => flag(a != 0),
                Unary::ReduceXor => flag(a.count_ones() % 2 == 1),
                Unary::ReduceXnor => flag(a.count_ones().is_multiple_of(2)),
                Unary::LogicNot => flag(a == 0),
            }
        }
        NarrowOp::Binary(op) => {
            // Operands are extended as signed only when both are signed.
            let both = a_signed && b_signed;
            let (x, z) = if both {
                (sign_extend(a, a_width), sign_extend(b, b_width))
            } else {
                (a, b)
            };
            // A shifted value is extended by its own sign alone.
            let shifted = if a_signed { sign_extend(a, a_width) } else { a };
            let logical_right = || {
                let value = shifted & mask(a_width.max(y_width));
                if b >= 64 { 0 } else { value >> b }
            };
            match op {
                Binary::And => x & z,
                Binary::Or => x | z,
                Binary::Xor => x ^ z,
                Binary::Xnor => !(x ^ z),
                Binary::Add => x.wrapping_add(z),
                Binary::Sub => x.wrapping_sub(z),
                Binary::Mul => x.wrapping_mul(z),
                Binary::Lt if both => flag((x as i64) < (z as i64)),
                Binary::Le if both => flag((x as i64) <= (z as i64)),
                Binary::Ge if both => flag((x as i64) >= (z as i64)),
                Binary::Gt if both => flag((x as i64) > (z as i64)),
                Binary::Lt => flag(x < z),
                Binary::Le => flag(x <= z),
                Binary::Ge => flag(x >= z),
                Binary::Gt => flag(x > z),
                Binary::Eq | Binary::Eqx => flag(x == z),
                Binary::Ne | Binary::Nex => flag(x != z),
                Binary::LogicAnd => flag(a != 0 && b != 0),
                Binary::LogicOr => flag(a != 0 || b != 0),
                Binary::Shl | Binary::Sshl => {
                    if b >= 64 {
                        0
                    } else {
                        shifted << b
                    }
                }
                Binary::Shr => logical_right(),
                Binary::Sshr if a_signed => ((shifted as i64) >> b.min(63)) as u64,
                Binary::Sshr => logical_right(),
                Binary::Div
                | Binary::Mod
                | Binary::DivFloor
                | Binary::ModFloor
                | Binary::Pow
                | Binary::Shift
                | Binary::Shiftx => unreachable!("not compiled as narrow"),
            }
        }
    }
}

/// Everything about a fast simulation that changes as it runs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FastSnapshot {
    time: u64,
    arena: Vec<u64>,
    states: Vec<State>,
    prev: Vec<Vec<Value>>,
    flop_prev: Vec<[u64; 4]>,
    is_due: Vec<bool>,
    due_groups: Vec<u64>,
    due_state: Vec<u32>,
    clock_prev: Vec<[u64; 2]>,
    due_clocks: Vec<u32>,
    clock_due: Vec<bool>,
}

pub struct FastSim {
    arena: Vec<u64>,
    slots: Vec<Slot>,
    /// For each signal, the cells that must be evaluated when it changes.
    readers: Vec<Vec<u32>>,
    /// For each signal, the compiled flops it clocks: those that act on
    /// its falling edge, then those that act on its rising edge.
    clocked: Vec<[Vec<u32>; 2]>,
    /// Per signal: its value when the flops it clocks last looked, as
    /// the `a` and `b` bit. Only kept for signals that clock something.
    clock_prev: Vec<[u64; 2]>,
    /// Clocks that have changed since their flops last looked.
    due_clocks: Vec<u32>,
    clock_due: Vec<bool>,
    nodes: Vec<Node>,
    /// The output signal of each cell.
    output: Vec<u32>,
    /// The input signals of each cell, in its kernel's order.
    inputs: Vec<Vec<u32>>,
    kernels: Vec<Kernel>,
    /// What each cell stores, for cells done by their kernels.
    states: Vec<State>,
    /// Inputs at the last evaluation, for flops and memories done by
    /// their kernels.
    prev: Vec<Vec<Value>>,
    /// Clock and reset at the last evaluation of a compiled flop: the `a`
    /// and `b` bit of each.
    flop_prev: Vec<[u64; 4]>,
    stateful: Vec<bool>,
    names: Vec<String>,

    /// Logic in evaluation order: groups of cells and whether each loops.
    groups: Vec<(Vec<u32>, bool)>,
    /// The group each logic cell is in.
    group_of: Vec<u32>,
    /// One bit per group: it has a cell waiting to be evaluated.
    due_groups: Vec<u64>,
    /// Per cell; for logic it matters only inside a looped group.
    is_due: Vec<bool>,
    /// Flops and memories waiting to be evaluated.
    due_state: Vec<u32>,

    scratch: Vec<u64>,
    /// New flop outputs, held until every flop has been evaluated, and
    /// the cells they belong to, in the same order.
    stage: Vec<u64>,
    batch: Vec<u32>,
    time: u64,
    stats: Stats,
}

/// What a flop or latch holds at power-up: its kernel's state, with the
/// design's declared initial value and the power-up mode applied.
pub(crate) fn power_up_state(
    netlist: &Netlist,
    kernel: &Kernel,
    output: u32,
    options: Options,
) -> State {
    let mut state = kernel.init();
    if let (State::Q(q), Some(init)) = (&mut state, &netlist.signals[output as usize].init) {
        for bit in (0..q.width()).filter(|&bit| init.bit(bit).is_known()) {
            q.set_bit(bit, init.bit(bit));
        }
    }
    if options.power_up == PowerUp::Zero {
        state.zero_unknowns();
    }
    state
}

/// The pieces a signal is made of, looking through wiring: a signal
/// driven by a slice, join or buffer is the pieces of what that reads.
fn pieces_of(
    signal: u32,
    netlist: &Netlist,
    wiring: &[Option<u32>],
    memo: &mut [Option<Vec<Piece>>],
    depth: u32,
) -> Vec<Piece> {
    if let Some(known) = &memo[signal as usize] {
        return known.clone();
    }
    let width = netlist.signals[signal as usize].width;
    let whole = vec![Piece {
        signal,
        bit: 0,
        len: width,
    }];
    // Wiring this deep is taken to be a loop, and read as the signal it is.
    let Some(cell) = wiring[signal as usize].filter(|_| depth < 64) else {
        return whole;
    };
    let cell = &netlist.cells[cell as usize];
    let mut input = |port: &str| {
        let pin = cell
            .inputs
            .iter()
            .find(|pin| pin.port == port)
            .expect("the kernel checked its ports");
        pieces_of(pin.signal.0, netlist, wiring, memo, depth + 1)
    };
    let mut pieces = Vec::new();
    match cell.kind {
        CellKind::Buf => pieces = input("A"),
        CellKind::Concat => {
            for port in ["A", "B"] {
                input(port)
                    .into_iter()
                    .for_each(|piece| push_piece(&mut pieces, piece));
            }
        }
        CellKind::Join => {
            for index in 0..cell.inputs.len() {
                input(&index.to_string())
                    .into_iter()
                    .for_each(|piece| push_piece(&mut pieces, piece));
            }
        }
        CellKind::Slice => {
            // Bits `offset..offset + width` of the input, and zeros past
            // its end.
            let offset = cell.param_u64("OFFSET").unwrap_or(u64::MAX);
            let (start, end) = (offset, offset.saturating_add(width.into()));
            let mut at = 0u64;
            for piece in input("A") {
                let (from, to) = (at.max(start), (at + u64::from(piece.len)).min(end));
                if from < to {
                    let cut = Piece {
                        signal: piece.signal,
                        bit: piece.bit + (from - at) as u32,
                        len: (to - from) as u32,
                    };
                    push_piece(&mut pieces, cut);
                }
                at += u64::from(piece.len);
            }
            let have: u32 = pieces.iter().map(|piece| piece.len).sum();
            push_piece(
                &mut pieces,
                Piece {
                    signal: NONE,
                    bit: 0,
                    len: width - have,
                },
            );
        }
        _ => return whole,
    }
    memo[signal as usize] = Some(pieces.clone());
    pieces
}

impl FastSim {
    pub fn new(netlist: &Netlist, options: Options) -> Result<FastSim, SimError> {
        // Lay the signals out after the constant zero, and give each its
        // starting value.
        let mut slots = Vec::with_capacity(netlist.signals.len());
        let mut next = 2 * ZERO.words() as u32;
        for signal in &netlist.signals {
            slots.push(Slot {
                offset: next,
                width: signal.width,
            });
            next += 2 * words(signal.width) as u32;
        }
        let count = netlist.cells.len();
        let mut sim = FastSim {
            arena: vec![0; next as usize],
            slots,
            readers: vec![Vec::new(); netlist.signals.len()],
            clocked: vec![[Vec::new(), Vec::new()]; netlist.signals.len()],
            clock_prev: vec![[1, 1]; netlist.signals.len()],
            due_clocks: Vec::new(),
            clock_due: vec![false; netlist.signals.len()],
            batch: Vec::new(),
            nodes: Vec::with_capacity(count),
            output: Vec::with_capacity(count),
            inputs: Vec::with_capacity(count),
            kernels: Vec::with_capacity(count),
            states: Vec::with_capacity(count),
            prev: Vec::with_capacity(count),
            flop_prev: Vec::with_capacity(count),
            stateful: Vec::with_capacity(count),
            names: Vec::with_capacity(count),
            groups: Vec::new(),
            group_of: vec![u32::MAX; count],
            due_groups: Vec::new(),
            is_due: vec![true; count],
            due_state: Vec::new(),
            scratch: Vec::new(),
            stage: Vec::new(),
            time: 0,
            stats: Stats::default(),
        };
        for (index, signal) in netlist.signals.iter().enumerate() {
            let start = match &signal.driver {
                Driver::Const(value) => value.clone(),
                _ => Value::filled(signal.width, Bit::X),
            };
            sim.store(index as u32, &start);
        }

        // What every signal is made of, looking through wiring.
        let is_wiring = |kind: CellKind| {
            matches!(
                kind,
                CellKind::Slice | CellKind::Concat | CellKind::Join | CellKind::Buf
            )
        };
        let mut wiring: Vec<Option<u32>> = vec![None; netlist.signals.len()];
        for (index, cell) in netlist
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| is_wiring(cell.kind))
        {
            wiring[cell.outputs[0].signal.index()] = Some(index as u32);
        }
        let mut memo = vec![None; netlist.signals.len()];
        let pieces: Vec<Vec<Piece>> = (0..netlist.signals.len() as u32)
            .map(|signal| pieces_of(signal, netlist, &wiring, &mut memo, 0))
            .collect();

        // Compile every cell. `uses` are the signals a cell reads as they
        // stand, which must therefore be kept up to date; `wakes` are the
        // signals whose change makes it due.
        let mut uses: Vec<Vec<u32>> = Vec::with_capacity(count);
        let mut wakes: Vec<Vec<u32>> = Vec::with_capacity(count);
        for (index, cell) in netlist.cells.iter().enumerate() {
            let kernel = Kernel::for_cell(netlist, cell).map_err(|error| SimError::Kernel {
                cell: cell.name.clone(),
                error,
            })?;
            let signal = |port: &str| {
                let pin = cell
                    .inputs
                    .iter()
                    .chain(&cell.outputs)
                    .find(|pin| pin.port == port);
                pin.expect("the kernel checked its ports").signal.0
            };
            let inputs: Vec<u32> = kernel.inputs().iter().map(|port| signal(port)).collect();
            let output = signal(kernel.output());
            let stateful = matches!(cell.kind.class(), Class::Flop | Class::Memory);
            let state = power_up_state(netlist, &kernel, output, options);
            // A stateful cell shows its stored value from the start.
            match &state {
                State::None => {}
                State::Q(q) => {
                    sim.store(output, q);
                }
                State::Memory(memory) => {
                    sim.store(output, &memory.rd_data);
                }
            }

            let mut read = Vec::new();
            let node = sim.compile(cell.kind, &cell.params, &inputs, output, &pieces, &mut read);
            let (used, woken): (Vec<u32>, Vec<u32>) = match &node {
                // A compiled flop acts on its clock, handled apart, and on
                // an asynchronous reset. Its data and enable are only
                // looked at then.
                Node::Flop(flop) => {
                    sim.clocked[inputs[0] as usize][usize::from(flop.clock_rising)]
                        .push(index as u32);
                    let data = inputs.len() - 1;
                    let mut used = inputs[..data].to_vec();
                    match flop.data {
                        FlopData::Narrow(_) => used.append(&mut read),
                        FlopData::Wide(_) => used.push(inputs[data]),
                    }
                    let woken = match flop.mode {
                        FlopMode::AsyncReset => vec![inputs[1]],
                        _ => Vec::new(),
                    };
                    (used, woken)
                }
                // A memory acts on everything but its read enables and
                // synchronous resets, which matter only at a clock edge.
                Node::Memory(_) => {
                    let ports = kernel.inputs().iter().zip(&inputs);
                    let watched =
                        ports.filter(|(port, _)| !matches!(port.as_str(), "RD_EN" | "RD_SRST"));
                    (inputs.clone(), watched.map(|(_, &input)| input).collect())
                }
                // These read their operands where they come from.
                Node::Narrow { .. } | Node::Mux { .. } | Node::Pmux { .. } => (read.clone(), read),
                _ => (inputs.clone(), inputs.clone()),
            };
            // Before time zero every input was unknown, as in Verilog.
            let unknown = |sim: &FastSim| -> Vec<Value> {
                let widths = inputs.iter().map(|&input| sim.slots[input as usize].width);
                widths.map(|width| Value::filled(width, Bit::X)).collect()
            };
            sim.prev.push(if node == Node::GenericState {
                unknown(&sim)
            } else {
                Vec::new()
            });
            sim.flop_prev.push(match &node {
                // A memory remembers a bit per port.
                Node::Memory(_) => {
                    let unknown = |index: usize| mask(sim.slots[inputs[index] as usize].width);
                    [unknown(0), unknown(0), unknown(5), unknown(5)]
                }
                _ => [1, 1, 1, 1],
            });
            sim.nodes.push(node);
            sim.output.push(output);
            sim.inputs.push(inputs);
            sim.kernels.push(kernel);
            sim.states.push(state);
            sim.stateful.push(stateful);
            sim.names.push(cell.name.clone());
            uses.push(used);
            wakes.push(woken);
        }

        // Wiring is kept only where its output is read as a signal: by a
        // cell, by other wiring that is kept, or by a named net or port.
        let mut needed = vec![false; netlist.signals.len()];
        let parts = netlist
            .nets
            .iter()
            .map(|net| &net.parts)
            .chain(netlist.ports.iter().map(|port| &port.parts));
        for part in parts.flatten() {
            if let Part::Signal { signal, .. } = part {
                needed[signal.index()] = true;
            }
        }
        let mut pending: Vec<u32> = Vec::new();
        for (index, cell) in netlist.cells.iter().enumerate() {
            if !is_wiring(cell.kind) {
                pending.extend(&uses[index]);
            }
        }
        pending.extend((0..needed.len() as u32).filter(|&signal| needed[signal as usize]));
        let mut kept = vec![false; count];
        while let Some(signal) = pending.pop() {
            needed[signal as usize] = true;
            if let Some(cell) = wiring[signal as usize].filter(|&cell| !kept[cell as usize]) {
                kept[cell as usize] = true;
                pending.extend(&uses[cell as usize]);
            }
        }
        for (index, cell) in netlist.cells.iter().enumerate() {
            if is_wiring(cell.kind) && !kept[index] {
                sim.nodes[index] = Node::Dead;
                sim.is_due[index] = false;
                continue;
            }
            for &input in &wakes[index] {
                if !sim.readers[input as usize].contains(&(index as u32)) {
                    sim.readers[input as usize].push(index as u32);
                }
            }
            if sim.stateful[index] {
                sim.due_state.push(index as u32);
            }
        }

        for (group, members) in comb_order(netlist).into_iter().enumerate() {
            let cells: Vec<u32> = members.cells.iter().map(|cell| cell.0).collect();
            for &cell in &cells {
                sim.group_of[cell as usize] = group as u32;
            }
            sim.groups.push((cells, members.looped));
        }
        // Everything is evaluated once at time zero.
        sim.due_groups = vec![u64::MAX; sim.groups.len().div_ceil(64)];
        if let Some(last) = sim.due_groups.last_mut() {
            *last &= mask((sim.groups.len() - 1) as u32 % 64 + 1);
        }
        let widest = sim
            .slots
            .iter()
            .map(|slot| 2 * slot.words())
            .max()
            .unwrap_or(0);
        sim.scratch = vec![0; widest];
        Ok(sim)
    }

    /// Chooses how a cell is done. `read` receives the signals whose bits
    /// its operands are read from, where that is not its inputs as wired.
    fn compile(
        &self,
        kind: CellKind,
        params: &BTreeMap<String, Param>,
        inputs: &[u32],
        output: u32,
        pieces: &[Vec<Piece>],
        read: &mut Vec<u32>,
    ) -> Node {
        use CellKind as K;
        let slot = |index: usize| self.slots[inputs[index] as usize];
        let y = self.slots[output as usize];
        let flag = |name: &str| match params.get(name) {
            Some(Param::Bits(value)) => value.to_u64().is_some_and(|number| number != 0),
            _ => false,
        };
        let fits = |widths: &[u32]| {
            widths.iter().all(|&width| (1..=64).contains(&width)) && (1..=64).contains(&y.width)
        };
        // An operand of at most 64 bits, read from where its bits come
        // from. `pieces` may be a part of a signal's, for one word of a
        // wider operand.
        let mut view_of = |pieces: &[Piece]| -> View {
            for piece in pieces.iter().filter(|piece| piece.signal != NONE) {
                if !read.contains(&piece.signal) {
                    read.push(piece.signal);
                }
            }
            match pieces {
                &[Piece { signal, bit, len }] if signal != NONE => {
                    let from = self.slots[signal as usize];
                    if bit == 0 && len == from.width {
                        View::Whole(from)
                    } else {
                        View::Part {
                            from,
                            bit,
                            width: len,
                        }
                    }
                }
                _ => {
                    let mut to_bit = 0;
                    let segments = pieces.iter().map(|piece| {
                        to_bit += piece.len;
                        // Zeros come from the constant, whichever of them
                        // the piece was cut from.
                        let (from, from_bit) = match piece.signal {
                            NONE => (ZERO, 0),
                            signal => (self.slots[signal as usize], piece.bit),
                        };
                        Segment {
                            from,
                            from_bit,
                            to_bit: to_bit - piece.len,
                            len: piece.len,
                        }
                    });
                    View::Pieces(segments.collect())
                }
            }
        };
        let operand = |index: usize| &pieces[inputs[index] as usize][..];

        let unary = |op, view: &mut dyn FnMut(&[Piece]) -> View| {
            let a = slot(0);
            match fits(&[a.width]) {
                true => Node::Narrow {
                    op: NarrowOp::Unary(op),
                    a: view(operand(0)),
                    b: View::Pieces(Vec::new()),
                    a_width: a.width,
                    b_width: 0,
                    a_signed: flag("A_SIGNED"),
                    b_signed: false,
                },
                false => Node::Generic,
            }
        };
        let binary = |op, view: &mut dyn FnMut(&[Piece]) -> View| {
            let (a, b) = (slot(0), slot(1));
            match fits(&[a.width, b.width]) {
                true => Node::Narrow {
                    op: NarrowOp::Binary(op),
                    a: view(operand(0)),
                    b: view(operand(1)),
                    a_width: a.width,
                    b_width: b.width,
                    a_signed: flag("A_SIGNED"),
                    b_signed: flag("B_SIGNED"),
                },
                false => Node::Generic,
            }
        };
        let flop = |mode: FlopMode,
                    control: Option<&str>,
                    value: Option<&str>,
                    enable: bool,
                    view: &mut dyn FnMut(&[Piece]) -> View| {
            let mut next = 1;
            let mut take = || {
                next += 1;
                next - 1
            };
            let control = control.map(|polarity| (slot(take()), flag(polarity)));
            let enable = enable.then(|| (slot(take()), flag("EN_POLARITY")));
            let data = take();
            let data = if (1..=64).contains(&y.width) {
                FlopData::Narrow(view(operand(data)))
            } else {
                FlopData::Wide(slot(data))
            };
            let value = match value.and_then(|name| params.get(name)) {
                Some(Param::Bits(value)) => [value.a_words(), value.b_words()].concat(),
                _ => Vec::new(),
            };
            Node::Flop(Flop {
                clock: slot(0),
                clock_rising: flag("CLK_POLARITY"),
                control,
                enable,
                data,
                mode,
                value,
            })
        };
        let sync = |enable_gates_reset| FlopMode::SyncReset { enable_gates_reset };

        match kind {
            K::Not => unary(Unary::Not, &mut view_of),
            K::Pos => unary(Unary::Pos, &mut view_of),
            K::Neg => unary(Unary::Neg, &mut view_of),
            K::ReduceAnd => unary(Unary::ReduceAnd, &mut view_of),
            K::ReduceOr => unary(Unary::ReduceOr, &mut view_of),
            K::ReduceXor => unary(Unary::ReduceXor, &mut view_of),
            K::ReduceXnor => unary(Unary::ReduceXnor, &mut view_of),
            K::ReduceBool => unary(Unary::ReduceBool, &mut view_of),
            K::LogicNot => unary(Unary::LogicNot, &mut view_of),
            K::And => binary(Binary::And, &mut view_of),
            K::Or => binary(Binary::Or, &mut view_of),
            K::Xor => binary(Binary::Xor, &mut view_of),
            K::Xnor => binary(Binary::Xnor, &mut view_of),
            K::Add => binary(Binary::Add, &mut view_of),
            K::Sub => binary(Binary::Sub, &mut view_of),
            K::Mul => binary(Binary::Mul, &mut view_of),
            K::Lt => binary(Binary::Lt, &mut view_of),
            K::Le => binary(Binary::Le, &mut view_of),
            K::Ge => binary(Binary::Ge, &mut view_of),
            K::Gt => binary(Binary::Gt, &mut view_of),
            K::Eq => binary(Binary::Eq, &mut view_of),
            K::Ne => binary(Binary::Ne, &mut view_of),
            K::Eqx => binary(Binary::Eqx, &mut view_of),
            K::Nex => binary(Binary::Nex, &mut view_of),
            K::LogicAnd => binary(Binary::LogicAnd, &mut view_of),
            K::LogicOr => binary(Binary::LogicOr, &mut view_of),
            K::Shl => binary(Binary::Shl, &mut view_of),
            K::Sshl => binary(Binary::Sshl, &mut view_of),
            K::Shr => binary(Binary::Shr, &mut view_of),
            K::Sshr => binary(Binary::Sshr, &mut view_of),

            K::Buf | K::Concat | K::Join => {
                let mut to_bit = 0;
                let segments = (0..inputs.len()).map(|index| {
                    let from = slot(index);
                    to_bit += from.width;
                    Segment {
                        from,
                        from_bit: 0,
                        to_bit: to_bit - from.width,
                        len: from.width,
                    }
                });
                Node::Copy(segments.filter(|segment| segment.len > 0).collect())
            }
            K::Slice => {
                let from = slot(0);
                let offset = match params.get("OFFSET") {
                    Some(Param::Bits(value)) => {
                        value.to_u64().unwrap_or(u64::MAX).min(u64::from(u32::MAX)) as u32
                    }
                    _ => u32::MAX,
                };
                let len = from.width.saturating_sub(offset).min(y.width);
                Node::Copy(Vec::from_iter((len > 0).then_some(Segment {
                    from,
                    from_bit: offset,
                    to_bit: 0,
                    len,
                })))
            }
            K::Mux if (1..=64).contains(&y.width) => Node::Mux {
                a: view_of(operand(0)),
                b: view_of(operand(1)),
                select: view_of(operand(2)),
            },
            K::Mux => Node::WideMux {
                a: slot(0),
                b: slot(1),
                select: slot(2),
            },
            K::Pmux if (1..=64).contains(&y.width) && (1..=64).contains(&slot(2).width) => {
                // One word of `B` per select bit, each cut from the pieces
                // `B` is made of.
                let whole = &pieces[inputs[1] as usize];
                let choices = (0..slot(2).width).map(|choice| {
                    let (start, end) = (choice * y.width, (choice + 1) * y.width);
                    let mut word = Vec::new();
                    let mut at = 0;
                    for piece in whole {
                        let (from, to) = (at.max(start), (at + piece.len).min(end));
                        if from < to {
                            let bit = if piece.signal == NONE {
                                0
                            } else {
                                piece.bit + (from - at)
                            };
                            push_piece(
                                &mut word,
                                Piece {
                                    signal: piece.signal,
                                    bit,
                                    len: to - from,
                                },
                            );
                        }
                        at += piece.len;
                    }
                    view_of(&word)
                });
                let choices = choices.collect();
                Node::Pmux {
                    a: view_of(operand(0)),
                    choices,
                    select: view_of(operand(2)),
                }
            }
            K::Pmux if (1..=64).contains(&slot(2).width) => Node::WidePmux {
                a: slot(0),
                b: slot(1),
                select: slot(2),
            },

            K::Dff => flop(FlopMode::Plain, None, None, false, &mut view_of),
            K::Dffe => flop(FlopMode::Plain, None, None, true, &mut view_of),
            K::Sdff => flop(
                sync(false),
                Some("SRST_POLARITY"),
                Some("SRST_VALUE"),
                false,
                &mut view_of,
            ),
            K::Sdffe => flop(
                sync(false),
                Some("SRST_POLARITY"),
                Some("SRST_VALUE"),
                true,
                &mut view_of,
            ),
            K::Sdffce => flop(
                sync(true),
                Some("SRST_POLARITY"),
                Some("SRST_VALUE"),
                true,
                &mut view_of,
            ),
            K::Adff => flop(
                FlopMode::AsyncReset,
                Some("ARST_POLARITY"),
                Some("ARST_VALUE"),
                false,
                &mut view_of,
            ),
            K::Adffe => flop(
                FlopMode::AsyncReset,
                Some("ARST_POLARITY"),
                Some("ARST_VALUE"),
                true,
                &mut view_of,
            ),

            K::MemV2 => {
                let ports = |name: &str| match params.get(name) {
                    Some(Param::Bits(value)) => value.to_u64().unwrap_or(u64::MAX),
                    _ => u64::MAX,
                };
                // The clocks of a memory are remembered in one word each.
                if ports("RD_PORTS") > 64 || ports("WR_PORTS") > 64 {
                    return Node::GenericState;
                }
                Node::Memory(self.compile_memory(params, inputs).map(Box::new))
            }
            _ if kind.class() == Class::Flop => Node::GenericState,
            _ => Node::Generic,
        }
    }

    /// The compiled form of a memory, if it is of the common kind.
    fn compile_memory(&self, params: &BTreeMap<String, Param>, inputs: &[u32]) -> Option<Memory> {
        let bits = |name: &str| match params.get(name) {
            Some(Param::Bits(value)) => Some(value),
            _ => None,
        };
        let number = |name: &str| bits(name)?.to_u64();
        // One bit per port, which must all be known.
        let per_port = |name: &str, count: u64| -> Option<u64> {
            let value = bits(name)?;
            let known =
                (0..count as u32).all(|port| port >= value.width() || value.bit(port).is_known());
            let word = value.a_words().first().copied().unwrap_or(0);
            known.then_some(word & mask(count as u32))
        };
        let all_zero = |name: &str| {
            bits(name).is_some_and(|value| value.to_u64() == Some(0) || value.width() == 0)
        };
        let slot = |index: usize| self.slots[inputs[index] as usize];

        let (width, abits) = (number("WIDTH")?, number("ABITS")?);
        let (rd_ports, wr_ports) = (number("RD_PORTS")?, number("WR_PORTS")?);
        let offset = bits("OFFSET")?;
        let offset = {
            let shift = 64 - offset.width().clamp(1, 64);
            ((offset.to_u64()? << shift) as i64) >> shift
        };
        let common = (1..=64).contains(&width)
            && abits <= 32
            && per_port("WR_CLK_ENABLE", wr_ports)? == mask(wr_ports as u32)
            && all_zero("RD_TRANSPARENCY_MASK")
            && all_zero("RD_COLLISION_X_MASK");
        common.then_some(Memory {
            size: u32::try_from(number("SIZE")?).ok()?,
            offset,
            abits: abits as u32,
            width: width as u32,
            rd_ports: rd_ports as u32,
            wr_ports: wr_ports as u32,
            rd_clocked: per_port("RD_CLK_ENABLE", rd_ports)?,
            rd_rising: per_port("RD_CLK_POLARITY", rd_ports)?,
            wr_rising: per_port("WR_CLK_POLARITY", wr_ports)?,
            rd_clk: slot(0),
            rd_en: slot(1),
            rd_arst: slot(2),
            rd_srst: slot(3),
            rd_addr: slot(4),
            wr_clk: slot(5),
            wr_en: slot(6),
            wr_addr: slot(7),
            wr_data: slot(8),
        })
    }

    pub fn time(&self) -> u64 {
        self.time
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// The value of a signal. The output of a slice or join that
    /// elaboration inserted may be out of date; every other signal, and so
    /// every named net and port, is current.
    pub fn peek(&self, signal: SignalId) -> Value {
        self.load(signal.0)
    }

    pub fn peek_word(&self, signal: SignalId) -> (u64, u64) {
        let slot = self.slots[signal.index()];
        assert!(slot.width <= 64, "peek_word on a signal wider than 64 bits");
        match slot.width {
            0 => (0, 0),
            _ => (self.arena[slot.a()], self.arena[slot.b()]),
        }
    }

    pub fn poke_word(&mut self, signal: SignalId, a: u64, b: u64) {
        let slot = self.slots[signal.index()];
        assert!(slot.width <= 64, "poke_word on a signal wider than 64 bits");
        if slot.width == 0 {
            return;
        }
        let (a, b) = (a & mask(slot.width), b & mask(slot.width));
        if (self.arena[slot.a()], self.arena[slot.b()]) != (a, b) {
            self.arena[slot.a()] = a;
            self.arena[slot.b()] = b;
            self.touch(signal.0);
        }
    }

    fn load(&self, signal: u32) -> Value {
        let slot = self.slots[signal as usize];
        let count = slot.words();
        Value::from_planes(
            slot.width,
            self.arena[slot.a()..slot.a() + count].to_vec(),
            self.arena[slot.b()..slot.b() + count].to_vec(),
        )
    }

    /// Writes a signal; true if that changed it.
    fn store(&mut self, signal: u32, value: &Value) -> bool {
        let slot = self.slots[signal as usize];
        let count = slot.words();
        let changed = self.arena[slot.a()..slot.a() + count] != *value.a_words()
            || self.arena[slot.b()..slot.b() + count] != *value.b_words();
        self.arena[slot.a()..slot.a() + count].copy_from_slice(value.a_words());
        self.arena[slot.b()..slot.b() + count].copy_from_slice(value.b_words());
        changed
    }

    pub fn poke(&mut self, signal: SignalId, value: Value) {
        assert_eq!(
            value.width(),
            self.slots[signal.index()].width,
            "poke with a value of the wrong width"
        );
        if self.store(signal.0, &value) {
            self.touch(signal.0);
        }
    }

    /// What a cell remembers, by its place in the netlist.
    pub fn state(&self, cell: usize) -> Option<&State> {
        self.states.get(cell)
    }

    /// Sets a word of a memory: see `Sim::set_memory_word`.
    pub fn set_memory_word(
        &mut self,
        cell: usize,
        index: usize,
        value: Value,
    ) -> Result<(), String> {
        let Some(State::Memory(memory)) = self.states.get_mut(cell) else {
            return Err(format!("cell {cell} is not a memory"));
        };
        crate::engine::set_word(&mut memory.words, index, value, &format!("cell {cell}"))?;
        if !std::mem::replace(&mut self.is_due[cell], true) {
            self.due_state.push(cell as u32);
        }
        Ok(())
    }

    /// Marks as due every cell that a change of this signal can affect.
    fn touch(&mut self, signal: u32) {
        for position in 0..self.readers[signal as usize].len() {
            let reader = self.readers[signal as usize][position] as usize;
            if self.stateful[reader] {
                if !std::mem::replace(&mut self.is_due[reader], true) {
                    self.due_state.push(reader as u32);
                }
            } else {
                self.is_due[reader] = true;
                let group = self.group_of[reader] as usize;
                self.due_groups[group / 64] |= 1 << (group % 64);
            }
        }
        // The flops this signal clocks are looked at together, later.
        let clocks = &self.clocked[signal as usize];
        if (!clocks[0].is_empty() || !clocks[1].is_empty())
            && !std::mem::replace(&mut self.clock_due[signal as usize], true)
        {
            self.due_clocks.push(signal);
        }
    }

    /// The inputs of a cell as values, for its reference kernel. A cell
    /// that reads its operands where they come from does so here too: the
    /// signals it is wired to may not be kept up to date.
    fn input_values(&self, cell: usize) -> Vec<Value> {
        let value = |view: &View, width: u32| {
            let (bits, unknown) = view.read(&self.arena);
            let count = words(width);
            Value::from_planes(width, vec![bits; count], vec![unknown; count])
        };
        let y = self.slots[self.output[cell] as usize].width;
        match &self.nodes[cell] {
            Node::Narrow {
                op: NarrowOp::Unary(_),
                a,
                a_width,
                ..
            } => vec![value(a, *a_width)],
            Node::Narrow {
                a,
                b,
                a_width,
                b_width,
                ..
            } => vec![value(a, *a_width), value(b, *b_width)],
            Node::Mux { a, b, select } => vec![value(a, y), value(b, y), value(select, 1)],
            Node::Pmux { a, choices, select } => {
                let words: Vec<Value> = choices.iter().map(|choice| value(choice, y)).collect();
                vec![
                    value(a, y),
                    Value::concat(&words),
                    value(select, choices.len() as u32),
                ]
            }
            _ => self.inputs[cell]
                .iter()
                .map(|&input| self.load(input))
                .collect(),
        }
    }

    /// A logic cell or latch done by its reference kernel.
    fn generic(&mut self, cell: usize) -> Value {
        self.stats.slow += 1;
        let now = self.input_values(cell);
        let now: Vec<&Value> = now.iter().collect();
        self.kernels[cell].step(&now, &now, &mut self.states[cell])
    }

    /// Evaluates a compiled logic cell wider than a word into the scratch
    /// area. Returns false if it has to go to its reference kernel.
    fn fast(&mut self, cell: usize) -> bool {
        let y = self.slots[self.output[cell] as usize];
        let count = y.words();
        let (arena, scratch) = (&self.arena, &mut self.scratch);
        match &self.nodes[cell] {
            Node::Copy(segments) => {
                scratch[..2 * count].fill(0);
                let (low, high) = scratch.split_at_mut(count);
                for segment in segments {
                    let from = segment.from;
                    blit(
                        &arena[from.a()..],
                        segment.from_bit,
                        low,
                        segment.to_bit,
                        segment.len,
                    );
                    blit(
                        &arena[from.b()..],
                        segment.from_bit,
                        high,
                        segment.to_bit,
                        segment.len,
                    );
                }
            }
            &Node::WideMux { a, b, select } => {
                if arena[select.b()] != 0 {
                    return false;
                }
                let chosen = if arena[select.a()] & 1 == 1 { b } else { a };
                scratch[..2 * count].copy_from_slice(&arena[chosen.a()..chosen.a() + 2 * count]);
            }
            &Node::WidePmux { a, b, select } => {
                if arena[select.b()] != 0 {
                    return false;
                }
                let selected = arena[select.a()];
                match selected.count_ones() {
                    0 => scratch[..2 * count].copy_from_slice(&arena[a.a()..a.a() + 2 * count]),
                    1 => {
                        let at = selected.trailing_zeros() * y.width;
                        scratch[..2 * count].fill(0);
                        let (low, high) = scratch.split_at_mut(count);
                        blit(&arena[b.a()..], at, low, 0, y.width);
                        blit(&arena[b.b()..], at, high, 0, y.width);
                    }
                    // More than one selected: unknown.
                    _ => {
                        let ones = Value::filled(y.width, Bit::X);
                        scratch[..count].copy_from_slice(ones.a_words());
                        scratch[count..2 * count].copy_from_slice(ones.b_words());
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Evaluates one logic cell; marks its readers if its output changed.
    fn evaluate(&mut self, cell: usize) {
        self.is_due[cell] = false;
        let output = self.output[cell];
        let y = self.slots[output as usize];
        let arena = &mut self.arena;

        // A result of at most a word is worked out in two registers:
        // its bits and which of them are unknown. An inner `None` means
        // the reference kernel has to do it, an outer one that the result
        // is wider than a word.
        let word: Option<Option<(u64, u64)>> = match &self.nodes[cell] {
            Node::Dead => return,
            Node::Narrow {
                op,
                a,
                b,
                a_width,
                b_width,
                a_signed,
                b_signed,
            } => {
                let (x, x_unknown) = a.read(arena);
                let (z, z_unknown) = b.read(arena);
                Some((x_unknown | z_unknown == 0).then(|| {
                    let result = narrow(
                        *op,
                        (x, *a_width, *a_signed),
                        (z, *b_width, *b_signed),
                        y.width,
                    );
                    (result & mask(y.width), 0)
                }))
            }
            Node::Copy(segments) if (1..=64).contains(&y.width) => {
                let mut value = (0, 0);
                for segment in segments {
                    let from = segment.from;
                    value.0 |=
                        field(&arena[from.a()..], segment.from_bit, segment.len) << segment.to_bit;
                    value.1 |=
                        field(&arena[from.b()..], segment.from_bit, segment.len) << segment.to_bit;
                }
                Some(Some(value))
            }
            Node::Mux { a, b, select } => {
                let (chosen, unknown) = select.read(arena);
                Some((unknown & 1 == 0).then(|| {
                    if chosen & 1 == 1 {
                        b.read(arena)
                    } else {
                        a.read(arena)
                    }
                }))
            }
            Node::Pmux { a, choices, select } => {
                let (selected, unknown) = select.read(arena);
                Some((unknown == 0).then(|| match selected.count_ones() {
                    0 => a.read(arena),
                    1 => choices[selected.trailing_zeros() as usize].read(arena),
                    // More than one selected: unknown.
                    _ => (mask(y.width), mask(y.width)),
                }))
            }
            _ => None,
        };
        self.stats.evaluations += 1;

        let changed = match word {
            Some(Some((bits, unknown))) => {
                let at = y.a();
                let changed = (arena[at], arena[at + 1]) != (bits, unknown);
                if changed {
                    arena[at] = bits;
                    arena[at + 1] = unknown;
                }
                changed
            }
            None if self.fast(cell) => {
                let (at, len) = (y.a(), 2 * y.words());
                let changed = (0..len).any(|index| self.arena[at + index] != self.scratch[index]);
                if changed {
                    self.arena[at..at + len].copy_from_slice(&self.scratch[..len]);
                }
                changed
            }
            _ => {
                let value = self.generic(cell);
                self.store(output, &value)
            }
        };
        if changed {
            self.touch(output);
        }
    }

    fn round(&mut self, rounds: &mut u32, busy: &[u32]) -> Result<(), SimError> {
        *rounds += 1;
        self.stats.rounds += 1;
        if *rounds <= ROUND_LIMIT {
            return Ok(());
        }
        let name = |&cell: &u32| self.names[cell as usize].clone();
        Err(SimError::Oscillation {
            time: self.time,
            cells: busy.iter().take(5).map(name).collect(),
        })
    }

    /// Evaluates every due logic cell, in dependency order.
    fn logic_pass(&mut self, rounds: &mut u32) -> Result<(), SimError> {
        let mut word = 0;
        while word < self.due_groups.len() {
            let bits = self.due_groups[word];
            if bits == 0 {
                word += 1;
                continue;
            }
            // The lowest due group. Evaluating it can only make later
            // groups due, so the scan never has to go back.
            let bit = bits.trailing_zeros();
            self.due_groups[word] &= !(1 << bit);
            let group = word * 64 + bit as usize;
            if !self.groups[group].1 {
                let cell = self.groups[group].0[0] as usize;
                self.evaluate(cell);
                continue;
            }
            // A loop is evaluated in rounds until it is stable, each round
            // seeing the values from its start.
            loop {
                let batch: Vec<u32> = self.groups[group]
                    .0
                    .iter()
                    .copied()
                    .filter(|&cell| self.is_due[cell as usize])
                    .collect();
                if batch.is_empty() {
                    break;
                }
                self.round(rounds, &batch)?;
                let values: Vec<Value> = batch
                    .iter()
                    .map(|&cell| {
                        self.is_due[cell as usize] = false;
                        self.stats.evaluations += 1;
                        self.generic(cell as usize)
                    })
                    .collect();
                for (&cell, value) in batch.iter().zip(&values) {
                    let output = self.output[cell as usize];
                    if self.store(output, value) {
                        self.touch(output);
                    }
                }
            }
            self.due_groups[word] &= !(1 << bit);
        }
        Ok(())
    }

    /// Evaluates one compiled flop, leaving its new output in the stage.
    fn flop_step(&mut self, cell: usize) {
        let Node::Flop(flop) = &self.nodes[cell] else {
            unreachable!("not a compiled flop")
        };
        self.is_due[cell] = false;
        self.stats.evaluations += 1;
        let q = self.slots[self.output[cell] as usize];
        let count = q.words();
        let arena = &self.arena;
        let bit = |slot: Slot| (arena[slot.a()] & 1, arena[slot.b()] & 1);
        let (clock, clock_unknown) = bit(flop.clock);
        let (control, control_unknown) = flop.control.map_or((0, 0), |(slot, _)| bit(slot));
        let (enable, enable_unknown) = flop.enable.map_or((0, 0), |(slot, _)| bit(slot));
        let [prev_clock, prev_clock_unknown] = self.clock_prev[self.inputs[cell][0] as usize];
        let [_, _, prev_control, prev_control_unknown] = self.flop_prev[cell];
        let unknown = clock_unknown
            | control_unknown
            | enable_unknown
            | prev_clock_unknown
            | prev_control_unknown;
        self.flop_prev[cell] = [0, 0, control, control_unknown];

        if unknown == 0 {
            let active = |level: u64, polarity: bool| (level == 1) == polarity;
            let edge = !active(prev_clock, flop.clock_rising) && active(clock, flop.clock_rising);
            let enabled = flop
                .enable
                .is_none_or(|(_, polarity)| active(enable, polarity));
            let (reset, reset_before) = match flop.control {
                Some((_, polarity)) => (active(control, polarity), active(prev_control, polarity)),
                None => (false, false),
            };
            // What the flop takes, if anything: its reset value or its
            // data.
            let load = match flop.mode {
                FlopMode::Plain => (edge && enabled).then_some(false),
                FlopMode::SyncReset { enable_gates_reset } => {
                    (edge && (enabled || (reset && !enable_gates_reset))).then_some(reset)
                }
                FlopMode::AsyncReset if !(edge || (reset && !reset_before)) => None,
                FlopMode::AsyncReset if reset => Some(true),
                FlopMode::AsyncReset => enabled.then_some(false),
            };
            match load {
                Some(true) => self.stage.extend_from_slice(&flop.value),
                Some(false) => match &flop.data {
                    FlopData::Narrow(view) => {
                        let (bits, unknown) = view.read(arena);
                        self.stage.extend_from_slice(&[bits, unknown]);
                    }
                    FlopData::Wide(data) => {
                        self.stage
                            .extend_from_slice(&arena[data.a()..data.a() + 2 * count]);
                    }
                },
                None => self
                    .stage
                    .extend_from_slice(&arena[q.a()..q.a() + 2 * count]),
            }
            return;
        }

        self.stats.slow += 1;
        // An unknown clock, reset or enable: the reference kernel knows
        // the rules. It needs the previous clock and reset as values.
        let has_control = flop.control.is_some();
        // The data input may not be kept as a signal; read it as the
        // flop does.
        let data = match &flop.data {
            FlopData::Narrow(view) => {
                let (bits, unknown) = view.read(arena);
                Some(Value::from_planes(q.width, vec![bits], vec![unknown]))
            }
            FlopData::Wide(_) => None,
        };
        let mut now = self.input_values(cell);
        if let (Some(data), Some(last)) = (data, now.last_mut()) {
            *last = data;
        }
        let mut before = now.clone();
        let as_bit = |a: u64, b: u64| Value::from_bits([Bit::from_planes(a == 1, b == 1)]);
        before[0] = as_bit(prev_clock, prev_clock_unknown);
        if has_control {
            before[1] = as_bit(prev_control, prev_control_unknown);
        }
        let mut state = State::Q(self.load(self.output[cell]));
        let value = self.kernels[cell].step(
            &before.iter().collect::<Vec<_>>(),
            &now.iter().collect::<Vec<_>>(),
            &mut state,
        );
        self.stage.extend_from_slice(value.a_words());
        self.stage.extend_from_slice(value.b_words());
    }

    /// Evaluates one flop or memory that is due by itself, leaving its
    /// new output in the stage.
    fn evaluate_state(&mut self, cell: usize) {
        if matches!(self.nodes[cell], Node::Flop(_)) {
            return self.flop_step(cell);
        }
        self.is_due[cell] = false;
        self.stats.evaluations += 1;

        if let Node::Memory(compiled) = &self.nodes[cell] {
            let compiled = compiled.as_deref().copied();
            if compiled.is_some_and(|memory| self.memory(cell, memory)) {
                return;
            }
            // The reference kernel, which wants the clocks it last saw.
            // Read enables and synchronous resets do not make a memory
            // due, so it is only here because something it acts on has
            // changed, and it is told to evaluate whatever it thinks.
            self.stats.slow += 1;
            let [rd_a, rd_b, wr_a, wr_b] = self.flop_prev[cell];
            let now = self.input_values(cell);
            let mut before = now.clone();
            let clocks = |a: u64, b: u64, like: &Value| {
                let count = words(like.width());
                Value::from_planes(like.width(), vec![a; count], vec![b; count])
            };
            before[0] = clocks(rd_a, rd_b, &now[0]);
            before[5] = clocks(wr_a, wr_b, &now[5]);
            let shown = self.load(self.output[cell]);
            if let State::Memory(memory) = &mut self.states[cell] {
                memory.rd_data = shown;
                memory.fresh = true;
            }
            let value = self.kernels[cell].step(
                &before.iter().collect::<Vec<_>>(),
                &now.iter().collect::<Vec<_>>(),
                &mut self.states[cell],
            );
            let plane = |value: &Value, b: bool| {
                let words = if b { value.b_words() } else { value.a_words() };
                words.first().copied().unwrap_or(0)
            };
            self.flop_prev[cell] = [
                plane(&now[0], false),
                plane(&now[0], true),
                plane(&now[5], false),
                plane(&now[5], true),
            ];
            self.stage.extend_from_slice(value.a_words());
            self.stage.extend_from_slice(value.b_words());
            return;
        }

        self.stats.slow += 1;
        let now = self.input_values(cell);
        let value = self.kernels[cell].step(
            &self.prev[cell].iter().collect::<Vec<_>>(),
            &now.iter().collect::<Vec<_>>(),
            &mut self.states[cell],
        );
        self.prev[cell] = now;
        self.stage.extend_from_slice(value.a_words());
        self.stage.extend_from_slice(value.b_words());
    }

    /// One step of a compiled memory, leaving its read data in the stage.
    /// Returns false, having done nothing, if the reference kernel is
    /// needed: at power-up, or with anything unknown on a control.
    fn memory(&mut self, cell: usize, m: Memory) -> bool {
        let State::Memory(state) = &mut self.states[cell] else {
            return false;
        };
        let (arena, scratch) = (&self.arena, &mut self.scratch);
        let known = |slot: Slot| {
            arena[slot.b()..slot.b() + slot.words()]
                .iter()
                .all(|&word| word == 0)
        };
        let zero = |slot: Slot| {
            arena[slot.a()..slot.a() + slot.words()]
                .iter()
                .all(|&word| word == 0)
        };
        let [last_rd, last_rd_unknown, last_wr, last_wr_unknown] = self.flop_prev[cell];
        let controls = [
            m.rd_clk, m.rd_en, m.rd_arst, m.rd_srst, m.rd_addr, m.wr_clk, m.wr_en, m.wr_addr,
        ];
        let simple = !state.fresh
            && last_rd_unknown | last_wr_unknown == 0
            && controls.iter().all(|&slot| known(slot))
            && zero(m.rd_arst)
            && zero(m.rd_srst);
        if !simple {
            return false;
        }

        let first = |slot: Slot| if slot.width == 0 { 0 } else { arena[slot.a()] };
        let (rd_clk, wr_clk, rd_en) = (first(m.rd_clk), first(m.wr_clk), first(m.rd_en));
        // Ports whose clock has just made its active edge.
        let edges =
            |last: u64, now: u64, rising: u64| (!last & now & rising) | (last & !now & !rising);
        let rd_edge = edges(last_rd, rd_clk, m.rd_rising);
        let wr_edge = edges(last_wr, wr_clk, m.wr_rising);
        let index = |addresses: Slot, port: u32| -> Option<usize> {
            let address = field(&arena[addresses.a()..], port * m.abits, m.abits) as i64 - m.offset;
            (0..i64::from(m.size))
                .contains(&address)
                .then_some(address as usize)
        };

        let q = self.slots[self.output[cell] as usize];
        let count = q.words();
        scratch[..2 * count].copy_from_slice(&arena[q.a()..q.a() + 2 * count]);
        let mut read = |words: &[Value], port: u32| {
            let (bits, unknown) = match index(m.rd_addr, port) {
                Some(at) => (words[at].a_words()[0], words[at].b_words()[0]),
                None => (mask(m.width), mask(m.width)),
            };
            let (low, high) = scratch.split_at_mut(count);
            blit(&[bits], 0, low, port * m.width, m.width);
            blit(&[unknown], 0, high, port * m.width, m.width);
        };

        // Clocked reads see the contents from before this step's writes.
        for port in 0..m.rd_ports {
            if (m.rd_clocked & rd_en & rd_edge) >> port & 1 == 1 {
                read(&state.words, port);
            }
        }
        for port in (0..m.wr_ports).filter(|port| wr_edge >> port & 1 == 1) {
            let enable = field(&arena[m.wr_en.a()..], port * m.width, m.width);
            let Some(at) = index(m.wr_addr, port).filter(|_| enable != 0) else {
                continue;
            };
            let data = |plane: usize| field(&arena[plane..], port * m.width, m.width);
            let old = &state.words[at];
            let bits = (old.a_words()[0] & !enable) | (data(m.wr_data.a()) & enable);
            let unknown = (old.b_words()[0] & !enable) | (data(m.wr_data.b()) & enable);
            state.words[at] = Value::from_planes(m.width, vec![bits], vec![unknown]);
        }
        // Reads with no clock see this step's writes.
        for port in 0..m.rd_ports {
            if m.rd_clocked >> port & 1 == 0 {
                read(&state.words, port);
            }
        }
        self.stage.extend_from_slice(&scratch[..2 * count]);
        self.flop_prev[cell] = [rd_clk, 0, wr_clk, 0];
        true
    }

    /// Evaluates until nothing more changes at the current time.
    pub fn settle(&mut self) -> Result<(), SimError> {
        let mut rounds = 0;
        let mut clocks = Vec::new();
        let mut alone = Vec::new();
        loop {
            self.round(&mut rounds, &[])?;
            self.logic_pass(&mut rounds)?;
            if self.due_state.is_empty() && self.due_clocks.is_empty() {
                return Ok(());
            }
            // Every due flop and memory sees the same settled values; their
            // outputs change together afterwards.
            std::mem::swap(&mut clocks, &mut self.due_clocks);
            std::mem::swap(&mut alone, &mut self.due_state);
            self.stage.clear();
            self.batch.clear();

            // The flops of each clock that has changed. A flop that is
            // also due by itself is left for the next loop.
            for &signal in &clocks {
                self.clock_due[signal as usize] = false;
                let slot = self.slots[signal as usize];
                let (level, unknown) = (self.arena[slot.a()] & 1, self.arena[slot.b()] & 1);
                let [before, before_unknown] = self.clock_prev[signal as usize];
                // With both levels known, only the flops for this edge
                // can act. Otherwise every flop has to look.
                let edges: &[usize] = match (unknown | before_unknown, before == level) {
                    (0, true) => &[],
                    (0, false) => &[level as usize],
                    _ => &[0, 1],
                };
                for &edge in edges {
                    for position in 0..self.clocked[signal as usize][edge].len() {
                        let flop = self.clocked[signal as usize][edge][position];
                        if !self.is_due[flop as usize] {
                            self.flop_step(flop as usize);
                            self.batch.push(flop);
                        }
                    }
                }
            }
            for &cell in &alone {
                self.evaluate_state(cell as usize);
                self.batch.push(cell);
            }
            // Now every one of those clocks has been seen at its new level,
            // and so has the clock of any flop that looked by itself.
            let seen = |sim: &mut FastSim, signal: u32| {
                let slot = sim.slots[signal as usize];
                sim.clock_prev[signal as usize] =
                    [sim.arena[slot.a()] & 1, sim.arena[slot.b()] & 1];
            };
            for &signal in &clocks {
                seen(self, signal);
            }
            for &cell in &alone {
                if matches!(self.nodes[cell as usize], Node::Flop(_)) {
                    seen(self, self.inputs[cell as usize][0]);
                }
            }
            clocks.clear();
            alone.clear();

            let batch = std::mem::take(&mut self.batch);
            self.round(&mut rounds, &batch)?;
            let mut at = 0;
            for &cell in &batch {
                let output = self.output[cell as usize];
                let q = self.slots[output as usize];
                let len = 2 * q.words();
                let start = q.a();
                if (0..len).any(|index| self.arena[start + index] != self.stage[at + index]) {
                    self.arena[start..start + len].copy_from_slice(&self.stage[at..at + len]);
                    self.touch(output);
                }
                at += len;
            }
            self.batch = batch;
        }
    }

    pub fn advance(&mut self, time: u64) -> Result<(), SimError> {
        assert!(time >= self.time, "time cannot go backwards");
        self.settle()?;
        self.time = time;
        Ok(())
    }

    pub fn is_quiet(&self) -> bool {
        self.due_state.is_empty()
            && self.due_clocks.is_empty()
            && self.due_groups.iter().all(|&bits| bits == 0)
    }

    pub fn snapshot(&self) -> FastSnapshot {
        FastSnapshot {
            time: self.time,
            arena: self.arena.clone(),
            states: self.states.clone(),
            prev: self.prev.clone(),
            flop_prev: self.flop_prev.clone(),
            is_due: self.is_due.clone(),
            due_groups: self.due_groups.clone(),
            due_state: self.due_state.clone(),
            clock_prev: self.clock_prev.clone(),
            due_clocks: self.due_clocks.clone(),
            clock_due: self.clock_due.clone(),
        }
    }

    pub fn restore(&mut self, snapshot: &FastSnapshot) -> Result<(), SimError> {
        let same_design = snapshot.arena.len() == self.arena.len()
            && snapshot.states.len() == self.states.len()
            && snapshot.due_groups.len() == self.due_groups.len();
        if !same_design {
            return Err(SimError::Unsupported(
                "the snapshot was taken from a different design",
            ));
        }
        self.time = snapshot.time;
        self.arena.clone_from(&snapshot.arena);
        self.states.clone_from(&snapshot.states);
        self.prev.clone_from(&snapshot.prev);
        self.flop_prev.clone_from(&snapshot.flop_prev);
        self.is_due.clone_from(&snapshot.is_due);
        self.due_groups.clone_from(&snapshot.due_groups);
        self.due_state.clone_from(&snapshot.due_state);
        self.clock_prev.clone_from(&snapshot.clock_prev);
        self.due_clocks.clone_from(&snapshot.due_clocks);
        self.clock_due.clone_from(&snapshot.clock_due);
        Ok(())
    }
}
