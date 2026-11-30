//! Blocks of statements made into cells, as Yosys's `proc` and `opt_dff`
//! make them: each statement run on values that are cells' outputs, an
//! `if` or a `case` a choice between what each branch leaves, a loop run
//! through; a block on edges made flops (an `if` on the other edge first,
//! a reset that does not wait for the clock), one on levels driving its
//! nets, or latches where a path leaves a value as it was. Then, for the
//! whole module, a flop's choices that keep its value made its enable, and
//! a choice of a constant its synchronous reset.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use creda_core::ir::{BitRef, Param};
use creda_core::ops;
use creda_core::value::{Bit, Value};
use creda_verilog::Span;
use creda_verilog::ast::{self, DeclKind, Event, Expr, ExprKind, ItemKind, Stmt, StmtKind, Timing};

use super::{Ctx, Entry, Flow, Made, Signal, unparen};
use crate::cells::{Builder, CellView, Sig, Storage, constant, fit, value_of};

/// A variable's key: the first wire of its bits.
pub(super) fn key(signal: &Signal) -> u32 {
    match signal.bits[0] {
        BitRef::Wire(wire) => wire,
        BitRef::Const(_) => u32::MAX,
    }
}

/// The values of variables as a block has left them so far.
#[derive(Clone, Default)]
pub(super) struct Values {
    /// As blocking assignments leave them: what a read sees.
    now: HashMap<u32, Sig>,
    /// As nonblocking assignments leave them: a variable's own bits where
    /// none has given it a value.
    next: HashMap<u32, Sig>,
}

/// A block of statements being run.
#[derive(Default)]
pub(super) struct Block {
    values: Values,
    /// Every variable it has given a value to, its own or a function's.
    signals: HashMap<u32, Signal>,
    /// The block's own, in the order first given a value.
    order: Vec<u32>,
    /// Those of functions and tasks being run.
    locals: HashSet<u32>,
    /// Functions and tasks running.
    depth: usize,
    /// In an `initial`: what prints is left out.
    initial: bool,
    /// What a variable is where the block has not given it a value: its
    /// own bits, but for those it makes for itself.
    defaults: HashMap<u32, Sig>,
    /// The clock the block is on, if it is.
    clock: Option<(BitRef, bool)>,
    /// Its writes to memories: the memory, and the keys of each one's
    /// enable, address and data.
    writes: Vec<(usize, u32, u32, u32)>,
}

/// A flop being made: its controls, and its data.
#[derive(Clone, Debug)]
pub(super) struct Flop {
    clock: (BitRef, bool),
    arst: Option<(BitRef, bool, Value)>,
    aload: Option<(BitRef, bool, Sig)>,
    srst: Option<(BitRef, bool, Value)>,
    /// The enable must be on for the synchronous reset to happen.
    ce_over_srst: bool,
    enable: Option<(BitRef, bool)>,
    d: Sig,
    q: Sig,
}

impl Flop {
    fn new(clock: (BitRef, bool), d: Sig, q: Sig) -> Self {
        Flop {
            clock,
            arst: None,
            aload: None,
            srst: None,
            ce_over_srst: false,
            enable: None,
            d,
            q,
        }
    }

    /// The bits at `positions`, with the same controls.
    fn part(&self, positions: &[usize]) -> Flop {
        let mut part = self.clone();
        part.d = positions.iter().map(|&at| self.d[at]).collect();
        part.q = positions.iter().map(|&at| self.q[at]).collect();
        part.arst = self.arst.as_ref().map(|(bit, active, value)| {
            (
                *bit,
                *active,
                Value::from_bits(
                    positions
                        .iter()
                        .map(|&at| value.bit(at as u32))
                        .collect::<Vec<Bit>>(),
                ),
            )
        });
        part.srst = self.srst.as_ref().map(|(bit, active, value)| {
            (
                *bit,
                *active,
                Value::from_bits(
                    positions
                        .iter()
                        .map(|&at| value.bit(at as u32))
                        .collect::<Vec<Bit>>(),
                ),
            )
        });
        part.aload = self
            .aload
            .as_ref()
            .map(|(bit, active, ad)| (*bit, *active, positions.iter().map(|&at| ad[at]).collect()));
        part
    }
}

/// Where a value goes: bits of a variable, at a known place or at one
/// worked out by cells, or nowhere (past the end).
enum Target {
    At {
        signal: Signal,
        low: usize,
        width: usize,
    },
    Moving {
        signal: Signal,
        low: Sig,
        width: usize,
    },
    Nowhere(usize),
    /// Bits of a word of a memory made registers, at an address not
    /// known: the word whose address it is.
    Words {
        words: Vec<Signal>,
        offset: i64,
        address: Sig,
        low: usize,
        width: usize,
    },
    /// Bits of a word of a memory, at an address.
    Memory {
        memory: usize,
        address: Sig,
        low: usize,
        width: usize,
    },
}

impl Target {
    fn width(&self) -> usize {
        match self {
            Target::At { width, .. }
            | Target::Moving { width, .. }
            | Target::Memory { width, .. }
            | Target::Words { width, .. }
            | Target::Nowhere(width) => *width,
        }
    }
}

/// Conditions under which a flop keeps its value: each select, 0 or 1.
type Pattern = BTreeMap<BitRef, bool>;

/// The selects, each at the level it is on, that reset a flop's bit.
type Resets = BTreeSet<(BitRef, bool)>;

/// A `case` item: its select, its values as patterns if all are
/// constants, its statement.
type Arm<'a> = (BitRef, Option<Vec<Pattern64>>, Option<&'a Stmt>);

/// A value a `case` item stands for, as bits that must match, if a
/// constant that fits in 64 bits.
#[derive(Clone, Copy)]
struct Pattern64 {
    value: u64,
    care: u64,
}

const ONE: BitRef = BitRef::Const(Bit::One);
const ZERO: BitRef = BitRef::Const(Bit::Zero);
const X: BitRef = BitRef::Const(Bit::X);

/// What a variable is when the block is done: what nonblocking assignments
/// left, or else what blocking ones did.
fn settled(values: &Values, key: u32, q: &Sig) -> Sig {
    let now = values.now.get(&key).cloned().unwrap_or_else(|| q.clone());
    match values.next.get(&key) {
        None => now,
        Some(next) => next
            .iter()
            .zip(&now)
            .zip(q)
            .map(|((next, now), own)| if next == own { *now } else { *next })
            .collect(),
    }
}

impl Ctx<'_, '_> {
    fn running(&mut self) -> &mut Block {
        self.block.as_mut().expect("in a block")
    }

    /// What reading `signal` gives: in a block, its value so far.
    pub(super) fn read(&self, signal: &Signal) -> Sig {
        if let Some(block) = &self.block
            && let Some(now) = block.values.now.get(&key(signal))
        {
            return now.clone();
        }
        signal.bits.clone()
    }

    /// One bit of an expression: an edge's signal, a control.
    fn bit_of(&mut self, expr: &Expr) -> Made<BitRef> {
        let (width, signed) = self.shape(expr)?;
        Ok(self.make(expr, width, signed)?[0])
    }

    /// `initial`, `always` and the like.
    pub(super) fn process(&mut self, keyword: &str, stmt: &Stmt, span: Span) -> Made<()> {
        match keyword {
            "initial" => return self.initial(stmt),
            "final" => return Ok(()),
            _ => {}
        }
        let (event, body) = match &stmt.kind {
            StmtKind::Timed {
                timing: Timing::Event(event),
                stmt,
            } => (Some(event), stmt.as_deref()),
            _ if matches!(keyword, "always_comb" | "always_latch") => (None, Some(stmt)),
            StmtKind::Timed { .. } => {
                return self.fail(
                    span,
                    format!("`{keyword}` that waits a time is for a testbench, not a design"),
                );
            }
            _ => {
                return self.fail(
                    span,
                    format!("`{keyword}` with no `@` waits on nothing: that is for a testbench"),
                );
            }
        };
        let Some(body) = body else { return Ok(()) };
        let mut edges = Vec::new();
        let mut levels = 0;
        if let Some(Event::List(items)) = event {
            for item in items {
                match item.edge.as_deref() {
                    Some("posedge") => edges.push((true, &item.expr)),
                    Some("negedge") => edges.push((false, &item.expr)),
                    Some(other) => {
                        return self.fail(
                            item.expr.span,
                            format!("`{other}` is not taken: `posedge` or `negedge`"),
                        );
                    }
                    None => levels += 1,
                }
            }
        }
        if edges.is_empty() {
            return self.combinational(body);
        }
        if levels > 0 {
            return self.fail(span, "a block waits on edges and on levels at once");
        }
        let mut clocks = Vec::new();
        for (rising, expr) in &edges {
            clocks.push((self.bit_of(expr)?, *rising));
        }
        if clocks.len() == 1 {
            return self.clocked(clocks[0], None, body);
        }
        // A reset that does not wait for the clock: an `if` on one of the
        // edges, first in the block.
        let top = only(body);
        let StmtKind::If {
            cond,
            then,
            otherwise,
            ..
        } = &top.kind
        else {
            return self.fail(
                span,
                "a block on more than one edge begins with an `if` on all but the clock",
            );
        };
        let Some((control, active)) = self.control(cond)? else {
            return self.fail(
                cond.span,
                "a block on more than one edge begins with an `if` on one of them",
            );
        };
        let Some(at) = clocks
            .iter()
            .position(|(bit, rising)| *bit == control && *rising == active)
        else {
            return self.fail(
                cond.span,
                "this `if` is not on one of the block's edges, at the level the edge goes to",
            );
        };
        if clocks.len() > 2 {
            return self.fail(
                span,
                "more than one control that does not wait for the clock is not taken",
            );
        }
        let clock = clocks[1 - at];
        let reset = Reset {
            bit: control,
            active,
            cond,
            then: then.as_deref(),
            otherwise: otherwise.as_ref().and_then(|other| other.as_deref()),
        };
        self.clocked(clock, Some(reset), body)
    }

    /// An `if`'s condition as a control: one bit, and the level it is on.
    fn control(&mut self, cond: &Expr) -> Made<Option<(BitRef, bool)>> {
        let cond = unparen(cond);
        Ok(match &cond.kind {
            ExprKind::Name(_) => Some((self.bit_of(cond)?, true)),
            ExprKind::Unary(op, inner) if op == "!" || op == "~" => match &unparen(inner).kind {
                ExprKind::Name(_) => Some((self.bit_of(inner)?, false)),
                _ => None,
            },
            ExprKind::Binary(left, op, right)
                if matches!(op.as_str(), "==" | "===" | "!=" | "!==") =>
            {
                let (ExprKind::Name(_), ExprKind::Number(text)) =
                    (&unparen(left).kind, &unparen(right).kind)
                else {
                    return Ok(None);
                };
                let level = match ops::number(text).and_then(|(value, _)| value.to_u64()) {
                    Some(0) => false,
                    Some(1) => true,
                    _ => return Ok(None),
                };
                Some((self.bit_of(left)?, level == op.starts_with('=')))
            }
            _ => None,
        })
    }

    fn start(&mut self, initial: bool) {
        self.block = Some(Block {
            initial,
            ..Block::default()
        });
    }

    fn values(&mut self) -> Values {
        self.running().values.clone()
    }

    fn set_values(&mut self, values: Values) {
        self.running().values = values;
    }

    /// A block on an edge: flops.
    fn clocked(&mut self, clock: (BitRef, bool), reset: Option<Reset>, body: &Stmt) -> Made<()> {
        self.start(false);
        self.running().clock = Some(clock);
        let Some(reset) = reset else {
            self.perform(body)?;
            let block = self.block.take().unwrap();
            self.memory_ports(&block);
            for key in &block.order {
                let q = block.signals[key].bits.clone();
                let d = settled(&block.values, *key, &q);
                let given: Vec<usize> = (0..q.len()).filter(|&at| d[at] != q[at]).collect();
                if !given.is_empty() {
                    self.flops.push(Flop::new(clock, d, q).part(&given));
                }
            }
            return Ok(());
        };
        let held = self.condition(reset.cond)?;
        if let Some(then) = reset.then {
            self.perform(then)?;
        }
        if !self.running().writes.is_empty() {
            return self.fail(
                reset.cond.span,
                "a memory written by a reset that does not wait for the clock is not taken",
            );
        }
        let resets = self.values();
        self.set_values(Values::default());
        if let Some(otherwise) = reset.otherwise {
            self.perform(otherwise)?;
        }
        let block = self.block.take().unwrap();
        self.memory_ports(&block);
        for key in &block.order {
            let q = block.signals[key].bits.clone();
            let r = settled(&resets, *key, &q);
            let d = settled(&block.values, *key, &q);
            let (mut plain, mut constant_, mut loaded) = (Vec::new(), Vec::new(), Vec::new());
            for at in 0..q.len() {
                if r[at] == q[at] {
                    if d[at] != q[at] {
                        plain.push(at);
                    }
                } else if matches!(r[at], ONE | ZERO) {
                    constant_.push(at);
                } else {
                    loaded.push(at);
                }
            }
            // Not given a value by the reset: kept while it is on.
            if !plain.is_empty() {
                let mut flop = Flop::new(clock, d.clone(), q.clone()).part(&plain);
                let kept: Sig = plain.iter().map(|&at| q[at]).collect();
                flop.d = self.b.mux(flop.d.clone(), kept, held.clone());
                self.flops.push(flop);
            }
            if !constant_.is_empty() {
                let mut flop = Flop::new(clock, d.clone(), q.clone());
                let value = Value::from_bits(
                    r.iter()
                        .map(|bit| if *bit == ONE { Bit::One } else { Bit::Zero })
                        .collect::<Vec<Bit>>(),
                );
                flop.arst = Some((reset.bit, reset.active, value));
                self.flops.push(flop.part(&constant_));
            }
            if !loaded.is_empty() {
                let mut flop = Flop::new(clock, d.clone(), q.clone());
                flop.aload = Some((reset.bit, reset.active, r.clone()));
                self.flops.push(flop.part(&loaded));
            }
        }
        Ok(())
    }

    /// A block on levels: what it gives each variable drives it, or a
    /// latch keeps it where a path leaves it as it was.
    fn combinational(&mut self, body: &Stmt) -> Made<()> {
        self.start(false);
        self.perform(body)?;
        let block = self.block.take().unwrap();
        for key in &block.order {
            let q = block.signals[key].bits.clone();
            let d = settled(&block.values, *key, &q);
            let given: Vec<usize> = (0..q.len()).filter(|&at| d[at] != q[at]).collect();
            if given.is_empty() {
                continue;
            }
            let d: Sig = given.iter().map(|&at| d[at]).collect();
            let q: Sig = given.iter().map(|&at| q[at]).collect();
            if let Some((value, enable)) = self.tristate_of(&d) {
                self.b.tribuf(value, enable, q);
                continue;
            }
            let mut memo = HashMap::new();
            let holds: Vec<BitRef> = d
                .iter()
                .zip(&q)
                .map(|(bit, own)| self.hold(*bit, *own, &mut memo))
                .collect();
            let mut groups: Vec<(BitRef, Vec<usize>)> = Vec::new();
            for (at, hold) in holds.iter().enumerate() {
                match groups.iter_mut().find(|(each, _)| each == hold) {
                    Some((_, positions)) => positions.push(at),
                    None => groups.push((*hold, vec![at])),
                }
            }
            for (hold, positions) in groups {
                let d_part: Sig = positions.iter().map(|&at| d[at]).collect();
                let q_part: Sig = positions.iter().map(|&at| q[at]).collect();
                if hold == ZERO {
                    self.b.drive(d_part, q_part);
                    continue;
                }
                let data: Sig = self
                    .strip(&d_part, &q_part)
                    .into_iter()
                    .map(|bit| bit.unwrap_or(X))
                    .collect();
                let (enable, polarity) = match self.b.negated(hold) {
                    Some(inner) => (inner, true),
                    None => (hold, false),
                };
                self.b.storage(Storage {
                    kind: "$dlatch",
                    params: vec![(
                        "EN_POLARITY",
                        Param::Bits(Value::from_u64(1, u64::from(polarity))),
                    )],
                    inputs: vec![("EN", vec![enable]), ("D", data)],
                    q: q_part,
                });
            }
        }
        Ok(())
    }

    /// `en ? a : 'bz` as the value of a block: Yosys's `tribuf` makes it
    /// a tristate buffer.
    fn tristate_of(&mut self, d: &Sig) -> Option<(Sig, Sig)> {
        let (cell, first) = self.b.driver(d[0])?;
        if cell.kind != "$mux" || first.port != "Y" {
            return None;
        }
        let cell = cell.clone();
        let offsets: Vec<usize> = d
            .iter()
            .map(|bit| match self.b.driver(*bit) {
                Some((other, driver)) if other.name == cell.name => Some(driver.offset),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let a: Sig = offsets
            .iter()
            .map(|&k| Builder::input(&cell, "A", k))
            .collect();
        let b: Sig = offsets
            .iter()
            .map(|&k| Builder::input(&cell, "B", k))
            .collect();
        let s = Builder::port(&cell, "S");
        let z = |sig: &Sig| sig.iter().all(|bit| *bit == BitRef::Const(Bit::Z));
        if z(&a) {
            Some((b, s))
        } else if z(&b) {
            let enable = self.b.unary("$not", s, false, 1);
            Some((a, enable))
        } else {
            None
        }
    }

    /// When `bit`, a variable's value as a block leaves it, is the
    /// variable's own value `own`: as one bit, 0 where it never is.
    fn hold(&mut self, bit: BitRef, own: BitRef, memo: &mut HashMap<BitRef, BitRef>) -> BitRef {
        if bit == own {
            return ONE;
        }
        if let Some(done) = memo.get(&bit) {
            return *done;
        }
        let found = self
            .b
            .driver(bit)
            .map(|(cell, driver)| (cell.clone(), driver.offset));
        // As `proc_dlatch` has it: a sum of products, the default's under
        // no select, each case's under its own.
        let hold = match found {
            Some((cell, k)) if cell.kind == "$mux" => {
                let a = self.hold(Builder::input(&cell, "A", k), own, memo);
                let b = self.hold(Builder::input(&cell, "B", k), own, memo);
                let s = Builder::port(&cell, "S")[0];
                let not_s = self.not1(s);
                let left = self.and1(not_s, a);
                let right = self.and1(s, b);
                self.or1(left, right)
            }
            Some((cell, k)) if cell.kind == "$pmux" => {
                let width = Builder::port(&cell, "A").len();
                let a = self.hold(Builder::input(&cell, "A", k), own, memo);
                let s = Builder::port(&cell, "S");
                let mut none = a;
                for select in s.iter().rev() {
                    let not_s = self.not1(*select);
                    none = self.and1(not_s, none);
                }
                let mut any = none;
                for (j, select) in s.iter().enumerate().rev() {
                    let b = self.hold(Builder::input(&cell, "B", j * width + k), own, memo);
                    let term = self.and1(*select, b);
                    any = self.or1(any, term);
                }
                any
            }
            _ => ZERO,
        };
        memo.insert(bit, hold);
        hold
    }

    fn not1(&mut self, a: BitRef) -> BitRef {
        self.b.unary("$not", vec![a], false, 1)[0]
    }

    /// `a & b` of a bit each: by a 0 or a 1, no cell.
    fn and1(&mut self, a: BitRef, b: BitRef) -> BitRef {
        match (a, b) {
            (ZERO, _) | (_, ZERO) => ZERO,
            (ONE, other) | (other, ONE) => other,
            _ => self.b.binary("$and", vec![a], vec![b], (false, false), 1)[0],
        }
    }

    fn or1(&mut self, a: BitRef, b: BitRef) -> BitRef {
        match (a, b) {
            (ONE, _) | (_, ONE) => ONE,
            (ZERO, other) | (other, ZERO) => other,
            _ => self.b.binary("$or", vec![a], vec![b], (false, false), 1)[0],
        }
    }

    /// A latch's data: its value with the paths that keep it as it was cut
    /// away (`None` where every path does).
    fn strip(&mut self, sig: &[BitRef], own: &[BitRef]) -> Vec<Option<BitRef>> {
        let mut out: Vec<Option<BitRef>> = vec![None; sig.len()];
        let mut groups: Vec<(CellView, Vec<(usize, usize)>)> = Vec::new();
        for (at, bit) in sig.iter().enumerate() {
            if *bit == own[at] {
                continue;
            }
            match self.b.driver(*bit) {
                Some((cell, driver))
                    if matches!(cell.kind.as_str(), "$mux" | "$pmux") && driver.port == "Y" =>
                {
                    let name = cell.name.clone();
                    match groups.iter_mut().find(|(each, _)| each.name == name) {
                        Some((_, positions)) => positions.push((at, driver.offset)),
                        None => groups.push((CellView::of(cell), vec![(at, driver.offset)])),
                    }
                }
                _ => out[at] = Some(*bit),
            }
        }
        for (cell, positions) in groups {
            let owns: Vec<BitRef> = positions.iter().map(|(at, _)| own[*at]).collect();
            let mut arms: Vec<(Option<BitRef>, Vec<Option<BitRef>>)> = Vec::new();
            let a: Sig = positions.iter().map(|(_, k)| cell.a[*k]).collect();
            arms.push((None, self.strip(&a, &owns)));
            for (j, select) in cell.s.iter().enumerate() {
                let b: Sig = positions
                    .iter()
                    .map(|(_, k)| cell.b[j * cell.width + *k])
                    .collect();
                arms.push((Some(*select), self.strip(&b, &owns)));
            }
            // Positions by which arms still have a value.
            let mut by_present: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
            for index in 0..positions.len() {
                let present: Vec<usize> = (0..arms.len())
                    .filter(|&arm| arms[arm].1[index].is_some())
                    .collect();
                match by_present.iter_mut().find(|(each, _)| *each == present) {
                    Some((_, indices)) => indices.push(index),
                    None => by_present.push((present, vec![index])),
                }
            }
            for (present, indices) in by_present {
                if present.is_empty() {
                    continue;
                }
                let value = |arm: usize| -> Sig {
                    indices
                        .iter()
                        .map(|&index| arms[arm].1[index].unwrap())
                        .collect()
                };
                let result = if cell.kind == "$mux" {
                    match present.as_slice() {
                        [only] => value(*only),
                        _ => self.b.mux(value(0), value(1), cell.s.clone()),
                    }
                } else {
                    // The default kept, or else the first case is it.
                    let (default, rest) = if present[0] == 0 {
                        (0, &present[1..])
                    } else {
                        (*present.last().unwrap(), &present[..present.len() - 1])
                    };
                    let rest: Vec<(BitRef, Sig)> = rest
                        .iter()
                        .map(|&arm| (arms[arm].0.unwrap(), value(arm)))
                        .collect();
                    self.b.pmux(value(default), rest)
                };
                for (index, bit) in indices.iter().zip(result) {
                    out[positions[*index].0] = Some(bit);
                }
            }
        }
        out
    }

    /// `initial`: the values it gives variables, their values at power-up.
    fn initial(&mut self, stmt: &Stmt) -> Made<()> {
        self.start(true);
        self.perform(stmt)?;
        let block = self.block.take().unwrap();
        for key in &block.order {
            let signal = &block.signals[key];
            let d = settled(&block.values, *key, &signal.bits);
            let mut bits = Vec::new();
            for (at, bit) in d.iter().enumerate() {
                match bit {
                    BitRef::Const(value) => bits.push(*value),
                    _ if *bit == signal.bits[at] => bits.push(Bit::X),
                    _ => return self.fail(stmt.span, "an `initial` gives a value that is not a constant: only constants are kept as values at power-up"),
                }
            }
            self.set_init(&signal.bits, &Value::from_bits(bits));
        }
        Ok(())
    }

    /// Power-up values of bits, the known ones.
    pub(super) fn set_init(&mut self, bits: &[BitRef], value: &Value) {
        for net in self.b.module.nets.iter_mut().filter(|net| net.public) {
            for (at, bit) in bits.iter().enumerate() {
                if !value.bit(at as u32).is_known() {
                    continue;
                }
                if let Some(place) = net.bits.iter().position(|each| each == bit) {
                    let width = net.bits.len() as u32;
                    let mut init = net
                        .init
                        .clone()
                        .unwrap_or_else(|| Value::filled(width, Bit::X));
                    init.set_bit(place as u32, value.bit(at as u32));
                    net.init = Some(init);
                }
            }
        }
    }

    // ---- statements ----

    fn perform_maybe(&mut self, stmt: Option<&Stmt>) -> Made<Flow> {
        match stmt {
            Some(stmt) => self.perform(stmt),
            None => Ok(Flow::Next),
        }
    }

    /// A statement run, its values left in the block.
    fn perform(&mut self, stmt: &Stmt) -> Made<Flow> {
        self.steps += 1;
        if self.steps > 50_000_000 {
            return self.fail(stmt.span, "a block whose loops do not end");
        }
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Block {
                decls,
                stmts,
                label,
                ..
            } => {
                self.scopes.push(HashMap::new());
                let result = self.block_body(decls, stmts, label.as_deref());
                self.scopes.pop();
                result
            }
            StmtKind::Assign { lhs, op, rhs, .. } => {
                let value = match op.as_str() {
                    "=" | "<=" => rhs.clone(),
                    compound => Expr::new(
                        ExprKind::Binary(
                            Box::new(lhs.clone()),
                            compound.trim_end_matches('=').to_owned(),
                            Box::new(rhs.clone()),
                        ),
                        rhs.span,
                    ),
                };
                self.assign_in_block(lhs, &value, op == "<=")?;
                Ok(Flow::Next)
            }
            StmtKind::Step { target, op, .. } => {
                let one = Expr::new(ExprKind::Number("1".into()), target.span);
                let value = Expr::new(
                    ExprKind::Binary(Box::new(target.clone()), op[..1].to_owned(), Box::new(one)),
                    target.span,
                );
                self.assign_in_block(target, &value, false)?;
                Ok(Flow::Next)
            }
            StmtKind::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                let condition = self.condition(cond)?;
                let otherwise = otherwise.as_ref().and_then(|other| other.as_deref());
                if let Some(value) = value_of(&condition) {
                    return if ops::truth(&value) == Some(true) {
                        self.perform_maybe(then.as_deref())
                    } else {
                        self.perform_maybe(otherwise)
                    };
                }
                let before = self.values();
                let taken = self.perform_maybe(then.as_deref())?;
                let then_values = self.values();
                self.set_values(before);
                let other = self.perform_maybe(otherwise)?;
                if matches!(taken, Flow::Return) || matches!(other, Flow::Return) {
                    return self.fail(span, "a `return` under a condition not known when the design is made is not taken");
                }
                let else_values = self.values();
                let joined = self.join(else_values, vec![(condition[0], then_values)], true);
                self.set_values(joined);
                Ok(Flow::Next)
            }
            StmtKind::Case {
                keyword,
                expr,
                items,
                ..
            } => {
                let said = |name: &str| stmt.attrs.iter().flatten().any(|attr| attr.name == name);
                let (parallel, full) = (said("parallel_case"), said("full_case"));
                self.case(keyword, expr, items, span, (parallel, full))
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                for part in init {
                    self.perform(part)?;
                }
                let mut count = 0u32;
                loop {
                    match cond {
                        Some(cond) => {
                            if !self.known_true(cond)? {
                                break;
                            }
                        }
                        None => return self.fail(span, "a `for` with no condition does not end"),
                    }
                    if let Flow::Return = self.perform_maybe(body.as_deref())? {
                        return Ok(Flow::Return);
                    }
                    for part in step {
                        self.perform(part)?;
                    }
                    count += 1;
                    if count > 1_000_000 {
                        return self.fail(span, "a loop that does not end");
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::While { cond, body } => {
                let mut count = 0u32;
                while self.known_true(cond)? {
                    if let Flow::Return = self.perform_maybe(body.as_deref())? {
                        return Ok(Flow::Return);
                    }
                    count += 1;
                    if count > 1_000_000 {
                        return self.fail(span, "a loop that does not end");
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::DoWhile { body, cond } => {
                let mut count = 0u32;
                loop {
                    if let Flow::Return = self.perform_maybe(body.as_deref())? {
                        return Ok(Flow::Return);
                    }
                    if !self.known_true(cond)? {
                        break;
                    }
                    count += 1;
                    if count > 1_000_000 {
                        return self.fail(span, "a loop that does not end");
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::Repeat { count, body } => {
                let count = self.integer(count)?;
                for _ in 0..count.max(0) {
                    if let Flow::Return = self.perform_maybe(body.as_deref())? {
                        return Ok(Flow::Return);
                    }
                }
                Ok(Flow::Next)
            }
            // A delay is not kept in a design, as Yosys has it.
            StmtKind::Timed {
                timing: Timing::Delay(_),
                stmt,
            } => self.perform_maybe(stmt.as_deref()),
            StmtKind::Timed { .. } | StmtKind::Wait { .. } => self.fail(
                span,
                "a wait inside a block of a design is not taken: that is for a testbench",
            ),
            StmtKind::Forever(_) => self.fail(span, "`forever` is for a testbench, not a design"),
            StmtKind::Call(call) => self.call_statement(call, span),
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    let Some(name) = self.functions.last().cloned() else {
                        return self.fail(span, "`return` outside a function");
                    };
                    let target = Expr::new(ExprKind::Name(name), value.span);
                    self.assign_in_block(&target, value, false)?;
                }
                Ok(Flow::Return)
            }
            StmtKind::Decl(decl) => {
                self.block_decl(decl, None)?;
                Ok(Flow::Next)
            }
            StmtKind::Empty | StmtKind::Directive(_) => Ok(Flow::Next),
            StmtKind::Disable(_) => self.fail(span, "`disable` is not taken in a design"),
            StmtKind::Trigger(_) => self.fail(span, "an event is not taken in a design"),
            StmtKind::Procedural { keyword, .. } => self.fail(
                span,
                format!("`{keyword}` in a block is not taken in a design"),
            ),
            StmtKind::Break | StmtKind::Continue => {
                self.fail(span, "`break` and `continue` are not taken yet")
            }
        }
    }

    fn known_true(&mut self, cond: &Expr) -> Made<bool> {
        let condition = self.condition(cond)?;
        match value_of(&condition) {
            Some(value) => Ok(ops::truth(&value) == Some(true)),
            None => self.fail(
                cond.span,
                "a loop whose end is not known when the design is made",
            ),
        }
    }

    fn block_body(
        &mut self,
        decls: &[ast::Item],
        stmts: &[Stmt],
        label: Option<&str>,
    ) -> Made<Flow> {
        for decl in decls {
            match &decl.kind {
                ItemKind::Decl(decl) => self.block_decl(decl, label)?,
                _ => return self.fail(decl.span, "only variables are declared in a block"),
            }
        }
        for stmt in stmts {
            if let Flow::Return = self.perform(stmt)? {
                return Ok(Flow::Return);
            }
        }
        Ok(Flow::Next)
    }

    /// Variables declared in a block: in a function, its own; else nets
    /// of the module named under the block's label.
    fn block_decl(&mut self, decl: &ast::Decl, label: Option<&str>) -> Made<()> {
        let span = decl.span;
        match &decl.kind {
            DeclKind::Var { ty, names, .. } | DeclKind::Net { ty, names, .. } => {
                let (width, signed, msb, lsb) = self.shape_of(ty, span)?;
                for one in names {
                    if !one.dims.is_empty() {
                        return self.fail(
                            span,
                            "a memory declared in a block is not taken: declare it in the module",
                        );
                    }
                    let signal = if self.running().depth > 0 {
                        self.local(width, msb, lsb, signed)
                    } else {
                        let name = match label {
                            Some(label) => format!("{label}.{}", one.name),
                            None => one.name.clone(),
                        };
                        self.new_signal(&name, width, msb, lsb, signed)
                    };
                    self.declare(&one.name, Entry::Signal(signal));
                    if let Some(init) = &one.init {
                        let lhs = Expr::new(ExprKind::Name(one.name.clone()), span);
                        self.assign_in_block(&lhs, init, false)?;
                    }
                }
                Ok(())
            }
            DeclKind::Param { names, ty, .. } => {
                for one in names {
                    let (value, signed) = self.constant(one.init.as_ref().unwrap())?;
                    let (value, signed) = self.typed(ty, value, signed, span)?;
                    let width = value.width();
                    self.declare(
                        &one.name,
                        Entry::Const(value, signed, i64::from(width) - 1, 0),
                    );
                }
                Ok(())
            }
            _ => self.fail(span, "only variables are declared in a block"),
        }
    }

    /// A variable of a function or task run: no net of the module; X
    /// until given a value.
    fn local(&mut self, width: u32, msb: i64, lsb: i64, signed: bool) -> Signal {
        let bits = self.b.fresh(width);
        let signal = Signal {
            bits,
            msb,
            lsb,
            signed,
        };
        let key = key(&signal);
        let block = self.running();
        block.locals.insert(key);
        block.signals.insert(key, signal.clone());
        block.values.now.insert(key, vec![X; width as usize]);
        block.defaults.insert(key, vec![X; width as usize]);
        signal
    }

    /// What `key` is where nothing has given it a value.
    fn default_of(&mut self, key: u32) -> Sig {
        let block = self.running();
        match block.defaults.get(&key) {
            Some(value) => value.clone(),
            None => block.signals[&key].bits.clone(),
        }
    }

    /// A write to a memory in a block: a port of its own, its enable,
    /// address and data what the block leaves them (0, X and X where it
    /// does not reach the write).
    fn write_memory(
        &mut self,
        memory: usize,
        address: Sig,
        low: usize,
        data: Sig,
        span: Span,
    ) -> Made<()> {
        if self.running().initial {
            return self.init_word(memory, &address, low, &data, span);
        }
        if self.running().clock.is_none() {
            return self.fail(
                span,
                "a memory is written on a clock's edge, not in a block on levels",
            );
        }
        let (width, _) = self.word_shape(memory);
        let abits = address.len() as u32;
        let enable = self.local(width, i64::from(width) - 1, 0, false);
        let place = self.local(abits, i64::from(abits) - 1, 0, false);
        let value = self.local(width, i64::from(width) - 1, 0, false);
        let block = self.running();
        block
            .defaults
            .insert(key(&enable), vec![ZERO; width as usize]);
        let mut on = vec![ZERO; width as usize];
        let mut word = vec![X; width as usize];
        for (offset, bit) in data.iter().enumerate() {
            on[low + offset] = ONE;
            word[low + offset] = *bit;
        }
        block.values.now.insert(key(&enable), on);
        block.values.now.insert(key(&place), address);
        block.values.now.insert(key(&value), word);
        block
            .writes
            .push((memory, key(&enable), key(&place), key(&value)));
        Ok(())
    }

    /// A clocked block's writes to memories, its ports.
    fn memory_ports(&mut self, block: &Block) {
        let clock = block.clock.expect("on a clock");
        for (memory, enable, address, data) in &block.writes {
            let value = |key: &u32| {
                block
                    .values
                    .now
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| block.defaults[key].clone())
            };
            self.memories[*memory].writes.push(super::memory::Write {
                clock,
                enable: value(enable),
                address: value(address),
                data: value(data),
            });
        }
    }

    // ---- assignments ----

    /// `lhs = value` (`<=` if `later`) in a block.
    fn assign_in_block(&mut self, lhs: &Expr, value: &Expr, later: bool) -> Made<()> {
        let targets = self.targets(lhs)?;
        let width: usize = targets.iter().map(Target::width).sum();
        let sig = self.sized(value, width as u32)?;
        self.assign_bits(targets, sig, later, lhs.span)
    }

    /// Bits given to targets, the lowest first.
    fn assign_bits(&mut self, targets: Vec<Target>, sig: Sig, later: bool, span: Span) -> Made<()> {
        let mut offset = 0;
        let mut pending = Vec::new();
        for target in targets {
            let width = target.width();
            let slice = sig[offset..offset + width].to_vec();
            offset += width;
            let (signal, low) = match target {
                Target::Nowhere(_) => continue,
                Target::Memory {
                    memory,
                    address,
                    low,
                    ..
                } => {
                    pending.push((memory, address, low, slice));
                    continue;
                }
                Target::Words {
                    words,
                    offset,
                    address,
                    low,
                    ..
                } => {
                    for (number, signal) in words.iter().enumerate() {
                        let here =
                            constant(&ops::from_i64(address.len() as u32, offset + number as i64));
                        let chosen = self
                            .b
                            .binary("$eq", address.clone(), here, (false, false), 1);
                        let key = key(signal);
                        let block = self.running();
                        block.signals.entry(key).or_insert_with(|| signal.clone());
                        if !block.locals.contains(&key) && !block.order.contains(&key) {
                            block.order.push(key);
                        }
                        let map = if later {
                            &block.values.next
                        } else {
                            &block.values.now
                        };
                        let mut current = map
                            .get(&key)
                            .cloned()
                            .unwrap_or_else(|| signal.bits.clone());
                        let old = current[low..low + width].to_vec();
                        let new = self.b.mux(old, slice.clone(), chosen);
                        current[low..low + width].copy_from_slice(&new);
                        let block = self.running();
                        let map = if later {
                            &mut block.values.next
                        } else {
                            &mut block.values.now
                        };
                        map.insert(key, current);
                    }
                    continue;
                }
                Target::At { signal, low, .. } => (signal, Ok(low)),
                Target::Moving { signal, low, .. } => (signal, Err(low)),
            };
            let key = key(&signal);
            let block = self.running();
            block.signals.entry(key).or_insert_with(|| signal.clone());
            if !block.locals.contains(&key) && !block.order.contains(&key) {
                block.order.push(key);
            }
            let map = if later {
                &block.values.next
            } else {
                &block.values.now
            };
            let mut current = map
                .get(&key)
                .cloned()
                .unwrap_or_else(|| signal.bits.clone());
            match low {
                Ok(low) => current[low..low + width].copy_from_slice(&slice),
                Err(place) => {
                    // At each place it may be: there if the place is it.
                    let wide = place.len() as u32;
                    for at in 0..=current.len().saturating_sub(width) {
                        let here = constant(&ops::from_i64(wide, at as i64));
                        let chosen = self.b.binary("$eq", place.clone(), here, (true, true), 1);
                        let old = current[at..at + width].to_vec();
                        let new = self.b.mux(old, slice.clone(), chosen);
                        current[at..at + width].copy_from_slice(&new);
                    }
                }
            }
            let block = self.running();
            let map = if later {
                &mut block.values.next
            } else {
                &mut block.values.now
            };
            map.insert(key, current);
        }
        for (memory, address, low, data) in pending {
            self.write_memory(memory, address, low, data, span)?;
        }
        Ok(())
    }

    /// What `lhs` stands for, the lowest bits first.
    fn targets(&mut self, lhs: &Expr) -> Made<Vec<Target>> {
        let span = lhs.span;
        match &lhs.kind {
            ExprKind::Paren(inner) => self.targets(inner),
            ExprKind::Concat(parts) => {
                let mut all = Vec::new();
                for part in parts.iter().rev() {
                    all.extend(self.targets(part)?);
                }
                Ok(all)
            }
            ExprKind::Name(_) => {
                let signal = self.variable(lhs)?;
                let width = signal.bits.len();
                Ok(vec![Target::At {
                    signal,
                    low: 0,
                    width,
                }])
            }
            ExprKind::Index(base, index) if self.memory_of(base).is_some() => {
                let memory = self.memory_of(base).unwrap();
                let address = self.address(memory, index)?;
                let (width, _) = self.word_shape(memory);
                Ok(self.memory_target(memory, address, 0, width as usize))
            }
            ExprKind::Index(word, bit) if matches!(&word.kind, ExprKind::Index(base, _) if self.memory_of(base).is_some()) => {
                self.word_part(word, ":", bit, None, span)
            }
            ExprKind::Range(word, op, first, second) if matches!(&word.kind, ExprKind::Index(base, _) if self.memory_of(base).is_some()) => {
                self.word_part(word, op, first, Some(second), span)
            }
            ExprKind::Index(base, index) => {
                let signal = self.variable(base)?;
                self.place_target(signal, ":", index, None, span)
            }
            ExprKind::Range(base, op, first, second) => {
                let signal = self.variable(base)?;
                self.place_target(signal, op, first, Some(second), span)
            }
            _ => self.fail(span, "this cannot be given a value"),
        }
    }

    /// `mem[a][i]`, `mem[a][h:l]`: part of a word written, at a place
    /// known.
    fn word_part(
        &mut self,
        word: &Expr,
        op: &str,
        first: &Expr,
        second: Option<&Expr>,
        span: Span,
    ) -> Made<Vec<Target>> {
        let ExprKind::Index(base, index) = &word.kind else {
            unreachable!()
        };
        let memory = self.memory_of(base).unwrap();
        let address = self.address(memory, index)?;
        let (msb, lsb) = self.word_range(memory);
        let shape = Signal {
            bits: Vec::new(),
            msb,
            lsb,
            signed: false,
        };
        let a = self.integer(first)?;
        let b = match second {
            None => a,
            Some(second) => self.integer(second)?,
        };
        let (low, width) = self.bounds(if second.is_none() { ":" } else { op }, a, b, &shape);
        let (words, _) = self.word_shape(memory);
        if low < 0 || low + i64::from(width) > i64::from(words) {
            return self.fail(span, "bits past the end of a memory's word");
        }
        Ok(self.memory_target(memory, address, low as usize, width as usize))
    }

    /// Bits of a word of a memory as a target: of a memory made
    /// registers, the word at the address (each, where it is not known).
    fn memory_target(&self, memory: usize, address: Sig, low: usize, width: usize) -> Vec<Target> {
        let Some(words) = self.memories[memory].words.clone() else {
            return vec![Target::Memory {
                memory,
                address,
                low,
                width,
            }];
        };
        let offset = self.memories[memory].offset;
        match value_of(&address).and_then(|value| value.to_u64()) {
            Some(at) => match usize::try_from(at as i64 - offset)
                .ok()
                .and_then(|word| words.get(word))
            {
                Some(signal) => vec![Target::At {
                    signal: signal.clone(),
                    low,
                    width,
                }],
                None => vec![Target::Nowhere(width)],
            },
            None => vec![Target::Words {
                words,
                offset,
                address,
                low,
                width,
            }],
        }
    }

    fn variable(&mut self, expr: &Expr) -> Made<Signal> {
        match &expr.kind {
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Signal(signal)) => Ok(signal),
                Some(_) => self.fail(expr.span, format!("`{name}` cannot be given a value")),
                None => self.fail(expr.span, format!("there is no `{name}`")),
            },
            ExprKind::Index(..) | ExprKind::Range(..) => {
                self.fail(expr.span, "an array is not read yet: memories come in V7")
            }
            _ => self.fail(expr.span, "this cannot be given a value"),
        }
    }

    /// `v[i]`, `v[a:b]`, `v[i +: w]`, `v[i -: w]` as a target.
    fn place_target(
        &mut self,
        signal: Signal,
        op: &str,
        first: &Expr,
        second: Option<&Expr>,
        span: Span,
    ) -> Made<Vec<Target>> {
        let width = match second {
            None => 1,
            Some(second) if op == ":" => {
                let (a, b) = (self.integer(first)?, self.integer(second)?);
                (a - b).unsigned_abs() as usize + 1
            }
            Some(second) => self.integer(second)? as usize,
        };
        let (fw, fs) = self.shape(first)?;
        let start = self.make(first, fw, fs)?;
        let len = signal.bits.len() as i64;
        if let Some(value) = value_of(&start) {
            let Some(a) = ops::to_i64(&value, fs) else {
                return Ok(vec![Target::Nowhere(width)]);
            };
            let b = match (second, op) {
                (None, _) => a,
                (Some(second), ":") => self.integer(second)?,
                _ => width as i64,
            };
            let (low, _) = self.bounds(op, a, b, &signal);
            if low < 0 || low + width as i64 > len {
                // Part of it past the end: the part that is in it.
                let mut parts = Vec::new();
                for offset in 0..width as i64 {
                    let at = low + offset;
                    if at >= 0 && at < len {
                        parts.push(Target::At {
                            signal: signal.clone(),
                            low: at as usize,
                            width: 1,
                        });
                    } else {
                        parts.push(Target::Nowhere(1));
                    }
                }
                return Ok(parts);
            }
            return Ok(vec![Target::At {
                signal,
                low: low as usize,
                width,
            }]);
        }
        if op == ":" && second.is_some() {
            return self.fail(span, "a part select's bounds are constants");
        }
        let wide = fw.max(32) + 2;
        let start = fit(&start, wide, fs);
        let (msb, lsb) = (signal.msb, signal.lsb);
        let less = |value: i64| constant(&ops::from_i64(wide, value));
        let w = width as i64;
        let low = match (op, msb >= lsb) {
            (":", true) | ("+:", true) => {
                self.b.binary("$sub", start, less(lsb), (true, true), wide)
            }
            ("-:", true) => self
                .b
                .binary("$sub", start, less(lsb + w - 1), (true, true), wide),
            (":", false) | ("-:", false) => {
                self.b.binary("$sub", less(lsb), start, (true, true), wide)
            }
            _ => self
                .b
                .binary("$sub", less(lsb - w + 1), start, (true, true), wide),
        };
        Ok(vec![Target::Moving { signal, low, width }])
    }

    // ---- choices ----

    /// What branches leave, joined: each variable a choice, by the
    /// branches' selects, between what they leave and what `default` does.
    fn join(&mut self, default: Values, arms: Vec<(BitRef, Values)>, parallel: bool) -> Values {
        let mut out = default.clone();
        for later in [false, true] {
            let pick = |values: &Values| {
                if later {
                    values.next.clone()
                } else {
                    values.now.clone()
                }
            };
            let mut keys: BTreeSet<u32> = pick(&default).keys().copied().collect();
            for (_, values) in &arms {
                keys.extend(pick(values).keys().copied());
            }
            for key in keys {
                let own = self.default_of(key);
                let d = pick(&default)
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| own.clone());
                let choices: Vec<(BitRef, Sig)> = arms
                    .iter()
                    .map(|(select, values)| {
                        (
                            *select,
                            pick(values)
                                .get(&key)
                                .cloned()
                                .unwrap_or_else(|| own.clone()),
                        )
                    })
                    .collect();
                if choices.iter().all(|(_, value)| *value == d) {
                    continue;
                }
                let merged = self.merge(&d, &choices, parallel);
                if later {
                    out.next.insert(key, merged);
                } else {
                    out.now.insert(key, merged);
                }
            }
        }
        out
    }

    /// A choice by bits: where no arm differs from the default, the
    /// default; else a `$pmux` (or a `$mux`) of the arms that differ, or,
    /// if more than one may be chosen at once, a chain, the first first.
    fn merge(&mut self, default: &Sig, arms: &[(BitRef, Sig)], parallel: bool) -> Sig {
        let sets: Vec<Vec<usize>> = (0..default.len())
            .map(|at| {
                let differ: Vec<usize> = (0..arms.len())
                    .filter(|&arm| arms[arm].1[at] != default[at])
                    .collect();
                match (parallel, differ.last()) {
                    (false, Some(&last)) => (0..=last).collect(),
                    _ => differ,
                }
            })
            .collect();
        let mut out = Vec::new();
        let mut at = 0;
        while at < default.len() {
            let mut end = at + 1;
            while end < default.len() && sets[end] == sets[at] {
                end += 1;
            }
            let base = default[at..end].to_vec();
            let set = &sets[at];
            let part = if set.is_empty() {
                base
            } else if parallel {
                let chosen: Vec<(BitRef, Sig)> = set
                    .iter()
                    .map(|&arm| (arms[arm].0, arms[arm].1[at..end].to_vec()))
                    .collect();
                self.b.pmux(base, chosen)
            } else {
                let mut value = base;
                for &arm in set.iter().rev() {
                    value = self
                        .b
                        .mux(value, arms[arm].1[at..end].to_vec(), vec![arms[arm].0]);
                }
                value
            };
            out.extend(part);
            at = end;
        }
        out
    }

    fn case(
        &mut self,
        keyword: &str,
        expr: &Expr,
        items: &[ast::CaseItem],
        span: Span,
        (said_parallel, said_full): (bool, bool),
    ) -> Made<Flow> {
        let (sw, ss) = self.shape(expr)?;
        // The width the values are compared at, and whether signed.
        let mut width = sw;
        let mut signed = ss;
        for item in items {
            for value in &item.exprs {
                let (w, s) = self.shape(value)?;
                width = width.max(w);
                signed = signed && s;
            }
        }
        let subject = self.make(expr, width, signed)?;
        // The subject's bits that change: those of its own, not those it
        // is extended by. A value is compared on those only.
        let vary: Vec<usize> = (0..width as usize)
            .filter(|&at| !matches!(subject[at], BitRef::Const(_)))
            .collect();
        let wild = |bit: Bit| match keyword {
            "casez" => bit == Bit::Z,
            "casex" => matches!(bit, Bit::Z | Bit::X),
            _ => false,
        };
        // Each item: its select, and its values as patterns if all are.
        let mut arms: Vec<Arm<'_>> = Vec::new();
        let mut default: Option<Option<&Stmt>> = None;
        let mut analysable = true;
        for item in items {
            if item.exprs.is_empty() {
                default = Some(item.stmt.as_ref());
                continue;
            }
            let mut selects = Vec::new();
            let mut patterns = Some(Vec::new());
            for value in &item.exprs {
                let bits = self.make(value, width, signed)?;
                match value_of(&bits) {
                    Some(constant_) => {
                        let care: Vec<usize> = (0..width as usize)
                            .filter(|&at| !wild(constant_.bit(at as u32)))
                            .collect();
                        let known = care.iter().all(|&at| constant_.bit(at as u32).is_known());
                        // Where the subject is a constant, a value that
                        // differs never matches.
                        if known && care.iter().any(|&at| matches!(subject[at], BitRef::Const(bit) if bit != constant_.bit(at as u32))) {
                            continue;
                        }
                        let care: Vec<usize> =
                            care.into_iter().filter(|at| vary.contains(at)).collect();
                        if let Some(list) = &mut patterns {
                            if known && vary.len() <= 64 {
                                let mut pattern = Pattern64 { value: 0, care: 0 };
                                for &at in &care {
                                    let place = vary.iter().position(|each| *each == at).unwrap();
                                    pattern.care |= 1 << place;
                                    if constant_.bit(at as u32) == Bit::One {
                                        pattern.value |= 1 << place;
                                    }
                                }
                                list.push(pattern);
                            } else {
                                patterns = None;
                            }
                        }
                        let a: Sig = care.iter().map(|&at| subject[at]).collect();
                        let b: Sig = care
                            .iter()
                            .map(|&at| BitRef::Const(constant_.bit(at as u32)))
                            .collect();
                        selects.push(self.compare(a, b));
                    }
                    None => {
                        patterns = None;
                        selects.push(
                            self.b
                                .binary("$eq", subject.clone(), bits, (signed, signed), 1)[0],
                        );
                    }
                }
            }
            if patterns.is_none() {
                analysable = false;
            }
            let select = match selects.len() {
                0 => ZERO,
                1 => selects[0],
                _ => self.b.unary("$reduce_or", selects, false, 1)[0],
            };
            arms.push((select, patterns, item.stmt.as_ref()));
        }
        // Items no value can reach left out, as Yosys's `proc_rmdead` does.
        let mut kept: Vec<Arm<'_>> = Vec::new();
        let mut seen: Vec<Pattern64> = Vec::new();
        for (select, patterns, stmt) in arms {
            if select == ZERO {
                continue;
            }
            if analysable {
                let list = patterns.clone().unwrap();
                let fresh: Vec<Pattern64> = list
                    .iter()
                    .copied()
                    .filter(|pattern| !covered(pattern, &seen, vary.len() as u32))
                    .collect();
                seen.extend(list);
                if fresh.is_empty() {
                    continue;
                }
            }
            let always = select == ONE;
            kept.push((select, patterns, stmt));
            if always {
                break;
            }
        }
        // What is left when no item matches: the default's, or nothing
        // at all if every value has an item.
        let bits = vary.len() as u32;
        let full = default.is_none() && said_full
            || default.is_none()
                && analysable
                && bits <= 16
                && (0..1u64 << bits).all(|value| {
                    seen.iter()
                        .any(|pattern| (value ^ pattern.value) & pattern.care == 0)
                });
        if let Some((ONE, _, stmt)) = kept
            .last()
            .map(|(select, patterns, stmt)| (*select, patterns, *stmt))
        {
            // One that always matches: it is the default.
            kept.pop();
            default = Some(stmt);
        }
        let parallel = said_parallel
            || analysable && {
                let all: Vec<(usize, Pattern64)> = kept
                    .iter()
                    .enumerate()
                    .flat_map(|(index, (_, patterns, _))| {
                        patterns
                            .clone()
                            .unwrap()
                            .into_iter()
                            .map(move |pattern| (index, pattern))
                    })
                    .collect();
                all.iter().all(|(i, p)| {
                    all.iter()
                        .all(|(j, q)| i == j || (p.value ^ q.value) & p.care & q.care != 0)
                })
            };
        let before = self.values();
        let mut results = Vec::new();
        for (select, _, stmt) in &kept {
            self.set_values(before.clone());
            if let Flow::Return = self.perform_maybe(*stmt)? {
                return self.fail(
                    span,
                    "a `return` under a condition not known when the design is made is not taken",
                );
            }
            results.push((*select, self.values()));
        }
        self.set_values(before.clone());
        if let Flow::Return = self.perform_maybe(default.flatten())? {
            if !results.is_empty() {
                return self.fail(
                    span,
                    "a `return` under a condition not known when the design is made is not taken",
                );
            }
            return Ok(Flow::Return);
        }
        let mut otherwise = self.values();
        if full && !results.is_empty() {
            // Never reached: what it leaves does not matter.
            for later in [false, true] {
                let mut keys: BTreeSet<u32> = BTreeSet::new();
                for (_, values) in &results {
                    keys.extend(
                        if later {
                            values.next.keys()
                        } else {
                            values.now.keys()
                        }
                        .copied(),
                    );
                }
                for key in keys {
                    let own = self.default_of(key);
                    let was = (if later { &before.next } else { &before.now })
                        .get(&key)
                        .cloned()
                        .unwrap_or_else(|| own.clone());
                    let mut value = was.clone();
                    for (_, values) in &results {
                        let theirs = (if later { &values.next } else { &values.now })
                            .get(&key)
                            .cloned()
                            .unwrap_or_else(|| own.clone());
                        for at in 0..value.len() {
                            if theirs[at] != was[at] {
                                value[at] = X;
                            }
                        }
                    }
                    if later {
                        otherwise.next.insert(key, value);
                    } else {
                        otherwise.now.insert(key, value);
                    }
                }
            }
        }
        let joined = self.join(otherwise, results, parallel);
        self.set_values(joined);
        Ok(Flow::Next)
    }

    /// Whether bits equal constants, as Yosys makes it: the bit itself, a
    /// `$logic_not`, or an `$eq`.
    fn compare(&mut self, a: Sig, b: Sig) -> BitRef {
        if a.is_empty() {
            return ONE;
        }
        if b.iter().all(|bit| *bit == ZERO) {
            return self.b.unary("$logic_not", a, false, 1)[0];
        }
        if a.len() == 1 && b[0] == ONE {
            return a[0];
        }
        self.b.binary("$eq", a, b, (false, false), 1)[0]
    }

    // ---- functions and tasks run on values not known ----

    /// A function's value for arguments not all constants: its statements
    /// run on them, as Yosys runs them.
    pub(super) fn inline(
        &mut self,
        sub: &Rc<ast::Subroutine>,
        given: Vec<(Sig, bool)>,
        span: Span,
    ) -> Made<Sig> {
        let outside = self.block.is_none();
        if outside {
            self.start(false);
        }
        self.running().depth += 1;
        self.scopes.push(HashMap::new());
        self.functions.push(sub.name.clone());
        let result = self.inline_body(sub, given, span, None);
        self.functions.pop();
        self.scopes.pop();
        self.running().depth -= 1;
        if outside {
            self.block = None;
        }
        result
    }

    /// The statements of a function or task, on the values given; a
    /// task's outputs then given to `outputs`.
    fn inline_body(
        &mut self,
        sub: &Rc<ast::Subroutine>,
        given: Vec<(Sig, bool)>,
        span: Span,
        outputs: Option<&[Option<Expr>]>,
    ) -> Made<Sig> {
        let result = if outputs.is_none() {
            let (width, signed) = self.function_shape(sub, span)?;
            let result = self.local(width, i64::from(width) - 1, 0, signed);
            self.declare(&sub.name, Entry::Signal(result.clone()));
            Some(result)
        } else {
            None
        };
        // Ports: each its name, direction and variable.
        let mut ports: Vec<(String, String, Signal)> = Vec::new();
        if let Some(list) = &sub.ports {
            let mut ty = ast::DataType::default();
            let mut dir = "input".to_owned();
            for port in list {
                if let Some(given) = &port.dir {
                    dir = given.clone();
                }
                if port.dir.is_some() || port.ty.keyword.is_some() || !port.ty.packed.is_empty() {
                    ty = port.ty.clone();
                }
                let (width, signed, msb, lsb) = self.shape_of(&ty, port.span)?;
                let signal = self.local(width, msb, lsb, signed);
                self.declare(&port.name, Entry::Signal(signal.clone()));
                ports.push((port.name.clone(), dir.clone(), signal));
            }
        }
        for decl in &sub.decls {
            let ItemKind::Decl(decl) = &decl.kind else {
                continue;
            };
            match &decl.kind {
                DeclKind::Port { dir, ty, names, .. } => {
                    let (width, signed, msb, lsb) = self.shape_of(ty, decl.span)?;
                    for one in names {
                        let signal = self.local(width, msb, lsb, signed);
                        self.declare(&one.name, Entry::Signal(signal.clone()));
                        ports.push((one.name.clone(), dir.clone(), signal));
                    }
                }
                _ => self.block_decl(decl, None)?,
            }
        }
        let inputs: Vec<&(String, String, Signal)> =
            ports.iter().filter(|(_, dir, _)| dir != "output").collect();
        let expected = if outputs.is_some() {
            ports.len()
        } else {
            inputs.len()
        };
        if given.len() != expected {
            return self.fail(
                span,
                format!(
                    "`{}` takes {expected} arguments, not {}",
                    sub.name,
                    given.len()
                ),
            );
        }
        let mut given = given.into_iter();
        for (_, dir, signal) in &ports {
            if outputs.is_none() && dir == "output" {
                continue;
            }
            let (value, signed) = given.next().unwrap();
            if dir != "output" {
                let value = fit(&value, signal.bits.len() as u32, signed);
                self.running().values.now.insert(key(signal), value);
            }
        }
        for stmt in &sub.body {
            if let Flow::Return = self.perform(stmt)? {
                break;
            }
        }
        if let Some(outputs) = outputs {
            for ((_, dir, signal), actual) in ports.iter().zip(outputs) {
                if dir == "input" {
                    continue;
                }
                let Some(actual) = actual else { continue };
                let value = self.read(signal);
                let targets = self.targets(actual)?;
                let width: usize = targets.iter().map(Target::width).sum();
                let value = fit(&value, width as u32, signal.signed);
                self.assign_bits(targets, value, false, actual.span)?;
            }
        }
        let value = result.map(|result| self.read(&result)).unwrap_or_default();
        // A function's variables are its own.
        let block = self.running();
        for (_, _, signal) in &ports {
            block.values.now.remove(&key(signal));
            block.values.next.remove(&key(signal));
        }
        Ok(value)
    }

    /// `name(args);` or `$name(args);` in a block.
    fn call_statement(&mut self, call: &Expr, span: Span) -> Made<Flow> {
        let (name, args): (&str, &[Option<Expr>]) = match &call.kind {
            ExprKind::Call(target, args) => match &target.kind {
                ExprKind::Name(name) => (name, args),
                _ => return self.fail(span, "a task is called by its name"),
            },
            ExprKind::Name(name) => (name, &[]),
            ExprKind::System(name, _) => {
                let printing = matches!(
                    name.as_str(),
                    "$display"
                        | "$displayb"
                        | "$displayh"
                        | "$displayo"
                        | "$write"
                        | "$writeb"
                        | "$writeh"
                        | "$writeo"
                        | "$strobe"
                        | "$monitor"
                        | "$info"
                        | "$warning"
                        | "$error"
                        | "$fatal"
                        | "$finish"
                        | "$stop"
                );
                if printing && self.running().initial {
                    return Ok(Flow::Next);
                }
                if name == "$readmemh" || name == "$readmemb" {
                    if !self.running().initial {
                        return self.fail(
                            span,
                            format!("`{name}` in a design fills a memory in an `initial`"),
                        );
                    }
                    let ExprKind::System(_, args) = &call.kind else {
                        unreachable!()
                    };
                    self.readmem(name, args.as_deref().unwrap_or(&[]), span)?;
                    return Ok(Flow::Next);
                }
                if printing {
                    return self.fail(span, format!("`{name}` in a design prints when it runs: Yosys makes it a `$print` cell, which the simulator has no model of"));
                }
                return self.fail(span, format!("`{name}` is not taken in a design"));
            }
            _ => return self.fail(span, "this is not a statement"),
        };
        let Some(Entry::Task(sub)) = self.lookup(name) else {
            return self.fail(span, format!("there is no task `{name}`"));
        };
        let mut given = Vec::new();
        let ports = task_ports(&sub);
        for (number, arg) in args.iter().enumerate() {
            let input = ports.get(number).is_none_or(|dir| dir != "output");
            match arg {
                Some(arg) if input => {
                    let (width, signed) = self.shape(arg)?;
                    given.push((self.make(arg, width, signed)?, signed));
                }
                _ => given.push((Vec::new(), false)),
            }
        }
        self.running().depth += 1;
        self.scopes.push(HashMap::new());
        let result = self.inline_body(&sub, given, span, Some(args));
        self.scopes.pop();
        self.running().depth -= 1;
        result?;
        Ok(Flow::Next)
    }

    // ---- flops, for the whole module ----

    /// Every flop of the module made: its enable and synchronous reset
    /// found, as Yosys's `opt_dff` finds them.
    pub(super) fn flops(&mut self) {
        let mut flops = std::mem::take(&mut self.flops);
        self.settle_constants(&mut flops);
        let users = self.users(&flops);
        let mut done = Vec::new();
        for flop in flops {
            let mut work = vec![flop];
            for _ in 0..4 {
                let mut next = Vec::new();
                let mut changed = false;
                for flop in work {
                    let parts =
                        if flop.srst.is_none() && flop.arst.is_none() && flop.aload.is_none() {
                            self.sync_reset(&flop, &users)
                        } else {
                            None
                        };
                    changed |= parts.is_some();
                    for flop in parts.unwrap_or_else(|| vec![flop]) {
                        let parts = if flop.enable.is_none() {
                            self.enable(&flop, &users)
                        } else {
                            None
                        };
                        changed |= parts.is_some();
                        next.extend(parts.unwrap_or_else(|| vec![flop]));
                    }
                }
                work = next;
                if !changed {
                    break;
                }
            }
            done.extend(work);
        }
        self.settle_constants(&mut done);
        // Flops that take the same are one, as `opt_merge` makes them,
        // if they start the same.
        let mut made: Vec<(String, Sig)> = Vec::new();
        for flop in done {
            let starts: Vec<Bit> = flop.q.iter().map(|bit| self.init_of(*bit)).collect();
            let key = format!(
                "{:?}{:?}{:?}{:?}{:?}{}{:?}{:?}",
                flop.clock,
                flop.arst,
                flop.aload,
                flop.srst,
                flop.enable,
                flop.ce_over_srst,
                flop.d,
                starts
            );
            match made.iter().find(|(each, _)| *each == key) {
                Some((_, q)) => self.b.drive(q.clone(), flop.q),
                None => {
                    made.push((key, flop.q.clone()));
                    self.emit(flop);
                }
            }
        }
    }

    /// Constants carried through, as Yosys's `opt` repeats until nothing
    /// changes: a cell its inputs settle is what it gives, where it is
    /// read; a flop's bit that can only ever be one constant, that.
    fn settle_constants(&mut self, flops: &mut Vec<Flop>) {
        let mut instead: HashMap<BitRef, BitRef> = HashMap::new();
        let resolve = |instead: &HashMap<BitRef, BitRef>, bit: BitRef| {
            let mut bit = bit;
            let mut steps = 0;
            while let Some(next) = instead.get(&bit) {
                bit = *next;
                steps += 1;
                if steps > 10_000 {
                    break;
                }
            }
            bit
        };
        let mut gone: HashSet<usize> = HashSet::new();
        for _ in 0..10_000 {
            let mut changed = false;
            // Cells read what is put in instead.
            for (index, cell) in self.b.module.instances.iter_mut().enumerate() {
                if !cell.kind.starts_with('$') || gone.contains(&index) {
                    continue;
                }
                for conn in cell
                    .conns
                    .iter_mut()
                    .filter(|conn| conn.dir != Some(creda_core::ir::Dir::Out))
                {
                    for bit in &mut conn.bits {
                        let now = resolve(&instead, *bit);
                        if now != *bit {
                            *bit = now;
                        }
                    }
                }
            }
            for flop in flops.iter_mut() {
                for bit in flop.d.iter_mut() {
                    *bit = resolve(&instead, *bit);
                }
                flop.clock.0 = resolve(&instead, flop.clock.0);
                for control in [
                    flop.enable.as_mut().map(|(bit, _)| bit),
                    flop.srst.as_mut().map(|(bit, _, _)| bit),
                    flop.arst.as_mut().map(|(bit, _, _)| bit),
                ]
                .into_iter()
                .flatten()
                {
                    *control = resolve(&instead, *control);
                }
                if let Some((bit, _, ad)) = flop.aload.as_mut() {
                    *bit = resolve(&instead, *bit);
                    for each in ad.iter_mut() {
                        *each = resolve(&instead, *each);
                    }
                }
            }
            // Cells their inputs settle.
            for (index, cell) in self.b.module.instances.iter().enumerate() {
                if gone.contains(&index) {
                    continue;
                }
                let Some(given) = crate::cells::evaluate(cell) else {
                    continue;
                };
                let y = Builder::port(cell, "Y");
                for (out, value) in y.iter().zip(&given) {
                    if out != value && matches!(out, BitRef::Wire(_)) && !instead.contains_key(out)
                    {
                        instead.insert(*out, *value);
                        changed = true;
                    }
                }
                gone.insert(index);
            }
            // Flops' bits that are constants.
            let mut kept = Vec::new();
            for flop in flops.drain(..) {
                let (fixed, levels) = self.fixed(&flop);
                if fixed.is_empty() {
                    kept.push(flop);
                    continue;
                }
                changed = true;
                let q: Sig = fixed.iter().map(|&at| flop.q[at]).collect();
                for (bit, level) in q.iter().zip(&levels) {
                    instead.insert(*bit, *level);
                }
                self.b.drive(levels, q);
                let rest: Vec<usize> = (0..flop.q.len()).filter(|at| !fixed.contains(at)).collect();
                if !rest.is_empty() {
                    kept.push(flop.part(&rest));
                }
            }
            *flops = kept;
            if !changed {
                break;
            }
        }
    }

    /// A flop's bits that can only ever be one constant, as `opt_dff`
    /// finds them: every value each can be given (its data, unless its
    /// own value; any reset's; its power-up value if it has one) the same.
    /// One never given a value is what it starts as.
    fn fixed(&self, flop: &Flop) -> (Vec<usize>, Sig) {
        let mut fixed: Vec<usize> = Vec::new();
        let mut levels: Vec<BitRef> = Vec::new();
        if flop.aload.is_some() {
            return (fixed, levels);
        }
        // Through choices only if that settles every bit, as Yosys folds a
        // choice that is a constant whole, not a bit of one.
        let deep =
            (0..flop.q.len()).all(|at| self.leaves(flop.d[at], flop.q[at], &mut Vec::new(), 0));
        for at in 0..flop.q.len() {
            let mut can: Vec<Bit> = Vec::new();
            // Data that is X, as data that is its own value, may be anything.
            let mut leaves = Vec::new();
            let d = flop.d[at];
            let direct = d == flop.q[at] || d == X || matches!(d, ONE | ZERO);
            if !(direct || deep) || !self.leaves(d, flop.q[at], &mut leaves, 0) {
                continue;
            }
            can.extend(leaves);
            if let Some((_, _, value)) = &flop.arst {
                can.push(value.bit(at as u32));
            }
            if let Some((_, _, value)) = &flop.srst {
                can.push(value.bit(at as u32));
            }
            let start = self.init_of(flop.q[at]);
            if start != Bit::X {
                can.push(start);
            }
            let level = match can.first() {
                None => start,
                Some(first) if can.iter().all(|each| each == first) && first.is_known() => *first,
                Some(_) => continue,
            };
            fixed.push(at);
            levels.push(BitRef::Const(level));
        }
        (fixed, levels)
    }

    /// The constants a flop's data can be, through the choices it is
    /// made by, its own value and X left out: false if one is not a
    /// constant.
    fn leaves(&self, bit: BitRef, own: BitRef, out: &mut Vec<Bit>, depth: usize) -> bool {
        if bit == own || bit == X {
            return true;
        }
        if let BitRef::Const(level @ (Bit::Zero | Bit::One)) = bit {
            if !out.contains(&level) {
                out.push(level);
            }
            return out.len() == 1;
        }
        if depth > 64 {
            return false;
        }
        let Some((cell, driver)) = self.b.driver(bit) else {
            return false;
        };
        if driver.port != "Y" {
            return false;
        }
        let k = driver.offset;
        match cell.kind.as_str() {
            "$mux" => {
                let (a, b) = (Builder::input(cell, "A", k), Builder::input(cell, "B", k));
                self.leaves(a, own, out, depth + 1) && self.leaves(b, own, out, depth + 1)
            }
            "$pmux" => {
                let width = Builder::port(cell, "A").len();
                let arms = Builder::port(cell, "S").len();
                let a = Builder::input(cell, "A", k);
                let b: Vec<BitRef> = (0..arms)
                    .map(|j| Builder::input(cell, "B", j * width + k))
                    .collect();
                self.leaves(a, own, out, depth + 1)
                    && b.into_iter()
                        .all(|bit| self.leaves(bit, own, out, depth + 1))
            }
            _ => false,
        }
    }

    /// How many cell inputs and output ports read each bit.
    fn users(&self, flops: &[Flop]) -> HashMap<BitRef, usize> {
        let mut users: HashMap<BitRef, usize> = HashMap::new();
        let mut count = |bits: &[BitRef]| {
            for bit in bits {
                *users.entry(*bit).or_default() += 1;
            }
        };
        for cell in &self.b.module.instances {
            for conn in cell
                .conns
                .iter()
                .filter(|conn| conn.dir != Some(creda_core::ir::Dir::Out))
            {
                count(&conn.bits);
            }
        }
        for port in self
            .b
            .module
            .ports
            .iter()
            .filter(|port| port.dir != creda_core::ir::Dir::In)
        {
            count(&port.bits);
        }
        for flop in flops {
            count(&flop.d);
            count(&[flop.clock.0]);
        }
        users
    }

    /// The `$mux` or `$pmux` that drives `bit` and nothing else, through
    /// connections (`$pos`) that only it reads.
    fn mux_of(&self, bit: BitRef, users: &HashMap<BitRef, usize>) -> Option<(CellView, usize)> {
        let mut bit = bit;
        loop {
            if users.get(&bit).copied().unwrap_or(0) != 1 {
                return None;
            }
            let (cell, driver) = self.b.driver(bit)?;
            if driver.port != "Y" {
                return None;
            }
            match cell.kind.as_str() {
                "$mux" | "$pmux" => {
                    let mut view = CellView::of(cell);
                    view.index = driver.cell;
                    return Some((view, driver.offset));
                }
                "$pos" if Builder::port(cell, "A").len() == Builder::port(cell, "Y").len() => {
                    bit = Builder::input(cell, "A", driver.offset);
                }
                _ => return None,
            }
        }
    }

    /// A constant chosen by a `$mux` in front of the data: a synchronous
    /// reset, the bits with the same one together.
    fn sync_reset(&mut self, flop: &Flop, users: &HashMap<BitRef, usize>) -> Option<Vec<Flop>> {
        let mut found: Vec<(Resets, Option<Bit>, BitRef)> = Vec::new();
        for &bit in &flop.d {
            let mut resets = BTreeSet::new();
            let mut value: Option<Bit> = None;
            let mut d = bit;
            while let Some((cell, k)) = self.mux_of(d, users) {
                if cell.kind != "$mux" {
                    break;
                }
                let (a, b, s) = (cell.a[k], cell.b[k], cell.s[0]);
                let constant_ = |bit: BitRef| match bit {
                    BitRef::Const(bit @ (Bit::Zero | Bit::One)) => Some(bit),
                    _ => None,
                };
                if let Some(level) =
                    constant_(a).filter(|level| value.is_none_or(|value| value == *level))
                {
                    resets.insert((s, false));
                    value = Some(level);
                    d = b;
                } else if let Some(level) =
                    constant_(b).filter(|level| value.is_none_or(|value| value == *level))
                {
                    resets.insert((s, true));
                    value = Some(level);
                    d = a;
                } else {
                    break;
                }
            }
            found.push((resets, value, d));
        }
        if found.iter().all(|(resets, _, _)| resets.is_empty()) {
            return None;
        }
        let mut groups: Vec<(Resets, Vec<usize>)> = Vec::new();
        for (at, (resets, _, _)) in found.iter().enumerate() {
            match groups.iter_mut().find(|(each, _)| each == resets) {
                Some((_, positions)) => positions.push(at),
                None => groups.push((resets.clone(), vec![at])),
            }
        }
        let mut parts = Vec::new();
        for (resets, positions) in groups {
            let mut part = flop.part(&positions);
            if !resets.is_empty() {
                part.d = positions.iter().map(|&at| found[at].2).collect();
                let value = Value::from_bits(
                    positions
                        .iter()
                        .map(|&at| found[at].1.unwrap())
                        .collect::<Vec<Bit>>(),
                );
                let (bit, active) = if resets.len() == 1 {
                    *resets.iter().next().unwrap()
                } else {
                    let mut on = Vec::new();
                    for (select, level) in &resets {
                        on.push(if *level {
                            *select
                        } else {
                            self.b.unary("$not", vec![*select], false, 1)[0]
                        });
                    }
                    (self.b.unary("$reduce_or", on, false, 1)[0], true)
                };
                part.srst = Some((bit, active, value));
                part.ce_over_srst = flop.enable.is_some();
            }
            parts.push(part);
        }
        Some(parts)
    }

    /// The choices that give a flop its own value: when none is made, its
    /// enable; the bits with the same ones together.
    fn enable(&mut self, flop: &Flop, users: &HashMap<BitRef, usize>) -> Option<Vec<Flop>> {
        let mut sets: Vec<BTreeSet<Pattern>> = Vec::new();
        for (d, q) in flop.d.iter().zip(&flop.q) {
            let mut found = BTreeSet::new();
            // A bit whose data is its own value has no enable to find.
            if d == q {
                sets.push(found);
                continue;
            }
            self.feedback(*d, *q, Pattern::new(), users, &mut found);
            simplify(&mut found);
            sets.push(found);
        }
        if sets.iter().all(BTreeSet::is_empty) {
            return None;
        }
        let mut groups: Vec<(BTreeSet<Pattern>, Vec<usize>)> = Vec::new();
        for (at, set) in sets.into_iter().enumerate() {
            match groups.iter_mut().find(|(each, _)| *each == set) {
                Some((_, positions)) => positions.push(at),
                None => groups.push((set, vec![at])),
            }
        }
        let mut parts = Vec::new();
        for (patterns, positions) in groups {
            let mut part = flop.part(&positions);
            if !patterns.is_empty() {
                let mut terms = Vec::new();
                for pattern in &patterns {
                    terms.push(if pattern.len() == 1 {
                        let (select, level) = pattern.iter().next().unwrap();
                        if *level {
                            self.b.unary("$not", vec![*select], false, 1)[0]
                        } else {
                            *select
                        }
                    } else {
                        let selects: Sig = pattern.keys().copied().collect();
                        if pattern.values().all(|level| !level) {
                            self.b.unary("$reduce_bool", selects, false, 1)[0]
                        } else {
                            let levels: Sig = pattern
                                .values()
                                .map(|level| if *level { ONE } else { ZERO })
                                .collect();
                            let width = selects.len() as u32;
                            self.b
                                .binary("$ne", selects, levels, (false, false), width.min(1))[0]
                        }
                    });
                }
                let on = if terms.len() == 1 {
                    terms[0]
                } else {
                    self.b.unary("$reduce_and", terms, false, 1)[0]
                };
                part.enable = Some(match self.b.negated(on) {
                    Some(inner) => (inner, false),
                    None => (on, true),
                });
                let single: HashSet<(BitRef, bool)> = patterns
                    .iter()
                    .filter(|pattern| pattern.len() == 1)
                    .map(|pattern| {
                        let (select, level) = pattern.iter().next().unwrap();
                        (*select, *level)
                    })
                    .collect();
                part.d = self.bypass(&part.d, &part.q, &single, users);
            }
            parts.push(part);
        }
        Some(parts)
    }

    /// The paths from `d` back to the flop's own value `q`: each the
    /// selects that lead there.
    fn feedback(
        &self,
        d: BitRef,
        q: BitRef,
        pattern: Pattern,
        users: &HashMap<BitRef, usize>,
        found: &mut BTreeSet<Pattern>,
    ) {
        if d == q {
            found.insert(pattern);
            return;
        }
        if found.len() > 64 {
            return;
        }
        let Some((cell, k)) = self.mux_of(d, users) else {
            return;
        };
        if cell.kind == "$mux" {
            let s = cell.s[0];
            for (level, next) in [(false, cell.a[k]), (true, cell.b[k])] {
                match pattern.get(&s) {
                    Some(given) if *given != level => continue,
                    _ => {}
                }
                let mut more = pattern.clone();
                more.insert(s, level);
                self.feedback(next, q, more, users, found);
            }
            return;
        }
        // A `$pmux`: each case, its select 1; the default, all 0.
        for (j, select) in cell.s.iter().enumerate() {
            if pattern.get(select) == Some(&false) {
                continue;
            }
            let mut more = pattern.clone();
            more.insert(*select, true);
            self.feedback(cell.b[j * cell.width + k], q, more, users, found);
        }
        if cell
            .s
            .iter()
            .all(|select| pattern.get(select) != Some(&true))
        {
            let mut more = pattern.clone();
            for select in &cell.s {
                more.insert(*select, false);
            }
            self.feedback(cell.a[k], q, more, users, found);
        }
    }

    /// A flop's data once its enable is, as `opt_dff` leaves it, the
    /// choices changed where they are: one that only keeps the value
    /// passed by; the flop's own value, where a choice still reaches it, X.
    fn bypass(
        &mut self,
        sig: &[BitRef],
        own: &[BitRef],
        single: &HashSet<(BitRef, bool)>,
        users: &HashMap<BitRef, usize>,
    ) -> Sig {
        sig.iter()
            .zip(own)
            .map(|(bit, own)| self.rewrite(*bit, *own, single, users))
            .collect()
    }

    fn rewrite(
        &mut self,
        bit: BitRef,
        own: BitRef,
        single: &HashSet<(BitRef, bool)>,
        users: &HashMap<BitRef, usize>,
    ) -> BitRef {
        if bit == own {
            return X;
        }
        let Some((cell, k)) = self.mux_of(bit, users) else {
            return bit;
        };
        if cell.kind == "$mux" {
            let s = cell.s[0];
            if single.contains(&(s, false)) {
                return self.rewrite(cell.b[k], own, single, users);
            }
            if single.contains(&(s, true)) {
                return self.rewrite(cell.a[k], own, single, users);
            }
            let a = self.rewrite(cell.a[k], own, single, users);
            let b = self.rewrite(cell.b[k], own, single, users);
            self.b.set_input(cell.index, "A", k, a);
            self.b.set_input(cell.index, "B", k, b);
            return bit;
        }
        let a = self.rewrite(cell.a[k], own, single, users);
        self.b.set_input(cell.index, "A", k, a);
        for (j, select) in cell.s.iter().enumerate() {
            let at = j * cell.width + k;
            let b = if single.contains(&(*select, true)) {
                X
            } else {
                self.rewrite(cell.b[at], own, single, users)
            };
            self.b.set_input(cell.index, "B", at, b);
        }
        bit
    }

    /// A flop as a cell: a plain one whose data is a constant, and that
    /// starts with no other value, is only that constant.
    fn emit(&mut self, flop: Flop) {
        // A bit that can only ever be one constant is that constant, as
        // `opt_dff` has it: its data, any reset's value and its power-up
        // value (if it has one) all the same.
        let (fixed, levels) = self.fixed(&flop);
        if !fixed.is_empty() {
            let d: Sig = levels;
            let q: Sig = fixed.iter().map(|&at| flop.q[at]).collect();
            self.b.drive(d, q);
            let rest: Vec<usize> = (0..flop.q.len()).filter(|at| !fixed.contains(at)).collect();
            if rest.is_empty() {
                return;
            }
            return self.emit(flop.part(&rest));
        }
        let level = |on: bool| Param::Bits(Value::from_u64(1, u64::from(on)));
        let mut params = vec![("CLK_POLARITY", level(flop.clock.1))];
        let mut inputs = vec![("CLK", vec![flop.clock.0])];
        let kind = match (&flop.arst, &flop.aload, &flop.srst) {
            (Some((bit, active, value)), _, _) => {
                params.push(("ARST_POLARITY", level(*active)));
                params.push(("ARST_VALUE", Param::Bits(value.clone())));
                inputs.push(("ARST", vec![*bit]));
                if flop.enable.is_some() {
                    "$adffe"
                } else {
                    "$adff"
                }
            }
            (_, Some((bit, active, ad)), _) => {
                params.push(("ALOAD_POLARITY", level(*active)));
                inputs.push(("ALOAD", vec![*bit]));
                inputs.push(("AD", ad.clone()));
                if flop.enable.is_some() {
                    "$aldffe"
                } else {
                    "$aldff"
                }
            }
            (_, _, Some((bit, active, value))) => {
                params.push(("SRST_POLARITY", level(*active)));
                params.push(("SRST_VALUE", Param::Bits(value.clone())));
                inputs.push(("SRST", vec![*bit]));
                match (flop.enable.is_some(), flop.ce_over_srst) {
                    (false, _) => "$sdff",
                    (true, false) => "$sdffe",
                    (true, true) => "$sdffce",
                }
            }
            _ => {
                if flop.enable.is_some() {
                    "$dffe"
                } else {
                    "$dff"
                }
            }
        };
        if let Some((bit, active)) = flop.enable {
            params.push(("EN_POLARITY", level(active)));
            inputs.push(("EN", vec![bit]));
        }
        inputs.push(("D", flop.d));
        self.b.storage(Storage {
            kind,
            params,
            inputs,
            q: flop.q,
        });
    }

    /// A net nothing drives that is given a value at power-up keeps it:
    /// that value, a constant, as Yosys has it (`integer i` of an
    /// `initial`'s loop).
    pub(super) fn constants_kept(&mut self) {
        let mut driven: HashSet<BitRef> = HashSet::new();
        for cell in &self.b.module.instances {
            for conn in &cell.conns {
                if conn.dir == Some(creda_core::ir::Dir::Out)
                    || (!cell.kind.starts_with('$') && conn.dir.is_none())
                {
                    driven.extend(conn.bits.iter().copied());
                }
            }
        }
        for port in self
            .b
            .module
            .ports
            .iter()
            .filter(|port| port.dir != creda_core::ir::Dir::Out)
        {
            driven.extend(port.bits.iter().copied());
        }
        let mut drives = Vec::new();
        for net in self.b.module.nets.iter().filter(|net| net.public) {
            let Some(init) = &net.init else { continue };
            for (at, bit) in net.bits.iter().enumerate() {
                let start = init.bit(at as u32);
                if start.is_known() && !driven.contains(bit) && matches!(bit, BitRef::Wire(_)) {
                    driven.insert(*bit);
                    drives.push((BitRef::Const(start), *bit));
                }
            }
        }
        if !drives.is_empty() {
            let (values, bits): (Sig, Sig) = drives.into_iter().unzip();
            self.b.drive(values, bits);
        }
    }

    fn init_of(&self, bit: BitRef) -> Bit {
        for net in self.b.module.nets.iter().filter(|net| net.public) {
            if let (Some(init), Some(at)) =
                (&net.init, net.bits.iter().position(|each| *each == bit))
            {
                return init.bit(at as u32);
            }
        }
        Bit::X
    }
}

/// An `if` with an asynchronous control in a block on edges.
struct Reset<'a> {
    bit: BitRef,
    active: bool,
    cond: &'a Expr,
    then: Option<&'a Stmt>,
    otherwise: Option<&'a Stmt>,
}

/// A block of one statement and no declarations is that statement.
fn only(stmt: &Stmt) -> &Stmt {
    match &stmt.kind {
        StmtKind::Block { decls, stmts, .. } if decls.is_empty() && stmts.len() == 1 => {
            only(&stmts[0])
        }
        _ => stmt,
    }
}

/// A task's ports' directions, in order.
fn task_ports(sub: &ast::Subroutine) -> Vec<String> {
    let mut dirs = Vec::new();
    if let Some(list) = &sub.ports {
        let mut dir = "input".to_owned();
        for port in list {
            if let Some(given) = &port.dir {
                dir = given.clone();
            }
            dirs.push(dir.clone());
        }
    }
    for decl in &sub.decls {
        if let ItemKind::Decl(ast::Decl {
            kind: DeclKind::Port { dir, names, .. },
            ..
        }) = &decl.kind
        {
            dirs.extend(names.iter().map(|_| dir.clone()));
        }
    }
    dirs
}

/// Whether every value `pattern` matches is matched by one of `seen`.
fn covered(pattern: &Pattern64, seen: &[Pattern64], width: u32) -> bool {
    if seen.iter().any(|other| {
        other.care & !pattern.care == 0 && (other.value ^ pattern.value) & other.care == 0
    }) {
        return true;
    }
    let free: Vec<u32> = (0..width)
        .filter(|at| pattern.care & (1 << at) == 0)
        .collect();
    if free.len() > 16 {
        return false;
    }
    (0..1u64 << free.len()).all(|choice| {
        let mut value = pattern.value;
        for (index, at) in free.iter().enumerate() {
            if choice & (1 << index) != 0 {
                value |= 1 << at;
            }
        }
        seen.iter()
            .any(|other| (value ^ other.value) & other.care == 0)
    })
}

/// Patterns made fewer, as `opt_dff` makes them: one that another holds
/// gone; one that differs from another in one select only, that select
/// gone from it.
fn simplify(patterns: &mut BTreeSet<Pattern>) {
    loop {
        let list: Vec<Pattern> = patterns.iter().cloned().collect();
        let mut changed = false;
        'search: for p1 in &list {
            for p2 in &list {
                if p1 == p2 {
                    continue;
                }
                if p1
                    .iter()
                    .all(|(select, level)| p2.get(select) == Some(level))
                {
                    patterns.remove(p2);
                    changed = true;
                    break 'search;
                }
                if p1.keys().all(|select| p2.contains_key(select)) {
                    let differ: Vec<&BitRef> = p1
                        .iter()
                        .filter(|(select, level)| p2.get(select) != Some(level))
                        .map(|(select, _)| select)
                        .collect();
                    if differ.len() == 1 {
                        let mut fewer = p2.clone();
                        fewer.remove(differ[0]);
                        patterns.remove(p2);
                        patterns.insert(fewer);
                        changed = true;
                        break 'search;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
}
