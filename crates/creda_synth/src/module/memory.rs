//! Memories, as Yosys makes them with `scripts/elab.ys`: a read where its
//! value is used, at once, not on a clock (the same address read twice is
//! one port); a write on a block's clock, with its enable, address and
//! data each a choice the block makes, the later of a block's writes the
//! one that wins; contents given by an `initial` or by `$readmemh` and
//! `$readmemb`; all of a memory's ports one `$mem_v2`, as
//! `memory_collect` makes it.

use creda_core::ir::{BitRef, Param};
use creda_core::ops;
use creda_core::value::{Bit, Value};
use creda_verilog::Span;
use creda_verilog::ast::{Expr, ExprKind};

use std::collections::HashSet;

use creda_verilog::ast::{self, Event, ItemKind, Stmt, StmtKind, Timing};

use super::{Ctx, Entry, Made, Signal};
use crate::cells::{Sig, fit, value_of};

/// A memory being made.
pub(super) struct Memory {
    pub name: String,
    pub width: u32,
    /// Its words' range and sign.
    pub msb: i64,
    pub lsb: i64,
    pub signed: bool,
    /// The lowest index, and how many words.
    pub offset: i64,
    pub size: u32,
    /// The index declared first: where `$readmemh` starts.
    pub left: i64,
    pub right: i64,
    pub abits: u32,
    pub init: Value,
    /// Each read: its address, and its data.
    pub reads: Vec<(Sig, Sig)>,
    pub writes: Vec<Write>,
    /// A memory made registers, a word each, as Yosys's `mem2reg` makes
    /// one written where a memory cell cannot be: in a block with a reset
    /// that does not wait for the clock, or in one on levels.
    pub words: Option<Vec<Signal>>,
}

/// A write port: its clock and the level it is taken on, and its enable
/// (a bit for each data bit), address and data.
pub(super) struct Write {
    pub clock: (BitRef, bool),
    pub enable: Sig,
    pub address: Sig,
    pub data: Sig,
}

impl Ctx<'_, '_> {
    /// `reg [7:0] ram [0:15];`
    pub(super) fn declare_memory(
        &mut self,
        name: &str,
        word: (u32, bool, i64, i64),
        dims: &[creda_verilog::ast::Dim],
        span: Span,
    ) -> Made<()> {
        let [dim] = dims else {
            return self.fail(span, "a memory of more than one dimension is not taken");
        };
        let (left, right) = match dim {
            creda_verilog::ast::Dim::Range(left, right) => {
                (self.integer(left)?, self.integer(right)?)
            }
            creda_verilog::ast::Dim::Size(size) => (0, self.integer(size)? - 1),
        };
        let (low, high) = (left.min(right), left.max(right));
        // Made registers, its words are from 0 (or its lowest, if below),
        // as Yosys's `mem2reg` makes them: those below its range are
        // registers too, given values only where a write reaches them.
        let low = if self.registers.contains(name) {
            low.min(0)
        } else {
            low
        };
        let size =
            u32::try_from(high - low + 1).map_err(|_| self.file.at(span, "a memory too large"))?;
        if size > 1 << 24 {
            return self.fail(span, "a memory of more than 16M words is not taken");
        }
        let mut abits = 1;
        while (1i64 << abits) < high.max(size as i64 - 1) + 1 {
            abits += 1;
        }
        let (width, signed, msb, lsb) = word;
        let words = self.registers.contains(name).then(|| {
            (low..=high)
                .map(|at| self.new_signal(&format!("{name}[{at}]"), width, msb, lsb, signed))
                .collect()
        });
        let index = self.memories.len();
        self.memories.push(Memory {
            name: format!("{}{name}", self.prefix),
            width,
            msb,
            lsb,
            signed,
            offset: low,
            size,
            left,
            right,
            abits,
            init: Value::filled(size * width, Bit::X),
            reads: Vec::new(),
            writes: Vec::new(),
            words,
        });
        self.declare(name, Entry::Memory(index));
        Ok(())
    }

    /// The memory an expression names, if it names one.
    pub(super) fn memory_of(&self, expr: &Expr) -> Option<usize> {
        match &expr.kind {
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Memory(index)) => Some(index),
                _ => None,
            },
            _ => None,
        }
    }

    /// An address as the memory's ports take it.
    pub(super) fn address(&mut self, memory: usize, index: &Expr) -> Made<Sig> {
        let (width, signed) = self.shape(index)?;
        let sig = self.make(index, width, signed)?;
        Ok(fit(&sig, self.memories[memory].abits, signed))
    }

    /// `mem[addr]` read: its word, at once.
    pub(super) fn read_memory(&mut self, memory: usize, index: &Expr) -> Made<Sig> {
        let address = self.address(memory, index)?;
        // Made registers: the word at the address, chosen among them.
        if let Some(words) = self.memories[memory].words.clone() {
            let offset = self.memories[memory].offset;
            let width = self.memories[memory].width as usize;
            if let Some(at) = value_of(&address).and_then(|value| value.to_u64()) {
                let word = at as i64 - offset;
                return Ok(
                    match usize::try_from(word).ok().and_then(|word| words.get(word)) {
                        Some(signal) => self.read(signal),
                        None => vec![BitRef::Const(Bit::X); width],
                    },
                );
            }
            let mut arms = Vec::new();
            for (number, signal) in words.iter().enumerate() {
                let here = crate::cells::constant(&ops::from_i64(
                    address.len() as u32,
                    offset + number as i64,
                ));
                let chosen = self
                    .b
                    .binary("$eq", address.clone(), here, (false, false), 1)[0];
                arms.push((chosen, self.read(signal)));
            }
            return Ok(self.b.pmux(vec![BitRef::Const(Bit::X); width], arms));
        }
        if let Some((_, data)) = self.memories[memory]
            .reads
            .iter()
            .find(|(each, _)| *each == address)
        {
            return Ok(data.clone());
        }
        let width = self.memories[memory].width;
        let data = self.b.wires(width);
        self.memories[memory].reads.push((address, data.clone()));
        Ok(data)
    }

    /// The width and sign of a word of a memory.
    pub(super) fn word_shape(&self, memory: usize) -> (u32, bool) {
        let memory = &self.memories[memory];
        (memory.width, memory.signed)
    }

    /// A word's range, for a select of part of a word read.
    pub(super) fn word_range(&self, memory: usize) -> (i64, i64) {
        let memory = &self.memories[memory];
        (memory.msb, memory.lsb)
    }

    /// Contents given in an `initial`: the word at a constant address.
    pub(super) fn init_word(
        &mut self,
        memory: usize,
        address: &Sig,
        low: usize,
        data: &Sig,
        span: Span,
    ) -> Made<()> {
        let Some(at) = value_of(address).and_then(|value| value.to_u64()) else {
            return self.fail(
                span,
                "a memory given contents in an `initial` at an address that is not a constant",
            );
        };
        let memory = &mut self.memories[memory];
        let word = at as i64 - memory.offset;
        if word < 0 || word >= i64::from(memory.size) {
            return Ok(());
        }
        for (offset, bit) in data.iter().enumerate() {
            let BitRef::Const(bit) = bit else {
                return Err(self.file.at(
                    span,
                    "a memory given contents in an `initial` that are not constants",
                ));
            };
            let place = word as u32 * memory.width + (low + offset) as u32;
            memory.init.set_bit(place, *bit);
        }
        Ok(())
    }

    /// `$readmemh("file", mem [, start [, end]])` and `$readmemb`.
    pub(super) fn readmem(&mut self, name: &str, args: &[Option<Expr>], span: Span) -> Made<()> {
        let hex = name == "$readmemh";
        let (Some(Some(file)), Some(Some(target))) = (args.first(), args.get(1)) else {
            return self.fail(span, format!("`{name}` takes a file and a memory"));
        };
        let ExprKind::Str(path) = &file.kind else {
            return self.fail(
                file.span,
                format!("`{name}` reads a file named by a string"),
            );
        };
        let path = path.trim_matches('"').to_owned();
        let Some(memory) = self.memory_of(target) else {
            return self.fail(target.span, format!("`{name}` fills a memory"));
        };
        let Some(text) = (self.synth.read)(&path) else {
            return self.fail(
                file.span,
                format!("`{path}` cannot be read: give it with the sources"),
            );
        };
        let (left, right) = (self.memories[memory].left, self.memories[memory].right);
        let mut at = match args.get(2) {
            Some(Some(start)) => self.integer(start)?,
            _ => left,
        };
        let end = match args.get(3) {
            Some(Some(end)) => Some(self.integer(end)?),
            _ => None,
        };
        let step = match end {
            Some(end) if end < at => -1,
            Some(_) => 1,
            None if left <= right => 1,
            None => -1,
        };
        let width = self.memories[memory].width;
        for word in words(&text) {
            if let Some(address) = word.strip_prefix('@') {
                at = i64::from_str_radix(address, 16).map_err(|_| {
                    self.file
                        .at(span, format!("`{path}`: `{word}` is not an address"))
                })?;
                continue;
            }
            let value = digits(word, hex, width).ok_or_else(|| {
                self.file.at(
                    span,
                    format!(
                        "`{path}`: `{word}` is not a {} number",
                        if hex { "hex" } else { "binary" }
                    ),
                )
            })?;
            let memory_ = &mut self.memories[memory];
            let index = at - memory_.offset;
            if index >= 0 && index < i64::from(memory_.size) {
                for bit in 0..width {
                    memory_
                        .init
                        .set_bit(index as u32 * width + bit, value.bit(bit));
                }
            }
            if end == Some(at) {
                break;
            }
            at += step;
        }
        // Made registers: each word's value at power-up.
        if let Some(words) = self.memories[memory].words.clone() {
            let init = self.memories[memory].init.clone();
            for (number, signal) in words.iter().enumerate() {
                let bits: Vec<Bit> = (0..width)
                    .map(|bit| init.bit(number as u32 * width + bit))
                    .collect();
                self.set_init(&signal.bits, &Value::from_bits(bits));
            }
        }
        Ok(())
    }

    /// Every memory made a `$mem_v2`.
    pub(super) fn emit_memories(&mut self) {
        let memories = std::mem::take(&mut self.memories);
        for memory in memories.into_iter().filter(|memory| memory.words.is_none()) {
            let width = memory.width as usize;
            let reads = memory.reads.len();
            let writes = memory.writes.len();
            let bits = |count: usize, bit: Bit| Param::Bits(Value::filled(count as u32, bit));
            let number = |value: u64| Param::Bits(Value::from_u64(32, value));
            let mut priority = Value::filled((writes * writes).max(1) as u32, Bit::Zero);
            for later in 0..writes {
                for earlier in 0..later {
                    priority.set_bit((later * writes + earlier) as u32, Bit::One);
                }
            }
            let mut polarity = Value::filled(writes.max(1) as u32, Bit::Zero);
            for (port, write) in memory.writes.iter().enumerate() {
                polarity.set_bit(
                    port as u32,
                    if write.clock.1 { Bit::One } else { Bit::Zero },
                );
            }
            let one = |count: usize| count.max(1);
            let params = vec![
                ("MEMID", Param::Str(format!("\\{}", memory.name))),
                ("SIZE", number(u64::from(memory.size))),
                ("OFFSET", Param::Bits(ops::from_i64(32, memory.offset))),
                ("ABITS", number(u64::from(memory.abits))),
                ("WIDTH", number(width as u64)),
                ("INIT", Param::Bits(memory.init.clone())),
                ("RD_PORTS", number(reads as u64)),
                ("RD_CLK_ENABLE", bits(one(reads), Bit::Zero)),
                ("RD_CLK_POLARITY", bits(one(reads), Bit::Zero)),
                ("RD_TRANSPARENCY_MASK", bits(one(reads * writes), Bit::Zero)),
                ("RD_COLLISION_X_MASK", bits(one(reads * writes), Bit::Zero)),
                ("RD_WIDE_CONTINUATION", bits(one(reads), Bit::Zero)),
                ("RD_CE_OVER_SRST", bits(one(reads), Bit::Zero)),
                ("RD_ARST_VALUE", bits(one(reads * width), Bit::X)),
                ("RD_SRST_VALUE", bits(one(reads * width), Bit::X)),
                ("RD_INIT_VALUE", bits(one(reads * width), Bit::X)),
                ("WR_PORTS", number(writes as u64)),
                (
                    "WR_CLK_ENABLE",
                    bits(one(writes), if writes == 0 { Bit::Zero } else { Bit::One }),
                ),
                ("WR_CLK_POLARITY", Param::Bits(polarity)),
                ("WR_PRIORITY_MASK", Param::Bits(priority)),
                ("WR_WIDE_CONTINUATION", bits(one(writes), Bit::Zero)),
            ];
            let zero = BitRef::Const(Bit::Zero);
            let one_bit = BitRef::Const(Bit::One);
            let mut rd_addr = Vec::new();
            let mut rd_data = Vec::new();
            for (address, data) in &memory.reads {
                rd_addr.extend(address.iter().copied());
                rd_data.extend(data.iter().copied());
            }
            let (mut wr_clk, mut wr_en, mut wr_addr, mut wr_data) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for write in &memory.writes {
                wr_clk.push(write.clock.0);
                wr_en.extend(write.enable.iter().copied());
                wr_addr.extend(write.address.iter().copied());
                wr_data.extend(write.data.iter().copied());
            }
            let inputs = vec![
                ("RD_CLK", vec![zero; reads]),
                ("RD_EN", vec![one_bit; reads]),
                ("RD_ARST", vec![zero; reads]),
                ("RD_SRST", vec![zero; reads]),
                ("RD_ADDR", rd_addr),
                ("WR_CLK", wr_clk),
                ("WR_EN", wr_en),
                ("WR_ADDR", wr_addr),
                ("WR_DATA", wr_data),
            ];
            self.b.memory(params, inputs, rd_data);
        }
    }
}

/// The words of a `$readmemh` file: comments left out.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return out;
        }
        if let Some(after) = rest.strip_prefix("//") {
            rest = after.split_once('\n').map_or("", |(_, more)| more);
            continue;
        }
        if let Some(after) = rest.strip_prefix("/*") {
            rest = after.split_once("*/").map_or("", |(_, more)| more);
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || rest.starts_with("//") || c == '/')
            .unwrap_or(rest.len());
        let end = end.max(1);
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
}

/// A word of a `$readmemh` (hex) or `$readmemb` file, at `width` bits.
fn digits(word: &str, hex: bool, width: u32) -> Option<Value> {
    let per = if hex { 4 } else { 1 };
    let mut bits = Vec::new();
    for c in word.chars().rev().filter(|c| *c != '_') {
        let group: Vec<Bit> = match c.to_ascii_lowercase() {
            'x' => vec![Bit::X; per],
            'z' | '?' => vec![Bit::Z; per],
            c => {
                let digit = c.to_digit(if hex { 16 } else { 2 })?;
                (0..per)
                    .map(|bit| {
                        if digit >> bit & 1 == 1 {
                            Bit::One
                        } else {
                            Bit::Zero
                        }
                    })
                    .collect()
            }
        };
        bits.extend(group);
    }
    bits.resize(width as usize, Bit::Zero);
    Some(Value::from_bits(bits))
}

/// The names given values in blocks that a memory cell cannot be written
/// from: on more than one edge (a reset that does not wait), or on levels.
/// A memory of one of those names is made registers.
pub(super) fn written_where_cells_are_not(items: &[ast::Item]) -> HashSet<String> {
    let mut names = HashSet::new();
    for item in items {
        match &item.kind {
            ItemKind::Process { keyword, stmt } => {
                let edges = match &stmt.kind {
                    StmtKind::Timed {
                        timing: Timing::Event(Event::List(list)),
                        ..
                    } => list.iter().filter(|each| each.edge.is_some()).count(),
                    _ => 0,
                };
                let levels = matches!(keyword.as_str(), "always" | "always_comb" | "always_latch")
                    && edges == 0;
                if edges > 1 || levels {
                    given(stmt, &mut names);
                }
            }
            ItemKind::Generate(inner) => names.extend(written_where_cells_are_not(inner)),
            ItemKind::GenBlock(block) => names.extend(written_where_cells_are_not(&block.items)),
            _ => {}
        }
    }
    names
}

/// The names a statement gives values to, as `m` of `m[a] <= d`.
fn given(stmt: &Stmt, names: &mut HashSet<String>) {
    fn target(expr: &Expr, names: &mut HashSet<String>) {
        match &expr.kind {
            ExprKind::Name(name) => {
                names.insert(name.clone());
            }
            ExprKind::Index(base, _) | ExprKind::Range(base, ..) | ExprKind::Paren(base) => {
                target(base, names)
            }
            ExprKind::Concat(parts) => parts.iter().for_each(|part| target(part, names)),
            _ => {}
        }
    }
    fn maybe(inner: &Option<Box<Stmt>>, names: &mut HashSet<String>) {
        if let Some(inner) = inner {
            given(inner, names);
        }
    }
    match &stmt.kind {
        StmtKind::Block { stmts, .. } => stmts.iter().for_each(|inner| given(inner, names)),
        StmtKind::Assign { lhs, .. } => target(lhs, names),
        StmtKind::Step { target: lhs, .. } => target(lhs, names),
        StmtKind::If {
            then, otherwise, ..
        } => {
            maybe(then, names);
            if let Some(otherwise) = otherwise {
                maybe(otherwise, names);
            }
        }
        StmtKind::Case { items, .. } => items
            .iter()
            .filter_map(|item| item.stmt.as_ref())
            .for_each(|inner| given(inner, names)),
        StmtKind::For {
            init, step, body, ..
        } => {
            init.iter()
                .chain(step)
                .for_each(|inner| given(inner, names));
            maybe(body, names);
        }
        StmtKind::While { body, .. }
        | StmtKind::Repeat { body, .. }
        | StmtKind::DoWhile { body, .. }
        | StmtKind::Forever(body) => maybe(body, names),
        StmtKind::Timed { stmt: inner, .. } | StmtKind::Wait { stmt: inner, .. } => {
            maybe(inner, names)
        }
        _ => {}
    }
}
