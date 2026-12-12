//! A design in Verilog brought in as drawings that keep its hierarchy,
//! down to cells of the library.
//!
//! The input is the netlist Yosys writes of the design (`write_json`)
//! after `proc`, `opt`, `wreduce`, `pmuxtree` and `memory -nomap`, with
//! its modules kept apart, not flattened. Each module of it becomes a
//! module of the project:
//!
//!   * its instances of other modules stay instances;
//!   * its own logic, the cells Yosys made of it, becomes blocks of the
//!     library: a gate, a `mux`, a `reg`, an `eq`, a `ram` and so on, one
//!     for each cell, or a few for one (a shift by a signal is a barrel
//!     of `mux`es);
//!   * where a module has both, its own logic goes into a module of its
//!     own, `<module>_glue`, placed beside its instances, so a level reads
//!     as its parts.
//!
//! What cannot be drawn is left to be brought in as a Verilog block, and
//! said why: a black box (a macro), state the design gives a value at
//! power-up (a `reg` or `ram` of the library starts unknown, as hardware
//! does), or a cell the library has no block for.
//!
//! Widths follow Yosys's rules: an operand is extended, by its sign if it
//! is signed, or cut to the width the operation is done at, and a result
//! narrower than the cell's output leaves the bits above it 0. A bit of
//! a connection that is a slice, a mix of nets or a constant comes in
//! through `slice`, `join` and `const` blocks.
//!
//! A module Yosys made more than one copy of, for different parameter
//! values, becomes one module for each set of values: `<module>_1`,
//! `<module>_2`. One used with one set keeps its name.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use indexmap::IndexMap;
use serde::Deserialize;

use crate::expr::Expr;

mod repeats;
use crate::model::{Dir, Instance, Module, Net, Port, Show, Side};

/// The widest constant a block's parameter holds.
const MAX_VALUE: usize = 64;
/// The most inputs a `join` takes.
const MAX_JOIN: usize = 8;

/// What the design came to.
#[derive(Debug, Default)]
pub struct Converted {
    /// The top module's name in the project.
    pub top: String,
    /// The modules drawn, in the order they were made.
    pub modules: Vec<Module>,
    /// What is to be brought in as Verilog blocks.
    pub blocks: Vec<Block>,
    /// How many cells of Yosys's became blocks of the library.
    pub cells: usize,
    /// What was found more than once and made one module: a line for each.
    pub repeats: Vec<String>,
}

/// A module to be brought in as a Verilog block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Its name in the project.
    pub name: String,
    /// The Verilog module it is.
    pub module: String,
    /// The values its parameters are to have, as Verilog writes them.
    pub params: Vec<(String, String)>,
    /// The Verilog modules it places, at any depth: their sources come
    /// with its own.
    pub under: Vec<String>,
    /// Why it is not drawn.
    pub why: String,
}

// ---- Yosys's JSON ----

#[derive(Deserialize)]
struct JsonDesign {
    modules: IndexMap<String, JsonModule>,
}

#[derive(Deserialize, Clone, Default)]
struct JsonModule {
    #[serde(default)]
    attributes: IndexMap<String, Text>,
    #[serde(default)]
    parameter_default_values: IndexMap<String, Text>,
    #[serde(default)]
    ports: IndexMap<String, JsonPort>,
    #[serde(default)]
    cells: IndexMap<String, JsonCell>,
    #[serde(default)]
    netnames: IndexMap<String, JsonNet>,
}

#[derive(Deserialize, Clone, Default)]
struct JsonPort {
    direction: String,
    bits: Vec<JsonBit>,
}

#[derive(Deserialize, Clone, Default)]
struct JsonCell {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: IndexMap<String, Text>,
    #[serde(default)]
    port_directions: IndexMap<String, String>,
    #[serde(default)]
    connections: IndexMap<String, Vec<JsonBit>>,
}

#[derive(Deserialize, Clone, Default)]
struct JsonNet {
    bits: Vec<JsonBit>,
    #[serde(default)]
    attributes: IndexMap<String, Text>,
}

#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum JsonBit {
    Id(u64),
    Const(String),
}

#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Text {
    Number(i64),
    Text(String),
}

impl Text {
    fn text(&self) -> String {
        match self {
            Text::Number(number) => format!("{number:b}"),
            Text::Text(text) => text.clone(),
        }
    }
}

/// A bit of a connection: a net's, or a constant. An x or z is read as 0.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
enum Bit {
    Net(u64),
    Zero,
    One,
    X,
}

fn bits(json: &[JsonBit]) -> Vec<Bit> {
    json.iter()
        .map(|bit| match bit {
            JsonBit::Id(id) => Bit::Net(*id),
            JsonBit::Const(c) if c == "0" => Bit::Zero,
            JsonBit::Const(c) if c == "1" => Bit::One,
            JsonBit::Const(_) => Bit::X,
        })
        .collect()
}

/// A parameter as bits, low first: a string of binary digits (x and z
/// read as 0), or a number.
fn param_bits(text: &Text, width: usize) -> Vec<bool> {
    let text = text.text();
    let digits: Vec<bool> = text.chars().rev().map(|c| c == '1').collect();
    (0..width).map(|i| digits.get(i).copied().unwrap_or(false)).collect()
}

fn param_num(params: &IndexMap<String, Text>, name: &str) -> Result<u64, String> {
    match params.get(name) {
        None => Ok(0),
        Some(Text::Number(number)) => Ok(*number as u64),
        Some(Text::Text(text)) if !text.is_empty() && text.chars().all(|c| "01xz".contains(c)) => {
            let bits = param_bits(&Text::Text(text.clone()), 64);
            Ok(bits.iter().enumerate().map(|(i, b)| u64::from(*b) << i).sum())
        }
        Some(Text::Text(text)) => Err(format!("parameter {name} is `{text}`, not a number")),
    }
}

/// A Yosys parameter value as Verilog writes it: a number, or a string.
fn verilog_value(text: &Text) -> String {
    match text {
        Text::Number(number) => number.to_string(),
        Text::Text(text) => {
            let is_bits = |s: &str| !s.is_empty() && s.chars().all(|c| "01xz".contains(c));
            if is_bits(text) {
                let value: u128 = text
                    .chars()
                    .fold(0, |acc, c| (acc << 1) | u128::from(c == '1'));
                return value.to_string();
            }
            // Yosys writes a string that would read as bits with a space after it.
            let text = match text.strip_suffix(' ') {
                Some(stripped) if is_bits(stripped) => stripped,
                _ => text,
            };
            format!("\"{text}\"")
        }
    }
}

/// The module a Yosys module is a copy of: UART for `$paramod\UART\P=1`
/// and for `$paramod$<hash>\UART`.
fn base_name(name: &str) -> &str {
    match name.strip_prefix("$paramod") {
        Some(rest) => rest.split('\\').nth(1).unwrap_or(rest),
        None => name.trim_start_matches('\\'),
    }
}

/// A name a port, a net or an instance may have: letters, digits and `_`.
fn plain(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim_start_matches('\\').chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_owned();
    match out.chars().next() {
        None => "n".to_owned(),
        Some(c) if c.is_ascii_digit() => format!("n{out}"),
        Some(_) => out,
    }
}

// ---- what a module is made of, before it is drawn ----

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum PinDir {
    In,
    Out,
}

#[derive(Clone, Debug)]
struct Pin {
    name: String,
    dir: PinDir,
    bits: Vec<Bit>,
}

/// One instance to be placed: of a block of the library or of a module.
#[derive(Clone, Debug)]
struct Item {
    name: String,
    of: String,
    params: BTreeMap<String, u64>,
    pins: Vec<Pin>,
    note: String,
    /// A cell of the library: every input is driven, an x as 0. A
    /// module's or a Verilog block's input with only x on it is left open.
    library: bool,
}

/// A cell the library has no block for, or one that cannot be drawn.
#[derive(Debug)]
struct Unmapped(String);

// ---- Yosys's cells as the library's ----

struct Mapper {
    items: Vec<Item>,
    next: u64,
    names: HashSet<String>,
}

impl Mapper {
    fn new(first_free: u64) -> Self {
        Mapper {
            items: Vec::new(),
            next: first_free,
            names: HashSet::new(),
        }
    }

    fn fresh(&mut self, n: usize) -> Vec<Bit> {
        let out = (0..n as u64).map(|i| Bit::Net(self.next + i)).collect();
        self.next += n as u64;
        out
    }

    fn name(&mut self, base: &str) -> String {
        let base = plain(base);
        let mut out = base.clone();
        let mut k = 2;
        while !self.names.insert(out.clone()) {
            out = format!("{base}_{k}");
            k += 1;
        }
        out
    }

    fn add(&mut self, base: &str, of: &str, params: &[(&str, u64)], ins: Vec<(&str, Vec<Bit>)>, outs: Vec<(&str, Vec<Bit>)>) {
        let name = self.name(base);
        let mut pins: Vec<Pin> = ins
            .into_iter()
            .map(|(pin, bits)| Pin { name: pin.to_owned(), dir: PinDir::In, bits })
            .collect();
        pins.extend(outs.into_iter().map(|(pin, bits)| Pin { name: pin.to_owned(), dir: PinDir::Out, bits }));
        self.items.push(Item {
            name,
            of: of.to_owned(),
            params: params.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect(),
            pins,
            note: String::new(),
            library: true,
        });
    }

    /// bits made `width` wide: cut, or extended with 0 or with the sign.
    fn fit(bits: &[Bit], width: usize, signed: bool) -> Vec<Bit> {
        if bits.len() >= width {
            return bits[..width].to_vec();
        }
        let fill = match bits.last() {
            Some(last) if signed => *last,
            _ => Bit::Zero,
        };
        let mut out = bits.to_vec();
        out.resize(width, fill);
        out
    }

    /// The bits of `y` a result of `n` bits goes on; those above it, 0.
    fn result(&mut self, base: &str, y: &[Bit], n: usize) -> Vec<Bit> {
        if y.len() > n && y[n..].iter().any(|b| matches!(b, Bit::Net(_))) {
            let above = y[n..].to_vec();
            self.add(&format!("{base}_zero"), "const", &[("WIDTH", above.len() as u64), ("VALUE", 0)], vec![], vec![("Y", above)]);
        }
        y[..n.min(y.len())].to_vec()
    }

    /// One bit: whether any of these is 1.
    fn any(&mut self, base: &str, bits: &[Bit]) -> Vec<Bit> {
        if bits.len() == 1 {
            return bits.to_vec();
        }
        let y = self.fresh(1);
        self.add(&format!("{base}_any"), "reduce_or", &[("WIDTH", bits.len() as u64)], vec![("A", bits.to_vec())], vec![("Y", y.clone())]);
        y
    }

    fn high(&mut self, base: &str, bits: &[Bit], polarity: bool) -> Vec<Bit> {
        if polarity {
            return bits.to_vec();
        }
        let y = self.fresh(bits.len());
        self.add(&format!("{base}_inv"), "not", &[("WIDTH", bits.len() as u64)], vec![("A", bits.to_vec())], vec![("Y", y.clone())]);
        y
    }

    fn cell(&mut self, name: &str, cell: &JsonCell) -> Result<(), Unmapped> {
        let p = &cell.parameters;
        let num = |key: &str| param_num(p, key).map_err(Unmapped);
        let pin = |key: &str| cell.connections.get(key).map(|b| bits(b)).unwrap_or_default();
        let (a, b, y) = (pin("A"), pin("B"), pin("Y"));
        let sa = num("A_SIGNED")? != 0;
        let sb = num("B_SIGNED")? != 0;
        let w = y.len();
        let base = name;
        let kind = cell.kind.as_str();
        match kind {
            "$and" | "$or" | "$xor" | "$xnor" => {
                let of = &kind[1..];
                let s = sa && sb;
                self.add(base, of, &[("WIDTH", w as u64)], vec![("A", Self::fit(&a, w, s)), ("B", Self::fit(&b, w, s))], vec![("Y", y)]);
            }
            "$not" | "$pos" | "$neg" => {
                let of = match kind {
                    "$not" => "not",
                    "$pos" => "buf",
                    _ => "neg",
                };
                self.add(base, of, &[("WIDTH", w as u64)], vec![("A", Self::fit(&a, w, sa))], vec![("Y", y)]);
            }
            "$add" | "$sub" => {
                let s = sa && sb;
                self.add(base, &kind[1..], &[("WIDTH", w as u64)], vec![("A", Self::fit(&a, w, s)), ("B", Self::fit(&b, w, s))], vec![("Y", y)]);
            }
            "$mul" => {
                let s = sa && sb;
                let mut out = y;
                out.extend(self.fresh(w));
                self.add(base, "mul", &[("WIDTH", w as u64), ("SIGNED", 0)], vec![("A", Self::fit(&a, w, s)), ("B", Self::fit(&b, w, s))], vec![("Y", out)]);
            }
            "$eq" | "$ne" | "$eqx" | "$nex" | "$lt" | "$le" | "$gt" | "$ge" => {
                let s = sa && sb;
                let n = a.len().max(b.len());
                let (mut x, mut z) = (Self::fit(&a, n, s), Self::fit(&b, n, s));
                let of = match kind {
                    "$eq" | "$eqx" => "eq",
                    "$ne" | "$nex" => "ne",
                    "$lt" | "$gt" => "lt",
                    _ => "le",
                };
                if matches!(kind, "$gt" | "$ge") {
                    std::mem::swap(&mut x, &mut z);
                }
                let out = self.result(base, &y, 1);
                if of == "lt" || of == "le" {
                    self.add(base, of, &[("WIDTH", n as u64), ("SIGNED", u64::from(s))], vec![("A", x), ("B", z)], vec![("Y", out)]);
                } else {
                    self.add(base, of, &[("WIDTH", n as u64)], vec![("A", x), ("B", z)], vec![("Y", out)]);
                }
            }
            "$reduce_and" | "$reduce_or" | "$reduce_bool" | "$reduce_xor" | "$reduce_xnor" => {
                let of = match kind {
                    "$reduce_and" => "reduce_and",
                    "$reduce_or" | "$reduce_bool" => "reduce_or",
                    _ => "reduce_xor",
                };
                let out = self.result(base, &y, 1);
                if kind == "$reduce_xnor" {
                    let r = self.fresh(1);
                    self.add(base, of, &[("WIDTH", a.len() as u64)], vec![("A", a)], vec![("Y", r.clone())]);
                    self.add(&format!("{base}_n"), "not", &[("WIDTH", 1)], vec![("A", r)], vec![("Y", out)]);
                } else if a.len() == 1 {
                    self.add(base, "buf", &[("WIDTH", 1)], vec![("A", a)], vec![("Y", out)]);
                } else {
                    self.add(base, of, &[("WIDTH", a.len() as u64)], vec![("A", a)], vec![("Y", out)]);
                }
            }
            "$logic_not" => {
                let any = self.any(base, &a);
                let out = self.result(base, &y, 1);
                self.add(base, "not", &[("WIDTH", 1)], vec![("A", any)], vec![("Y", out)]);
            }
            "$logic_and" | "$logic_or" => {
                let of = if kind == "$logic_and" { "and" } else { "or" };
                let x = self.any(&format!("{base}_a"), &a);
                let z = self.any(&format!("{base}_b"), &b);
                let out = self.result(base, &y, 1);
                self.add(base, of, &[("WIDTH", 1)], vec![("A", x), ("B", z)], vec![("Y", out)]);
            }
            "$mux" => {
                self.add(base, "mux", &[("WIDTH", w as u64), ("INPUTS", 2)], vec![("A", a), ("B", b), ("S", pin("S"))], vec![("Y", y)]);
            }
            "$shl" | "$sshl" | "$shr" | "$sshr" | "$shift" | "$shiftx" => self.shift(base, kind, &a, &b, &y, sa, sb),
            "$dff" | "$dffe" | "$adff" | "$adffe" | "$sdff" | "$sdffe" | "$sdffce" => self.flop(base, kind, cell)?,
            "$dlatch" => {
                let en = self.high(&format!("{base}_en"), &pin("EN"), num("EN_POLARITY")? != 0);
                let d = pin("D");
                self.add(base, "latch", &[("WIDTH", d.len() as u64)], vec![("D", d), ("EN", en)], vec![("Q", pin("Q"))]);
            }
            "$mem_v2" => self.memory(base, cell)?,
            // What flatten keeps of the levels it took away: no logic.
            "$scopeinfo" => {}
            other => return Err(Unmapped(format!("cell `{name}` is a `{other}`, which the library has no block for"))),
        }
        Ok(())
    }

    /// x shifted by `amount` (unsigned, low bit first): a 2-input `mux`
    /// for each bit of it; the bits that shift by the width or more, all
    /// at once.
    fn barrel(&mut self, base: &str, mut x: Vec<Bit>, amount: &[Bit], left: bool, fill: Bit) -> Vec<Bit> {
        let w = x.len();
        for (i, s) in amount.iter().enumerate() {
            let step = if i < 40 { 1usize << i } else { w };
            if step >= w {
                let rest = self.any(&format!("{base}_far"), &amount[i..]);
                let y = self.fresh(w);
                self.add(&format!("{base}_far"), "mux", &[("WIDTH", w as u64), ("INPUTS", 2)], vec![("A", x), ("B", vec![fill; w]), ("S", rest)], vec![("Y", y.clone())]);
                return y;
            }
            let moved: Vec<Bit> = if left {
                std::iter::repeat_n(Bit::Zero, step).chain(x[..w - step].iter().copied()).collect()
            } else {
                x[step..].iter().copied().chain(std::iter::repeat_n(fill, step)).collect()
            };
            let y = self.fresh(w);
            self.add(&format!("{base}_by{step}"), "mux", &[("WIDTH", w as u64), ("INPUTS", 2)], vec![("A", x), ("B", moved), ("S", vec![*s])], vec![("Y", y.clone())]);
            x = y;
        }
        x
    }

    #[allow(clippy::too_many_arguments)]
    fn shift(&mut self, base: &str, kind: &str, a: &[Bit], b: &[Bit], y: &[Bit], sa: bool, sb: bool) {
        let left = matches!(kind, "$shl" | "$sshl");
        let w = a.len().max(y.len());
        let (x, fill) = if kind == "$shiftx" {
            (Self::fit(a, w, false), Bit::Zero)
        } else {
            let x = Self::fit(a, w, sa);
            let fill = if kind == "$sshr" && sa { *x.last().unwrap_or(&Bit::Zero) } else { Bit::Zero };
            (x, fill)
        };
        let x = if matches!(kind, "$shift" | "$shiftx") && sb && !b.is_empty() {
            // Right by B, or left by -B when B is below zero.
            let right = self.barrel(&format!("{base}_r"), x.clone(), b, false, fill);
            let minus = self.fresh(b.len());
            self.add(&format!("{base}_neg"), "neg", &[("WIDTH", b.len() as u64)], vec![("A", b.to_vec())], vec![("Y", minus.clone())]);
            let lft = self.barrel(&format!("{base}_l"), x, &minus, true, Bit::Zero);
            let out = self.fresh(w);
            self.add(&format!("{base}_dir"), "mux", &[("WIDTH", w as u64), ("INPUTS", 2)], vec![("A", right), ("B", lft), ("S", vec![*b.last().expect("not empty")])], vec![("Y", out.clone())]);
            out
        } else {
            self.barrel(base, x, b, left, fill)
        };
        let n = y.len();
        self.add(base, "buf", &[("WIDTH", n as u64)], vec![("A", x[..n].to_vec())], vec![("Y", y.to_vec())]);
    }

    fn flop(&mut self, base: &str, kind: &str, cell: &JsonCell) -> Result<(), Unmapped> {
        let p = &cell.parameters;
        let num = |key: &str| param_num(p, key).map_err(Unmapped);
        let pin = |key: &str| cell.connections.get(key).map(|b| bits(b)).unwrap_or_default();
        let (d, q) = (pin("D"), pin("Q"));
        let w = d.len();
        let mut ins: Vec<(&str, Vec<Bit>)> = vec![("CLK", pin("CLK"))];
        let mut params: Vec<(&str, u64)> = vec![("FALLING", u64::from(num("CLK_POLARITY")? == 0))];
        let mut value: Option<Vec<bool>> = None;
        match kind {
            "$adff" | "$adffe" => {
                let rst = self.high(&format!("{base}_rst"), &pin("ARST"), num("ARST_POLARITY")? != 0);
                ins.push(("RST", rst));
                params.push(("ASYNC", 1));
                value = Some(param_bits(p.get("ARST_VALUE").unwrap_or(&Text::Number(0)), w));
            }
            "$sdff" | "$sdffe" | "$sdffce" => {
                let mut rst = self.high(&format!("{base}_rst"), &pin("SRST"), num("SRST_POLARITY")? != 0);
                if kind == "$sdffce" {
                    // The reset waits for the enable, as the clock enable does.
                    let en = self.high(&format!("{base}_en"), &pin("EN"), num("EN_POLARITY")? != 0);
                    let both = self.fresh(1);
                    self.add(&format!("{base}_rst_en"), "and", &[("WIDTH", 1)], vec![("A", rst), ("B", en)], vec![("Y", both.clone())]);
                    rst = both;
                }
                ins.push(("RST", rst));
                params.push(("ASYNC", 0));
                value = Some(param_bits(p.get("SRST_VALUE").unwrap_or(&Text::Number(0)), w));
            }
            _ => {}
        }
        if matches!(kind, "$dffe" | "$adffe" | "$sdffe" | "$sdffce") {
            let en = self.high(&format!("{base}_en"), &pin("EN"), num("EN_POLARITY")? != 0);
            ins.push(("EN", en));
        }
        // A reset value of more than 64 bits that is not 0 above them: a
        // register for each 64.
        let split = value.as_ref().is_some_and(|v| w > MAX_VALUE && v[MAX_VALUE..].iter().any(|b| *b));
        let chunks: Vec<(usize, usize)> = if split {
            (0..w).step_by(MAX_VALUE).map(|off| (off, MAX_VALUE.min(w - off))).collect()
        } else {
            vec![(0, w)]
        };
        for (off, n) in chunks.iter().copied() {
            let mut pp = params.clone();
            pp.push(("WIDTH", n as u64));
            if let Some(v) = &value {
                let reset: u64 = v[off..off + n].iter().take(MAX_VALUE).enumerate().map(|(i, b)| u64::from(*b) << i).sum();
                pp.push(("RESET_VALUE", reset));
            }
            let mut ii = ins.clone();
            ii.push(("D", d[off..off + n].to_vec()));
            let name = if chunks.len() == 1 { base.to_owned() } else { format!("{base}_{off}") };
            self.add(&name, "reg", &pp, ii, vec![("Q", q[off..off + n].to_vec())]);
        }
        Ok(())
    }

    /// A memory of one write port and one or two read ports: a `ram`
    /// read at once, and for a read on the clock a `reg` after it, with
    /// the port's enable: it sees the word from before a write at the
    /// same edge, as Yosys's does.
    fn memory(&mut self, base: &str, cell: &JsonCell) -> Result<(), Unmapped> {
        let p = &cell.parameters;
        let num = |key: &str| param_num(p, key).map_err(Unmapped);
        let pin = |key: &str| cell.connections.get(key).map(|b| bits(b)).unwrap_or_default();
        let (width, abits) = (num("WIDTH")? as usize, num("ABITS")? as usize);
        let (size, offset) = (num("SIZE")?, num("OFFSET")?);
        let (nr, nw) = (num("RD_PORTS")? as usize, num("WR_PORTS")? as usize);
        let no = |why: &str| Err(Unmapped(format!("memory `{base}`: {why}")));
        if nw != 1 || !(1..=2).contains(&nr) || offset != 0 || size > (1u64 << abits.min(63)) {
            return no(&format!("{nr} read and {nw} write ports"));
        }
        let rd_clk_en = param_bits(p.get("RD_CLK_ENABLE").unwrap_or(&Text::Number(0)), nr);
        if rd_clk_en.iter().any(|b| *b != rd_clk_en[0]) {
            return no("read ports of both kinds");
        }
        let clocked = rd_clk_en[0];
        if clocked {
            for reset in ["RD_SRST", "RD_ARST"] {
                if pin(reset).iter().any(|b| matches!(b, Bit::One | Bit::Net(_))) {
                    return no("a read port that resets");
                }
            }
            if num("RD_CLK_POLARITY")? & 1 != 1 || num("WR_CLK_POLARITY")? & 1 != 1 {
                return no("on the falling edge");
            }
            if pin("RD_CLK").first() != pin("WR_CLK").first() {
                return no("read and write on two clocks");
            }
            if param_bits(p.get("RD_TRANSPARENCY_MASK").unwrap_or(&Text::Number(0)), nr).iter().any(|b| *b) {
                return no("a read port that sees the write");
            }
        }
        let we = pin("WR_EN");
        if we.iter().any(|b| *b != we[0]) {
            return no("writes part of a word");
        }
        let (raddr, rdata) = (pin("RD_ADDR"), pin("RD_DATA"));
        let mut ins = vec![
            ("CLK", pin("WR_CLK")[..1].to_vec()),
            ("WE", we[..1].to_vec()),
            ("WADDR", pin("WR_ADDR")[..abits].to_vec()),
            ("WDATA", pin("WR_DATA")[..width].to_vec()),
            ("RADDR", raddr[..abits].to_vec()),
        ];
        if nr == 2 {
            ins.push(("RADDR2", raddr[abits..2 * abits].to_vec()));
        }
        let ports: Vec<Vec<Bit>> = (0..nr).map(|i| rdata[i * width..(i + 1) * width].to_vec()).collect();
        let now: Vec<Vec<Bit>> = (0..nr).map(|i| if clocked { self.fresh(width) } else { ports[i].clone() }).collect();
        let second = if nr == 2 { now[1].clone() } else { self.fresh(width) };
        self.add(base, "ram", &[("WIDTH", width as u64), ("ADDR_WIDTH", abits as u64), ("READ", 0)], ins, vec![("RDATA", now[0].clone()), ("RDATA2", second)]);
        if clocked {
            let clk = pin("RD_CLK");
            let en = pin("RD_EN");
            for i in 0..nr {
                let mut rins = vec![("CLK", vec![clk[i]]), ("D", now[i].clone())];
                if en.get(i) != Some(&Bit::One) {
                    rins.push(("EN", vec![en[i]]));
                }
                self.add(&format!("{base}_rd{i}"), "reg", &[("WIDTH", width as u64), ("FALLING", 0)], rins, vec![("Q", ports[i].clone())]);
            }
        }
        Ok(())
    }
}

// ---- a module drawn: its nets and the slices, joins and constants between them ----

/// A run of bits, low first: of one source, or a constant.
enum Run {
    Net { src: String, width: usize, off: usize, n: usize },
    Const { value: u64, n: usize },
}

struct Builder {
    module: Module,
    ids: HashSet<String>,
    /// The names of its ports and nets.
    names: HashSet<String>,
    helpers: Vec<Instance>,
    counter: HashMap<&'static str, usize>,
    /// Every net bit's source: (port or net ID, its width, the bit's place).
    driver: HashMap<u64, (String, usize, usize)>,
}

impl Builder {
    fn ident(&mut self, prefix: char, name: &str) -> String {
        let tail: String = name.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let tail = if tail.is_empty() { "x".to_owned() } else { tail };
        let stem = format!("{prefix}_{tail}");
        let mut out = stem.clone();
        let mut k = 2;
        while !self.ids.insert(out.clone()) {
            out = format!("{stem}x{k}");
            k += 1;
        }
        out
    }

    fn net(&mut self, name: &str, width: usize) -> String {
        // A name of its own: a port's and every other net's differ.
        let stem = plain(name);
        let mut name = stem.clone();
        let mut k = 2;
        while !self.names.insert(name.clone()) {
            name = format!("{stem}_{k}");
            k += 1;
        }
        let id = self.ident('n', &name);
        self.module.nets.push(Net { id: id.clone(), name, width: Expr::Int(width as u64), note: String::new() });
        id
    }

    fn helper(&mut self, kind: &'static str, hint: &str, of: &str, params: &[(&str, u64)], conn: &[(&str, &str)]) {
        let k = self.counter.entry(kind).or_insert(0);
        *k += 1;
        let name = format!("{kind}{k}_{hint}");
        let id = self.ident('u', &name);
        self.helpers.push(Instance {
            id,
            name: plain(&name),
            of: of.to_owned(),
            params: params.iter().map(|(k, v)| ((*k).to_owned(), Expr::Int(*v))).collect(),
            conn: conn.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
            note: String::new(),
        });
    }

    fn runs(&self, bits: &[Bit]) -> Vec<Run> {
        let mut out: Vec<Run> = Vec::new();
        for bit in bits {
            if let Bit::Net(id) = bit
                && let Some((src, width, at)) = self.driver.get(id)
            {
                if let Some(Run::Net { src: s, off, n, .. }) = out.last_mut()
                    && s == src
                    && *off + *n == *at
                {
                    *n += 1;
                    continue;
                }
                out.push(Run::Net { src: src.clone(), width: *width, off: *at, n: 1 });
                continue;
            }
            let v = u64::from(*bit == Bit::One);
            if let Some(Run::Const { value, n }) = out.last_mut()
                && *n < MAX_VALUE
            {
                *value |= v << *n;
                *n += 1;
                continue;
            }
            out.push(Run::Const { value: v, n: 1 });
        }
        out
    }

    /// A net ID for one run.
    fn piece(&mut self, run: &Run, hint: &str) -> (String, usize) {
        match run {
            Run::Net { src, width, off, n } => {
                if *off == 0 && n == width {
                    return (src.clone(), *n);
                }
                let id = self.net(&format!("s_{hint}"), *n);
                self.helper("slice", hint, "slice", &[("IN_WIDTH", *width as u64), ("OFFSET", *off as u64), ("WIDTH", *n as u64)], &[("A", src), ("Y", &id)]);
                (id, *n)
            }
            Run::Const { value, n } => {
                let id = self.net(&format!("k_{hint}"), *n);
                self.helper("const", hint, "const", &[("WIDTH", *n as u64), ("VALUE", *value)], &[("Y", &id)]);
                (id, *n)
            }
        }
    }

    /// Parts, low first, as one net.
    fn joined(&mut self, mut parts: Vec<(String, usize)>, hint: &str, into: Option<&str>) -> (String, usize) {
        while parts.len() > MAX_JOIN {
            let groups: Vec<Vec<(String, usize)>> = parts.chunks(MAX_JOIN).map(<[_]>::to_vec).collect();
            parts = groups
                .into_iter()
                .map(|g| if g.len() > 1 { self.joined(g, hint, None) } else { g[0].clone() })
                .collect();
        }
        let total: usize = parts.iter().map(|(_, w)| w).sum();
        let id = match into {
            Some(into) => into.to_owned(),
            None => self.net(&format!("j_{hint}"), total),
        };
        const LETTERS: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];
        const WIDTHS: [&str; 8] = ["A_WIDTH", "B_WIDTH", "C_WIDTH", "D_WIDTH", "E_WIDTH", "F_WIDTH", "G_WIDTH", "H_WIDTH"];
        let mut params = vec![("INPUTS", parts.len() as u64)];
        let mut conn: Vec<(&str, &str)> = vec![("Y", &id)];
        let high_first: Vec<&(String, usize)> = parts.iter().rev().collect();
        for (k, (src, w)) in high_first.iter().enumerate() {
            params.push((WIDTHS[k], *w as u64));
            conn.push((LETTERS[k], src));
        }
        self.helper("join", hint, "join", &params, &conn);
        (id, total)
    }

    /// What carries these bits: a net made for them, or `into`.
    fn sink(&mut self, bits: &[Bit], hint: &str, into: Option<&str>) -> String {
        let runs = self.runs(bits);
        if runs.len() == 1 {
            let Some(into) = into else {
                return self.piece(&runs[0], hint).0;
            };
            match &runs[0] {
                Run::Net { src, width, off, n } if *off == 0 && n == width => {
                    self.helper("buf", hint, "buf", &[("WIDTH", *n as u64)], &[("A", src), ("Y", into)]);
                }
                Run::Net { src, width, off, n } => {
                    self.helper("slice", hint, "slice", &[("IN_WIDTH", *width as u64), ("OFFSET", *off as u64), ("WIDTH", *n as u64)], &[("A", src), ("Y", into)]);
                }
                Run::Const { value, n } => {
                    self.helper("const", hint, "const", &[("WIDTH", *n as u64), ("VALUE", *value)], &[("Y", into)]);
                }
            }
            return into.to_owned();
        }
        let parts: Vec<(String, usize)> = runs.iter().map(|run| self.piece(run, hint)).collect();
        self.joined(parts, hint, into).0
    }
}

/// A module drawn of its ports and items: every pin wired, through nets
/// named as the design names them where it does.
fn build(name: &str, note: &str, ports: &[Pin], items: &[Item], names: &[(String, Vec<Bit>)]) -> Module {
    let mut b = Builder {
        module: Module { name: name.to_owned(), note: note.to_owned(), ..Module::default() },
        ids: HashSet::new(),
        names: ports.iter().map(|port| port.name.clone()).collect(),
        helpers: Vec::new(),
        counter: HashMap::new(),
        driver: HashMap::new(),
    };
    let mut out_ports: Vec<(String, Vec<Bit>)> = Vec::new();
    for port in ports {
        let id = b.ident('p', &port.name);
        let width = port.bits.len();
        b.module.ports.push(Port {
            id: id.clone(),
            name: port.name.clone(),
            dir: if port.dir == PinDir::In { Dir::In } else { Dir::Out },
            width: Expr::Int(width as u64),
            side: Side::Auto,
            show: Show::Plain,
            start: None,
            note: String::new(),
        });
        match port.dir {
            PinDir::In => {
                for (i, bit) in port.bits.iter().enumerate() {
                    if let Bit::Net(n) = bit {
                        b.driver.insert(*n, (id.clone(), width, i));
                    }
                }
            }
            PinDir::Out => out_ports.push((id, port.bits.clone())),
        }
    }
    // An output pin whose bits are exactly an output port's drives that port.
    let mut out_port_by_bits: HashMap<Vec<Bit>, String> = HashMap::new();
    for (id, bits) in &out_ports {
        if bits.iter().all(|b| matches!(b, Bit::Net(_))) {
            out_port_by_bits.entry(bits.clone()).or_insert_with(|| id.clone());
        }
    }
    let mut used: HashSet<u64> = HashSet::new();
    for item in items {
        for pin in item.pins.iter().filter(|p| p.dir == PinDir::In) {
            used.extend(pin.bits.iter().filter_map(|b| if let Bit::Net(n) = b { Some(*n) } else { None }));
        }
    }
    for (_, bits) in &out_ports {
        used.extend(bits.iter().filter_map(|b| if let Bit::Net(n) = b { Some(*n) } else { None }));
    }
    let mut by_bits: HashMap<Vec<Bit>, String> = HashMap::new();
    for (n, bits) in names {
        if !n.starts_with('$') {
            by_bits.entry(bits.clone()).or_insert_with(|| n.clone());
        }
    }
    let mut taken: HashSet<String> = HashSet::new();
    let mut conns: Vec<BTreeMap<String, String>> = vec![BTreeMap::new(); items.len()];
    for (k, item) in items.iter().enumerate() {
        for pin in item.pins.iter().filter(|p| p.dir == PinDir::Out) {
            if !pin.bits.iter().any(|b| matches!(b, Bit::Net(n) if used.contains(n))) {
                continue;
            }
            let src = match out_port_by_bits.get(&pin.bits) {
                Some(id) if !taken.contains(id) => {
                    taken.insert(id.clone());
                    id.clone()
                }
                _ => {
                    let name = by_bits.get(&pin.bits).cloned().unwrap_or_else(|| format!("{}_{}", item.name, pin.name));
                    b.net(&name, pin.bits.len())
                }
            };
            for (i, bit) in pin.bits.iter().enumerate() {
                if let Bit::Net(n) = bit {
                    b.driver.insert(*n, (src.clone(), pin.bits.len(), i));
                }
            }
            conns[k].insert(pin.name.clone(), src);
        }
    }
    for (k, item) in items.iter().enumerate() {
        for pin in item.pins.iter().filter(|p| p.dir == PinDir::In) {
            if pin.bits.iter().all(|b| *b == Bit::X) && !item.library {
                continue;
            }
            let hint = format!("{}_{}", item.name, pin.name).to_lowercase();
            let id = b.sink(&pin.bits, &hint, None);
            conns[k].insert(pin.name.clone(), id);
        }
    }
    for (id, bits) in &out_ports {
        if taken.contains(id) {
            continue;
        }
        let hint = b.module.ports.iter().find(|p| p.id == *id).map(|p| p.name.to_lowercase()).unwrap_or_default();
        b.sink(bits, &hint, Some(id));
    }
    let mut placed: Vec<Instance> = Vec::new();
    for (item, conn) in items.iter().zip(conns) {
        let id = b.ident('u', &item.name);
        placed.push(Instance {
            id,
            name: item.name.clone(),
            of: item.of.clone(),
            params: item.params.iter().map(|(k, v)| (k.clone(), Expr::Int(*v))).collect(),
            conn,
            note: item.note.clone(),
        });
    }
    // The design's own first, then what joins them.
    placed.append(&mut b.helpers);
    b.module.instances = placed;
    b.module
}

// ---- the design ----

/// Draws a design from the JSON netlist Yosys wrote of it (see the
/// module's comment for the passes). `top` is its top module; `keep`
/// names modules to bring in as Verilog blocks though they could be drawn.
pub fn convert(json: &str, top: &str, keep: &[String]) -> Result<Converted, String> {
    let design: JsonDesign = serde_json::from_str(json).map_err(|e| format!("not a Yosys JSON netlist: {e}"))?;
    let mods = &design.modules;
    let top_raw = mods
        .keys()
        .find(|n| base_name(n) == top)
        .ok_or_else(|| format!("the netlist has no module `{top}`"))?
        .clone();

    // A copy for other parameter values has them all in its defaults;
    // copies with the same values are one.
    let values = |n: &str| -> Vec<(String, String)> {
        mods[n].parameter_default_values.iter().map(|(k, v)| (k.clone(), v.text())).collect()
    };
    let mut variants: BTreeMap<String, Vec<Vec<(String, String)>>> = BTreeMap::new();
    let mut sorted: Vec<&String> = mods.keys().collect();
    sorted.sort();
    for n in &sorted {
        let list = variants.entry(base_name(n).to_owned()).or_default();
        let v = values(n);
        if !list.contains(&v) {
            list.push(v);
        }
    }
    let clean = |n: &str| -> String {
        let list = &variants[base_name(n)];
        if list.len() == 1 {
            base_name(n).to_owned()
        } else {
            let at = list.iter().position(|v| *v == values(n)).expect("listed");
            format!("{}_{}", base_name(n), at + 1)
        }
    };

    // Only what the top reaches, each name once.
    let mut reach: Vec<String> = Vec::new();
    let mut seen_raw: HashSet<String> = HashSet::new();
    let mut todo = vec![top_raw.clone()];
    while let Some(n) = todo.pop() {
        if !seen_raw.insert(n.clone()) {
            continue;
        }
        reach.push(n.clone());
        for cell in mods[&n].cells.values() {
            if mods.contains_key(&cell.kind) {
                todo.push(cell.kind.clone());
            }
        }
    }
    reach.sort();
    let mut by_clean: BTreeMap<String, String> = BTreeMap::new();
    for n in &reach {
        by_clean.entry(clean(n)).or_insert_with(|| n.clone());
    }

    // The Verilog modules under one, at any depth (a black box is not in
    // the netlist, but placed: by its type).
    fn under(mods: &IndexMap<String, JsonModule>, n: &str, acc: &mut BTreeSet<String>) {
        for cell in mods[n].cells.values() {
            if own_cell(&cell.kind, mods) {
                continue;
            }
            if acc.insert(base_name(&cell.kind).to_owned()) && mods.contains_key(&cell.kind) {
                under(mods, &cell.kind, acc);
            }
        }
    }

    let mut out = Converted { top: clean(&top_raw), ..Converted::default() };
    let mut block_names: HashSet<String> = HashSet::new();
    let block = |n: &str, name: &str, why: String| -> Block {
        let mut acc = BTreeSet::new();
        if mods.contains_key(n) {
            under(mods, n, &mut acc);
        }
        let params = if n.starts_with("$paramod") {
            mods[n].parameter_default_values.iter().map(|(k, v)| (k.clone(), verilog_value(v))).collect()
        } else {
            Vec::new()
        };
        Block { name: name.to_owned(), module: base_name(n).to_owned(), params, under: acc.into_iter().collect(), why }
    };

    // A cell of a module that is not in the netlist is a black box.
    for n in &reach {
        for cell in mods[n].cells.values() {
            if !own_cell(&cell.kind, mods) && !mods.contains_key(&cell.kind) {
                let name = base_name(&cell.kind).to_owned();
                if block_names.insert(name.clone()) {
                    out.blocks.push(Block { name: name.clone(), module: name, params: Vec::new(), under: Vec::new(), why: "a black box: its Verilog has no logic to draw".into() });
                }
            }
        }
    }

    // Every module's name, so one made of repeats has its own.
    let mut module_names: HashSet<String> = by_clean.keys().flat_map(|c| [c.clone(), format!("{c}_glue")]).collect();
    for (cname, n) in &by_clean {
        let m = &mods[n];
        if crate::library::block(cname).is_some() {
            return Err(format!("the module `{cname}` has the name of a block of the library"));
        }
        let why = why_not_drawn(m, keep.iter().any(|k| k == base_name(n)));
        if let Some(why) = why {
            block_names.insert(cname.clone());
            out.blocks.push(block(n, cname, why));
            continue;
        }
        let mut note = base_name(n).to_owned();
        if n.starts_with("$paramod") && !m.parameter_default_values.is_empty() {
            let given: Vec<String> = m.parameter_default_values.iter().map(|(k, v)| format!("{k} = {}", verilog_value(v))).collect();
            note.push_str(&format!(" with {}", given.join(", ")));
        }
        match draw_level(cname, &note, true, m, mods, &clean, &mut module_names) {
            Ok(drawn) => {
                out.cells += drawn.cells;
                out.repeats.extend(drawn.repeats);
                out.modules.extend(drawn.modules);
            }
            Err(why) => {
                block_names.insert(cname.clone());
                out.blocks.push(block(n, cname, why));
            }
        }
    }
    // A module placed that is a block is so wherever it is placed.
    let _ = block_names;
    Ok(out)
}

/// What a module came to: the modules drawn, its own and those made of
/// its logic, and the lines saying what was made.
#[derive(Default)]
struct Drawn {
    modules: Vec<Module>,
    repeats: Vec<String>,
    cells: usize,
}

/// A module drawn: its own logic as the library's cells, grouped as
/// `repeats` finds, and its instances. `verilog`, if it is a module of the
/// Verilog, not one made of a module's logic. An error says why it cannot
/// be drawn.
fn draw_level(cname: &str, note: &str, verilog: bool, m: &JsonModule, mods: &IndexMap<String, JsonModule>, clean: &dyn Fn(&str) -> String, module_names: &mut HashSet<String>) -> Result<Drawn, String> {
    let mut out = Drawn::default();
    // Its own logic as the library's cells.
    let mut biggest = 0;
    let mut see = |bits: &[JsonBit]| {
        for bit in bits {
            if let JsonBit::Id(id) = bit {
                biggest = biggest.max(*id);
            }
        }
    };
    m.ports.values().for_each(|p| see(&p.bits));
    m.netnames.values().for_each(|v| see(&v.bits));
    m.cells.values().for_each(|c| c.connections.values().for_each(|b| see(b)));
    let mut mapper = Mapper::new(biggest + 1);
    let mut children: Vec<Item> = Vec::new();
    let mut own_cells = 0;
    let mut unmapped = None;
    // The same logic many times over: a module of it, placed as often.
    let groups = repeats::find(cname, m, mods, module_names);
    let grouped: HashSet<&str> = groups.iter().flat_map(|g| g.copies.iter().flat_map(|c| c.cells.iter().map(String::as_str))).collect();
    for (name, cell) in &m.cells {
        if own_cell(&cell.kind, mods) {
            own_cells += 1;
            if grouped.contains(name.as_str()) {
                continue;
            }
            if let Err(Unmapped(why)) = mapper.cell(name, cell) {
                unmapped = Some(why);
                break;
            }
            continue;
        }
        let of = if mods.contains_key(&cell.kind) { clean(&cell.kind) } else { base_name(&cell.kind).to_owned() };
        let dirs = |pin: &str| match cell.port_directions.get(pin).map(String::as_str) {
            Some("output") => PinDir::Out,
            _ => PinDir::In,
        };
        children.push(Item {
            name: plain(name),
            of,
            params: BTreeMap::new(),
            pins: cell.connections.iter().map(|(pin, b)| Pin { name: pin.clone(), dir: dirs(pin), bits: bits(b) }).collect(),
            note: String::new(),
            library: false,
        });
    }
    let mut units: Vec<Module> = Vec::new();
    let mut deeper: Vec<String> = Vec::new();
    for group in &groups {
        if unmapped.is_some() {
            break;
        }
        let first = &group.copies[0];
        let mut unit = Mapper::new(biggest + 1);
        for cell in &first.cells {
            if let Err(Unmapped(why)) = unit.cell(cell, &m.cells[cell]) {
                unmapped = Some(why);
            }
        }
        let outputs = |copy: &repeats::Copy| -> Vec<Pin> {
            group
                .outputs
                .iter()
                .map(|(i, pin, name)| Pin { name: name.clone(), dir: PinDir::Out, bits: bits(&m.cells[&copy.cells[*i]].connections[pin]) })
                .collect()
        };
        let inputs = |copy: &repeats::Copy| -> Vec<Pin> {
            group.inputs.iter().zip(&copy.inputs).map(|(name, b)| Pin { name: name.clone(), dir: PinDir::In, bits: b.clone() }).collect()
        };
        let mut ports = inputs(first);
        ports.extend(outputs(first));
        // Inside, the nets are named as the first copy's, without what
        // makes them that copy's.
        let names: Vec<(String, Vec<Bit>)> = m
            .netnames
            .iter()
            .map(|(k, v)| {
                let k = k.trim_start_matches('\\');
                let k = group.strip.as_deref().and_then(|s| k.strip_prefix(s)).unwrap_or(k);
                (k.to_owned(), bits(&v.bits))
            })
            .collect();
        if first.cells.len() > repeats::CROWDED {
            // Much logic: a module drawn as any other, grouped in turn.
            match draw_level(&group.module, &group.note, false, &unit_module(group, m), mods, clean, module_names) {
                Ok(drawn) => {
                    units.extend(drawn.modules);
                    deeper.extend(drawn.repeats);
                }
                Err(why) => unmapped = Some(why),
            }
        } else {
            units.push(build(&group.module, &format!("{}.", group.note), &ports, &unit.items, &names));
        }
        for copy in &group.copies {
            let mut pins = inputs(copy);
            pins.extend(outputs(copy));
            children.push(Item { name: plain(&copy.name), of: group.module.clone(), params: BTreeMap::new(), pins, note: String::new(), library: false });
        }
    }
    // One name for each instance.
    let mut instance_names: HashSet<String> = HashSet::new();
    for child in &mut children {
        let stem = child.name.clone();
        let mut k = 2;
        while !instance_names.insert(child.name.clone()) {
            child.name = format!("{stem}_{k}");
            k += 1;
        }
    }
    if let Some(why) = unmapped {
        return Err(why);
    }
    if m.ports.values().any(|p| p.direction == "inout") {
        return Err("it has a port both ways".into());
    }
    out.cells += own_cells;
    out.repeats.extend(groups.iter().map(|g| format!("{}: {}, of {} cells", g.module, g.note, g.copies[0].cells.len())));
    out.repeats.extend(deeper);
    out.modules.extend(units);
    let ports: Vec<Pin> = m
        .ports
        .iter()
        .map(|(name, p)| Pin { name: name.clone(), dir: if p.direction == "input" { PinDir::In } else { PinDir::Out }, bits: bits(&p.bits) })
        .collect();
    let names: Vec<(String, Vec<Bit>)> = m.netnames.iter().map(|(k, v)| (k.clone(), bits(&v.bits))).collect();
    let own = std::mem::take(&mut mapper.items);
    if children.is_empty() {
        let note = if verilog { format!("{note}, as cells, from the Verilog.") } else { format!("{note}.") };
        out.modules.push(build(cname, &note, &ports, &own, &names));
        return Ok(out);
    }
    if !own.is_empty() {
        // Its own logic in a module of its own, beside its instances.
        let mut glue = format!("{cname}_glue");
        if !verilog {
            let mut k = 2;
            while !module_names.insert(glue.clone()) {
                glue = format!("{cname}_glue_{k}");
                k += 1;
            }
        }
        let (glue_ports, glue_module) = split_glue(&glue, &ports, &children, &own, &names);
        out.modules.push(glue_module);
        children.push(Item {
            name: "glue".into(),
            of: glue,
            params: BTreeMap::new(),
            pins: glue_ports,
            note: "the logic of this level besides its blocks".into(),
            library: false,
        });
    }
    let note = if verilog { format!("{note}, from the Verilog.") } else { format!("{note}.") };
    out.modules.push(build(cname, &note, &ports, &children, &names));
    Ok(out)
}

/// The module a group of a module's cells makes: its first copy's cells,
/// its ports, and the names of the nets in it.
fn unit_module(group: &repeats::Group, m: &JsonModule) -> JsonModule {
    let first = &group.copies[0];
    let json = |bits: &[Bit]| -> Vec<JsonBit> {
        bits.iter()
            .map(|bit| match bit {
                Bit::Net(n) => JsonBit::Id(*n),
                Bit::Zero => JsonBit::Const("0".into()),
                Bit::One => JsonBit::Const("1".into()),
                Bit::X => JsonBit::Const("x".into()),
            })
            .collect()
    };
    let mut unit = JsonModule::default();
    for (name, b) in group.inputs.iter().zip(&first.inputs) {
        unit.ports.insert(name.clone(), JsonPort { direction: "input".into(), bits: json(b) });
    }
    for (i, pin, name) in &group.outputs {
        unit.ports.insert(name.clone(), JsonPort { direction: "output".into(), bits: m.cells[&first.cells[*i]].connections[pin].clone() });
    }
    for cell in &first.cells {
        unit.cells.insert(cell.clone(), m.cells[cell].clone());
    }
    let mut nets: HashSet<u64> = HashSet::new();
    for b in unit.cells.values().flat_map(|c| c.connections.values()).chain(unit.ports.values().map(|p| &p.bits)) {
        nets.extend(bits(b).into_iter().filter_map(|bit| if let Bit::Net(n) = bit { Some(n) } else { None }));
    }
    for (k, v) in &m.netnames {
        if bits(&v.bits).iter().all(|bit| !matches!(bit, Bit::Net(n) if !nets.contains(n))) {
            let k = k.trim_start_matches('\\');
            let k = group.strip.as_deref().and_then(|s| k.strip_prefix(s)).unwrap_or(k);
            unit.netnames.insert(format!("\\{k}"), JsonNet { bits: v.bits.clone(), attributes: IndexMap::new() });
        }
    }
    unit
}

/// A cell of Yosys's own: not an instance of a module. A module copied for
/// other parameter values is named `$paramod...`, and is a module.
fn own_cell(kind: &str, mods: &IndexMap<String, JsonModule>) -> bool {
    kind.starts_with('$') && !kind.starts_with("$paramod") && !mods.contains_key(kind)
}

/// Why a module is not drawn, if it is not.
fn why_not_drawn(m: &JsonModule, kept: bool) -> Option<String> {
    if kept {
        return Some("kept as Verilog, as asked".into());
    }
    if m.attributes.get("blackbox").is_some_and(|v| v.text().contains('1')) {
        return Some("a black box".into());
    }
    // Every output a constant, though it has inputs: Yosys made no logic
    // of it (delays, a register driven from two processes), so its
    // Verilog is a model for simulation, kept as it is.
    let outputs: Vec<&JsonPort> = m.ports.values().filter(|p| p.direction == "output").collect();
    let has_inputs = m.ports.values().any(|p| p.direction == "input");
    if has_inputs
        && !outputs.is_empty()
        && outputs.iter().all(|p| p.bits.iter().all(|b| matches!(b, JsonBit::Const(_))))
    {
        return Some("a model for simulation: Yosys makes every output of it a constant".into());
    }
    for (name, net) in &m.netnames {
        if net.attributes.get("init").is_some_and(|v| v.text().contains(['0', '1'])) {
            return Some(format!("`{}` has a value at power-up", name.trim_start_matches('\\')));
        }
    }
    for (name, cell) in &m.cells {
        if cell.kind == "$mem_v2" && cell.parameters.get("INIT").is_some_and(|v| v.text().contains(['0', '1'])) {
            return Some(format!("memory `{}` has contents at power-up", name.trim_start_matches('\\')));
        }
    }
    None
}

/// A level's own logic as a module of its own: its ports are the bits
/// that logic reads from the rest of the level and drives into it,
/// grouped and named by the level's wires. The pins to place it by, and
/// the module.
fn split_glue(name: &str, ports: &[Pin], children: &[Item], own: &[Item], names: &[(String, Vec<Bit>)]) -> (Vec<Pin>, Module) {
    let nets = |pins: &mut dyn Iterator<Item = &Pin>| -> HashSet<u64> {
        pins.flat_map(|p| p.bits.iter()).filter_map(|b| if let Bit::Net(n) = b { Some(*n) } else { None }).collect()
    };
    let driven_own = nets(&mut own.iter().flat_map(|i| i.pins.iter()).filter(|p| p.dir == PinDir::Out));
    let read_own = nets(&mut own.iter().flat_map(|i| i.pins.iter()).filter(|p| p.dir == PinDir::In));
    let read_outside = {
        let mut set = nets(&mut children.iter().flat_map(|i| i.pins.iter()).filter(|p| p.dir == PinDir::In));
        set.extend(nets(&mut ports.iter().filter(|p| p.dir == PinDir::Out)));
        set
    };
    let wanted_in: HashSet<u64> = read_own.difference(&driven_own).copied().collect();
    let wanted_out: HashSet<u64> = driven_own.intersection(&read_outside).copied().collect();
    // Each bit to the first wire that has it, those the design named first.
    let mut ordered: Vec<&(String, Vec<Bit>)> = names.iter().filter(|(n, _)| !n.starts_with('$')).collect();
    ordered.extend(names.iter().filter(|(n, _)| n.starts_with('$')));
    let mut given: HashSet<u64> = HashSet::new();
    let mut used_names: HashSet<String> = HashSet::new();
    let mut pins: Vec<Pin> = Vec::new();
    let add = |pin_name: &str, dir: PinDir, bits: Vec<Bit>, used_names: &mut HashSet<String>, pins: &mut Vec<Pin>| {
        let stem = plain(pin_name);
        let mut name = stem.clone();
        let mut k = 2;
        while !used_names.insert(name.clone()) {
            name = format!("{stem}_{k}");
            k += 1;
        }
        pins.push(Pin { name, dir, bits });
    };
    for (dir, wanted) in [(PinDir::In, &wanted_in), (PinDir::Out, &wanted_out)] {
        for (wire, bits) in &ordered {
            let mine: Vec<Bit> = bits
                .iter()
                .filter(|b| matches!(b, Bit::Net(n) if wanted.contains(n) && !given.contains(n)))
                .copied()
                .collect();
            if mine.is_empty() {
                continue;
            }
            given.extend(mine.iter().filter_map(|b| if let Bit::Net(n) = b { Some(*n) } else { None }));
            let wire = if wire.starts_with('$') { "auto" } else { wire.as_str() };
            add(wire, dir, mine, &mut used_names, &mut pins);
        }
        let mut rest: Vec<u64> = wanted.iter().filter(|n| !given.contains(n)).copied().collect();
        rest.sort_unstable();
        if !rest.is_empty() {
            given.extend(rest.iter().copied());
            add("auto", dir, rest.into_iter().map(Bit::Net).collect(), &mut used_names, &mut pins);
        }
    }
    let module = build(name, "the logic of the level besides its blocks, as cells.", &pins, own, names);
    (pins, module)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A counter with a child: the child drawn of cells, the level of
    /// the child and of its own logic in a glue module.
    const JSON: &str = r#"{"modules": {
      "inc": {"ports": {"a": {"direction": "input", "bits": [2, 3]}, "y": {"direction": "output", "bits": [4, 5]}},
              "cells": {"add": {"type": "$add", "parameters": {"A_SIGNED": "0", "B_SIGNED": "0", "A_WIDTH": "10", "B_WIDTH": "1", "Y_WIDTH": "10"},
                                "port_directions": {"A": "input", "B": "input", "Y": "output"},
                                "connections": {"A": [2, 3], "B": ["1"], "Y": [4, 5]}}},
              "netnames": {"a": {"bits": [2, 3]}, "y": {"bits": [4, 5]}}},
      "top": {"ports": {"clk": {"direction": "input", "bits": [2]}, "rst": {"direction": "input", "bits": [3]}, "q": {"direction": "output", "bits": [4, 5]}},
              "cells": {"u_inc": {"type": "inc", "port_directions": {"a": "input", "y": "output"}, "connections": {"a": [4, 5], "y": [6, 7]}},
                        "r_q": {"type": "$adff", "parameters": {"WIDTH": "10", "CLK_POLARITY": "1", "ARST_POLARITY": "1", "ARST_VALUE": "00"},
                                "port_directions": {"CLK": "input", "ARST": "input", "D": "input", "Q": "output"},
                                "connections": {"CLK": [2], "ARST": [3], "D": [6, 7], "Q": [4, 5]}}},
              "netnames": {"clk": {"bits": [2]}, "rst": {"bits": [3]}, "q": {"bits": [4, 5]}, "next": {"bits": [6, 7]}}}
    }}"#;

    #[test]
    fn a_level_its_child_and_its_glue() {
        let done = convert(JSON, "top", &[]).expect("converts");
        let names: Vec<&str> = done.modules.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["inc", "top_glue", "top"]);
        assert!(done.blocks.is_empty());
        let top = &done.modules[2];
        let ofs: Vec<&str> = top.instances.iter().map(|i| i.of.as_str()).collect();
        assert_eq!(ofs, ["inc", "top_glue"]);
        let glue = &done.modules[1];
        assert_eq!(glue.instances[0].of, "reg");
        assert_eq!(glue.instances[0].params["ASYNC"], Expr::Int(1));
        let glue_ports: Vec<&str> = glue.ports.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(glue_ports, ["clk", "rst", "next", "q"]);
        assert!(done.modules.iter().all(|m| m.problems().is_empty()), "{:?}", done.modules.iter().map(|m| m.problems()).collect::<Vec<_>>());
    }

    /// Nine copies of a generate loop's body, an inverter into a
    /// register: one module, placed nine times.
    #[test]
    fn a_generate_loop_is_one_module_placed_as_often() {
        let mut cells = Vec::new();
        let mut nets = vec![r#""clk": {"bits": [2]}"#.to_owned()];
        for k in 0..9u64 {
            let (d, n, q) = (10 + k, 30 + k, 50 + k);
            cells.push(format!(r#""g[{k}].a": {{"type": "$not", "parameters": {{"A_SIGNED": "0", "A_WIDTH": "1", "Y_WIDTH": "1"}}, "port_directions": {{"A": "input", "Y": "output"}}, "connections": {{"A": [{d}], "Y": [{n}]}}}}"#));
            cells.push(format!(r#""g[{k}].r": {{"type": "$dff", "parameters": {{"WIDTH": "1", "CLK_POLARITY": "1"}}, "port_directions": {{"CLK": "input", "D": "input", "Q": "output"}}, "connections": {{"CLK": [2], "D": [{n}], "Q": [{q}]}}}}"#));
            nets.push(format!(r#""g[{k}].n": {{"bits": [{n}]}}"#));
        }
        let ds: Vec<String> = (0..9).map(|k| (10 + k).to_string()).collect();
        let qs: Vec<String> = (0..9).map(|k| (50 + k).to_string()).collect();
        let json = format!(
            r#"{{"modules": {{"top": {{"ports": {{"clk": {{"direction": "input", "bits": [2]}}, "d": {{"direction": "input", "bits": [{}]}}, "q": {{"direction": "output", "bits": [{}]}}}}, "cells": {{{}}}, "netnames": {{{}}}}}}}}}"#,
            ds.join(", "),
            qs.join(", "),
            cells.join(", "),
            nets.join(", ")
        );
        let done = convert(&json, "top", &[]).expect("converts");
        let unit = done.modules.iter().find(|m| m.name == "top_g").expect("a module of the loop");
        let ofs: Vec<&str> = unit.instances.iter().map(|i| i.of.as_str()).filter(|of| *of != "slice" && *of != "join").collect();
        assert_eq!(ofs, ["not", "reg"]);
        let top = done.modules.iter().find(|m| m.name == "top").expect("top");
        assert_eq!(top.instances.iter().filter(|i| i.of == "top_g").count(), 9);
        assert!(done.modules.iter().all(|m| m.problems().is_empty()));
        assert_eq!(done.repeats.len(), 1);
    }

    /// A chain of 50 inverters, too many for one level: it is split in
    /// modules of the chain, named for the port they drive or lead to.
    #[test]
    fn much_logic_is_split_and_named_for_what_it_drives() {
        let cells: Vec<String> = (0..50u64)
            .map(|k| format!(r#""n{k}": {{"type": "$not", "parameters": {{"A_SIGNED": "0", "A_WIDTH": "1", "Y_WIDTH": "1"}}, "port_directions": {{"A": "input", "Y": "output"}}, "connections": {{"A": [{}], "Y": [{}]}}}}"#, 2 + k, 3 + k))
            .collect();
        let json = format!(
            r#"{{"modules": {{"top": {{"ports": {{"d": {{"direction": "input", "bits": [2]}}, "q": {{"direction": "output", "bits": [52]}}}}, "cells": {{{}}}, "netnames": {{"d": {{"bits": [2]}}, "q": {{"bits": [52]}}}}}}}}}}"#,
            cells.join(", ")
        );
        let done = convert(&json, "top", &[]).expect("converts");
        assert!(done.modules.iter().all(|m| m.problems().is_empty()));
        let made: Vec<&Module> = done.modules.iter().filter(|m| m.name != "top" && !m.name.ends_with("_glue")).collect();
        assert!(made.len() >= 2, "{:?}", made.iter().map(|m| &m.name).collect::<Vec<_>>());
        assert!(made.iter().any(|m| m.name == "top_q"));
        assert!(made.iter().any(|m| m.name.starts_with("top_to_q")));
        for m in &made {
            assert!(m.name == "top_q" || m.name.starts_with("top_to_q"), "{}", m.name);
            let gates = m.instances.iter().filter(|i| i.of == "not").count();
            assert!((8..=40).contains(&gates), "{}: {gates}", m.name);
        }
        let gates: usize = done.modules.iter().map(|m| m.instances.iter().filter(|i| i.of == "not").count()).sum();
        assert_eq!(gates, 50, "every gate once");
    }

    #[test]
    fn power_up_values_keep_a_module_as_verilog() {
        let json = JSON.replace(r#""next": {"bits": [6, 7]}"#, r#""next": {"bits": [6, 7]}, "q_init": {"bits": [4, 5], "attributes": {"init": "00"}}"#);
        let done = convert(&json, "top", &[]).expect("converts");
        assert_eq!(done.blocks.len(), 1);
        assert_eq!(done.blocks[0].name, "top");
        assert!(done.blocks[0].why.contains("power-up"), "{}", done.blocks[0].why);
        assert_eq!(done.blocks[0].under, ["inc"]);
    }
}
