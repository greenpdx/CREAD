//! Cells as Yosys's library has them, made into a module being built: or,
//! where every bit they take is a constant, worked out at once.

use std::collections::{BTreeMap, HashMap, HashSet};

use creda_core::ir::{self, BitRef, Conn, Dir, Param};
use creda_core::ops;
use creda_core::value::{Bit, Value};

/// Bits, the lowest first: wires of the module, or constants.
pub type Sig = Vec<BitRef>;

pub fn constant(value: &Value) -> Sig {
    value.bits().map(BitRef::Const).collect()
}

/// The value of bits that are all constants.
pub fn value_of(sig: &[BitRef]) -> Option<Value> {
    sig.iter()
        .map(|bit| match bit {
            BitRef::Const(bit) => Some(*bit),
            BitRef::Wire(_) => None,
        })
        .collect::<Option<Vec<Bit>>>()
        .map(Value::from_bits)
}

/// Bits made `width` wide: cut, or extended by zeros or by the top bit.
pub fn fit(sig: &[BitRef], width: u32, signed: bool) -> Sig {
    let mut out: Sig = sig.iter().take(width as usize).copied().collect();
    let fill = if signed {
        sig.last().copied().unwrap_or(BitRef::Const(Bit::Zero))
    } else {
        BitRef::Const(Bit::Zero)
    };
    while out.len() < width as usize {
        out.push(fill);
    }
    out
}

fn number(value: u64) -> Param {
    Param::Bits(Value::from_u64(32, value))
}

/// What a cell's output bit is: the cell, its port, and the bit of it.
#[derive(Clone, Debug)]
pub struct Driver {
    pub cell: usize,
    pub port: String,
    pub offset: usize,
}

/// A cell as what it takes: the same cell twice is one, as Yosys's
/// `opt_merge` has it.
type Key = (String, Sig, Sig, Sig, (bool, bool), u32);

/// The module being made: its wires, nets and cells.
pub struct Builder {
    pub module: ir::Module,
    count: usize,
    /// What drives each wire a cell drives.
    drivers: HashMap<u32, Driver>,
    made: HashMap<Key, Sig>,
}

/// A `$mux` or `$pmux` as what it takes.
#[derive(Clone, Debug)]
pub struct CellView {
    /// Its place among the module's cells.
    pub index: usize,
    pub name: String,
    pub kind: String,
    pub a: Sig,
    pub b: Sig,
    pub s: Sig,
    pub width: usize,
}

impl CellView {
    pub fn of(cell: &ir::Instance) -> Self {
        let a = Builder::port(cell, "A");
        CellView {
            index: 0,
            name: cell.name.clone(),
            kind: cell.kind.clone(),
            width: a.len(),
            a,
            b: Builder::port(cell, "B"),
            s: Builder::port(cell, "S"),
        }
    }
}

/// A flop's or a latch's settings, as the cell takes them.
#[derive(Clone, Debug)]
pub struct Storage {
    pub kind: &'static str,
    pub params: Vec<(&'static str, Param)>,
    /// Inputs by port: one bit each, but `AD` and `D`.
    pub inputs: Vec<(&'static str, Sig)>,
    pub q: Sig,
}

impl Builder {
    pub fn new(name: &str) -> Self {
        Builder {
            module: ir::Module {
                name: name.to_owned(),
                ..ir::Module::default()
            },
            count: 0,
            drivers: HashMap::new(),
            made: HashMap::new(),
        }
    }

    /// The cell that drives a bit, if one does.
    pub fn driver(&self, bit: BitRef) -> Option<(&ir::Instance, &Driver)> {
        let BitRef::Wire(wire) = bit else { return None };
        let driver = self.drivers.get(&wire)?;
        Some((&self.module.instances[driver.cell], driver))
    }

    /// A bit of a cell's input port.
    pub fn input(cell: &ir::Instance, port: &str, offset: usize) -> BitRef {
        cell.conns
            .iter()
            .find(|conn| conn.port == port)
            .map(|conn| conn.bits[offset])
            .expect("the port")
    }

    pub fn port(cell: &ir::Instance, port: &str) -> Sig {
        cell.conns
            .iter()
            .find(|conn| conn.port == port)
            .map(|conn| conn.bits.clone())
            .unwrap_or_default()
    }

    /// One bit of a cell's input changed, where it is.
    pub fn set_input(&mut self, cell: usize, port: &str, offset: usize, bit: BitRef) {
        let conn = self.module.instances[cell]
            .conns
            .iter_mut()
            .find(|conn| conn.port == port)
            .expect("the port");
        conn.bits[offset] = bit;
    }

    /// A 1-bit `$not` or `$logic_not`'s input, if `bit` is one's output.
    pub fn negated(&self, bit: BitRef) -> Option<BitRef> {
        let (cell, _) = self.driver(bit)?;
        let a = Self::port(cell, "A");
        (matches!(cell.kind.as_str(), "$not" | "$logic_not") && a.len() == 1).then(|| a[0])
    }

    /// New wires, named as made, as Yosys names those it makes.
    pub fn wires(&mut self, width: u32) -> Sig {
        let bits = self.fresh(width);
        self.module.nets.push(ir::Net {
            name: format!("$w{}", self.module.wire_count),
            bits: bits.clone(),
            public: false,
            init: None,
            src: None,
        });
        bits
    }

    /// New wires with no name: for a net that names them itself.
    pub fn fresh(&mut self, width: u32) -> Sig {
        let start = self.module.wire_count;
        self.module.wire_count += width;
        (start..start + width).map(BitRef::Wire).collect()
    }

    fn cell(&mut self, kind: &str, params: Vec<(&str, Param)>, conns: Vec<(&str, Dir, Sig)>) {
        self.count += 1;
        let index = self.module.instances.len();
        for (port, dir, bits) in &conns {
            if *dir != Dir::Out {
                continue;
            }
            for (offset, bit) in bits.iter().enumerate() {
                if let BitRef::Wire(wire) = bit {
                    self.drivers.insert(
                        *wire,
                        Driver {
                            cell: index,
                            port: (*port).to_owned(),
                            offset,
                        },
                    );
                }
            }
        }
        self.module.instances.push(ir::Instance {
            name: format!("$c{}", self.count),
            kind: kind.to_owned(),
            public: false,
            params: params
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect::<BTreeMap<_, _>>(),
            conns: conns
                .into_iter()
                .map(|(port, dir, bits)| Conn {
                    port: port.to_owned(),
                    dir: Some(dir),
                    bits,
                })
                .collect(),
            src: None,
        });
    }

    /// `kind` of one operand: `$not`, `$neg`, `$pos`, the reductions,
    /// `$logic_not`. `a` is as wide as the cell takes it.
    pub fn unary(&mut self, kind: &str, a: Sig, signed: bool, width: u32) -> Sig {
        if let Some(value) = value_of(&a) {
            return constant(&fold_unary(kind, &value, signed, width));
        }
        // `~~a` and `~!a` of one bit are `a`.
        if kind == "$not"
            && width == 1
            && a.len() == 1
            && let Some(inner) = self.negated(a[0])
        {
            return vec![inner];
        }
        let key: Key = (
            kind.to_owned(),
            a.clone(),
            Vec::new(),
            Vec::new(),
            (signed, false),
            width,
        );
        if let Some(made) = self.made.get(&key) {
            return made.clone();
        }
        let y = self.wires(width);
        let params = vec![
            ("A_SIGNED", number(u64::from(signed))),
            ("A_WIDTH", number(a.len() as u64)),
            ("Y_WIDTH", number(u64::from(width))),
        ];
        self.cell(
            kind,
            params,
            vec![("A", Dir::In, a), ("Y", Dir::Out, y.clone())],
        );
        self.made.insert(key, y.clone());
        y
    }

    /// `kind` of two operands, each as wide as the cell takes it.
    pub fn binary(&mut self, kind: &str, a: Sig, b: Sig, signed: (bool, bool), width: u32) -> Sig {
        if let (Some(left), Some(right)) = (value_of(&a), value_of(&b)) {
            return constant(&fold(kind, &left, &right, signed, width));
        }
        if let Some(settled) = settle(kind, &a, &b, signed, width) {
            return constant(&settled);
        }
        let key: Key = (
            kind.to_owned(),
            a.clone(),
            b.clone(),
            Vec::new(),
            signed,
            width,
        );
        if let Some(made) = self.made.get(&key) {
            return made.clone();
        }
        let y = self.wires(width);
        let params = vec![
            ("A_SIGNED", number(u64::from(signed.0))),
            ("B_SIGNED", number(u64::from(signed.1))),
            ("A_WIDTH", number(a.len() as u64)),
            ("B_WIDTH", number(b.len() as u64)),
            ("Y_WIDTH", number(u64::from(width))),
        ];
        self.cell(
            kind,
            params,
            vec![
                ("A", Dir::In, a),
                ("B", Dir::In, b),
                ("Y", Dir::Out, y.clone()),
            ],
        );
        self.made.insert(key, y.clone());
        y
    }

    /// `s ? b : a`, `s` one bit.
    pub fn mux(&mut self, a: Sig, b: Sig, s: Sig) -> Sig {
        if let Some(select) = value_of(&s) {
            match select.bit(0) {
                Bit::One => return b,
                Bit::Zero => return a,
                _ => {}
            }
        }
        if a == b {
            return a;
        }
        // Between all 0 and all 1: the select, or its inverse, in each bit.
        let all = |sig: &Sig, bit: Bit| sig.iter().all(|each| *each == BitRef::Const(bit));
        if all(&a, Bit::Zero) && all(&b, Bit::One) {
            return vec![s[0]; a.len()];
        }
        if all(&a, Bit::One) && all(&b, Bit::Zero) {
            let not = self.unary("$not", s, false, 1)[0];
            return vec![not; a.len()];
        }
        let width = a.len() as u32;
        let key: Key = (
            "$mux".into(),
            a.clone(),
            b.clone(),
            s.clone(),
            (false, false),
            width,
        );
        if let Some(made) = self.made.get(&key) {
            return made.clone();
        }
        let y = self.wires(width);
        self.cell(
            "$mux",
            vec![("WIDTH", number(u64::from(width)))],
            vec![
                ("A", Dir::In, a),
                ("B", Dir::In, b),
                ("S", Dir::In, s),
                ("Y", Dir::Out, y.clone()),
            ],
        );
        self.made.insert(key, y.clone());
        y
    }

    /// `a`, or the `b` whose `s` is 1: no two of `s` ever 1 at once.
    pub fn pmux(&mut self, a: Sig, arms: Vec<(BitRef, Sig)>) -> Sig {
        let mut kept = Vec::new();
        for (s, b) in arms {
            match s {
                BitRef::Const(Bit::Zero) => {}
                // No other is chosen then.
                BitRef::Const(Bit::One) => return b,
                _ if b == a => {}
                _ => kept.push((s, b)),
            }
        }
        match kept.len() {
            0 => return a,
            1 => {
                let (s, b) = kept.pop().unwrap();
                return self.mux(a, b, vec![s]);
            }
            _ => {}
        }
        let width = a.len() as u32;
        // As Yosys has them: the first case the highest of `S`.
        kept.reverse();
        let s: Sig = kept.iter().map(|(s, _)| *s).collect();
        let b: Sig = kept.iter().flat_map(|(_, b)| b.iter().copied()).collect();
        let key: Key = (
            "$pmux".into(),
            a.clone(),
            b.clone(),
            s.clone(),
            (false, false),
            width,
        );
        if let Some(made) = self.made.get(&key) {
            return made.clone();
        }
        let y = self.wires(width);
        self.cell(
            "$pmux",
            vec![
                ("WIDTH", number(u64::from(width))),
                ("S_WIDTH", number(s.len() as u64)),
            ],
            vec![
                ("A", Dir::In, a),
                ("B", Dir::In, b),
                ("S", Dir::In, s),
                ("Y", Dir::Out, y.clone()),
            ],
        );
        self.made.insert(key, y.clone());
        y
    }

    /// A `$mem_v2`, its read data its output.
    pub fn memory(&mut self, params: Vec<(&str, Param)>, inputs: Vec<(&str, Sig)>, data: Sig) {
        let mut conns: Vec<(&str, Dir, Sig)> = inputs
            .into_iter()
            .map(|(port, bits)| (port, Dir::In, bits))
            .collect();
        conns.push(("RD_DATA", Dir::Out, data));
        self.cell("$mem_v2", params, conns);
    }

    /// A flop or a latch.
    pub fn storage(&mut self, storage: Storage) {
        let mut params = storage.params;
        params.push(("WIDTH", number(storage.q.len() as u64)));
        let mut conns: Vec<(&str, Dir, Sig)> = storage
            .inputs
            .into_iter()
            .map(|(port, bits)| (port, Dir::In, bits))
            .collect();
        conns.push(("Q", Dir::Out, storage.q));
        self.cell(storage.kind, params, conns);
    }

    /// Cells whose outputs nothing reads and no name or port shows, gone;
    /// and the names Yosys would not keep: those of wires nothing uses.
    pub fn sweep(&mut self) {
        let module = &mut self.module;
        loop {
            let mut used: HashSet<BitRef> = HashSet::new();
            for port in &module.ports {
                used.extend(port.bits.iter().copied());
            }
            for net in module.nets.iter().filter(|net| net.public) {
                used.extend(net.bits.iter().copied());
            }
            for cell in &module.instances {
                for conn in cell.conns.iter().filter(|conn| conn.dir != Some(Dir::Out)) {
                    used.extend(conn.bits.iter().copied());
                }
            }
            let before = module.instances.len();
            module.instances.retain(|cell| {
                // Instances of modules, and what drives nets, stay.
                if !cell.kind.starts_with('$') || matches!(cell.kind.as_str(), "$tribuf" | "$print")
                {
                    return true;
                }
                cell.conns
                    .iter()
                    .filter(|conn| conn.dir == Some(Dir::Out))
                    .any(|conn| conn.bits.iter().any(|bit| used.contains(bit)))
            });
            if module.instances.len() == before {
                break;
            }
        }
        let mut seen: HashSet<BitRef> = HashSet::new();
        for cell in &module.instances {
            for conn in &cell.conns {
                seen.extend(conn.bits.iter().copied());
            }
        }
        module
            .nets
            .retain(|net| net.public || net.bits.iter().any(|bit| seen.contains(bit)));
        self.drivers.clear();
        self.made.clear();
        for (index, cell) in module.instances.iter().enumerate() {
            for conn in cell.conns.iter().filter(|conn| conn.dir == Some(Dir::Out)) {
                for (offset, bit) in conn.bits.iter().enumerate() {
                    if let BitRef::Wire(wire) = bit {
                        self.drivers.insert(
                            *wire,
                            Driver {
                                cell: index,
                                port: conn.port.clone(),
                                offset,
                            },
                        );
                    }
                }
            }
        }
    }

    /// `en ? a : z`, onto the bits `y`.
    pub fn tribuf(&mut self, a: Sig, en: Sig, y: Sig) {
        let width = a.len() as u64;
        self.cell(
            "$tribuf",
            vec![("WIDTH", number(width))],
            vec![("A", Dir::In, a), ("EN", Dir::In, en), ("Y", Dir::Out, y)],
        );
    }

    /// `a` as it is onto the bits `y`: a connection.
    pub fn drive(&mut self, a: Sig, y: Sig) {
        let width = y.len() as u64;
        self.cell(
            "$pos",
            vec![
                ("A_SIGNED", number(0)),
                ("A_WIDTH", number(width)),
                ("Y_WIDTH", number(width)),
            ],
            vec![("A", Dir::In, a), ("Y", Dir::Out, y)],
        );
    }

    /// Bits of `a` from a place `b` (signed if said), `width` of them; X
    /// past its ends: a select whose place is not a constant.
    pub fn shiftx(&mut self, a: Sig, b: Sig, b_signed: bool, width: u32) -> Sig {
        let y = self.wires(width);
        let params = vec![
            ("A_SIGNED", number(0)),
            ("B_SIGNED", number(u64::from(b_signed))),
            ("A_WIDTH", number(a.len() as u64)),
            ("B_WIDTH", number(b.len() as u64)),
            ("Y_WIDTH", number(u64::from(width))),
        ];
        self.cell(
            "$shiftx",
            params,
            vec![
                ("A", Dir::In, a),
                ("B", Dir::In, b),
                ("Y", Dir::Out, y.clone()),
            ],
        );
        y
    }

    /// An instance of a module.
    pub fn instance(&mut self, name: &str, kind: &str, conns: Vec<(String, Sig)>) {
        self.module.instances.push(ir::Instance {
            name: name.to_owned(),
            kind: kind.to_owned(),
            public: true,
            params: BTreeMap::new(),
            conns: conns
                .into_iter()
                .map(|(port, bits)| Conn {
                    port,
                    dir: None,
                    bits,
                })
                .collect(),
            src: None,
        });
    }
}

/// A cell of one operand on a constant, as the cell would give it.
pub fn fold_unary(kind: &str, value: &Value, signed: bool, width: u32) -> Value {
    match kind {
        "$not" => ops::not(&ops::resize(value, width, signed)),
        "$neg" => ops::neg(&ops::resize(value, width, signed)),
        "$pos" => ops::resize(value, width, signed),
        "$logic_not" => ops::resize(
            &ops::bool_value(ops::truth(value).map(|on| !on)),
            width,
            false,
        ),
        "$reduce_bool" => ops::resize(&ops::bool_value(ops::truth(value)), width, false),
        "$reduce_and" => ops::resize(&ops::reduce("&", value), width, false),
        "$reduce_or" => ops::resize(&ops::reduce("|", value), width, false),
        "$reduce_xor" => ops::resize(&ops::reduce("^", value), width, false),
        _ => ops::resize(&ops::reduce("~^", value), width, false),
    }
}

/// One side that settles a cell of two, whatever the other: `0 && x`,
/// `1 || x`, `x & 0`, `x | ~0`, as `opt_expr` folds them.
pub fn settle(
    kind: &str,
    a: &[BitRef],
    b: &[BitRef],
    signed: (bool, bool),
    width: u32,
) -> Option<Value> {
    for side in [a, b] {
        let Some(value) = value_of(side) else {
            continue;
        };
        let unsigned = !signed.0 && !signed.1 && side.len() as u32 >= width;
        let settled = match kind {
            "$logic_and" if ops::truth(&value) == Some(false) => Some(Value::from_u64(width, 0)),
            "$logic_or" if ops::truth(&value) == Some(true) => {
                Some(ops::resize(&Value::from_u64(1, 1), width, false))
            }
            "$and"
                if unsigned
                    && value
                        .bits()
                        .take(width as usize)
                        .all(|bit| bit == Bit::Zero) =>
            {
                Some(Value::from_u64(width, 0))
            }
            "$or" if unsigned && value.bits().take(width as usize).all(|bit| bit == Bit::One) => {
                Some(Value::filled(width, Bit::One))
            }
            _ => None,
        };
        if settled.is_some() {
            return settled;
        }
    }
    None
}

const UNARY: &[&str] = &[
    "$not",
    "$neg",
    "$pos",
    "$logic_not",
    "$reduce_bool",
    "$reduce_and",
    "$reduce_or",
    "$reduce_xor",
    "$reduce_xnor",
];
const BINARY: &[&str] = &[
    "$add",
    "$sub",
    "$mul",
    "$div",
    "$mod",
    "$and",
    "$or",
    "$xor",
    "$xnor",
    "$pow",
    "$shl",
    "$sshl",
    "$shr",
    "$sshr",
    "$eq",
    "$ne",
    "$eqx",
    "$nex",
    "$lt",
    "$le",
    "$gt",
    "$ge",
    "$logic_and",
    "$logic_or",
];

/// What a cell gives, if its inputs settle it: bits, constants or the
/// inputs it passes on.
pub fn evaluate(cell: &ir::Instance) -> Option<Sig> {
    let number = |name: &str| match cell.params.get(name) {
        Some(Param::Bits(value)) => value.to_u64(),
        _ => None,
    };
    let kind = cell.kind.as_str();
    let a = Builder::port(cell, "A");
    if UNARY.contains(&kind) {
        let value = value_of(&a)?;
        return Some(constant(&fold_unary(
            kind,
            &value,
            number("A_SIGNED")? == 1,
            number("Y_WIDTH")? as u32,
        )));
    }
    if BINARY.contains(&kind) {
        let b = Builder::port(cell, "B");
        let signed = (number("A_SIGNED")? == 1, number("B_SIGNED")? == 1);
        let width = number("Y_WIDTH")? as u32;
        if let (Some(left), Some(right)) = (value_of(&a), value_of(&b)) {
            return Some(constant(&fold(kind, &left, &right, signed, width)));
        }
        return settle(kind, &a, &b, signed, width).map(|value| constant(&value));
    }
    let b = Builder::port(cell, "B");
    let s = Builder::port(cell, "S");
    match kind {
        "$mux" => match s[0] {
            BitRef::Const(Bit::Zero) => Some(a),
            BitRef::Const(Bit::One) => Some(b),
            _ if a == b => Some(a),
            _ => None,
        },
        "$pmux" => {
            let width = a.len();
            let mut chosen = None;
            for (j, select) in s.iter().enumerate() {
                match select {
                    BitRef::Const(Bit::Zero) => {}
                    BitRef::Const(Bit::One) if chosen.is_none() => chosen = Some(j),
                    _ => return None,
                }
            }
            Some(match chosen {
                Some(j) => b[j * width..(j + 1) * width].to_vec(),
                None => a,
            })
        }
        _ => None,
    }
}

/// A cell of two operands on constants, as the cell would give it.
pub fn fold(
    kind: &str,
    left: &Value,
    right: &Value,
    (a_signed, b_signed): (bool, bool),
    width: u32,
) -> Value {
    let signed = a_signed && b_signed;
    // The operands of most cells taken to the result's width.
    let wide = |value: &Value, signed: bool| ops::resize(value, width, signed);
    let both = |width: u32| {
        (
            ops::resize(left, width, signed),
            ops::resize(right, width, signed),
        )
    };
    let compared = || {
        let size = left.width().max(right.width());
        both(size)
    };
    let one = |value: Option<bool>| ops::resize(&ops::bool_value(value), width, false);
    match kind {
        "$add" => ops::add(&wide(left, signed), &wide(right, signed)),
        "$sub" => ops::sub(&wide(left, signed), &wide(right, signed)),
        "$mul" => ops::mul(&wide(left, signed), &wide(right, signed)),
        "$div" => ops::divide(&wide(left, signed), &wide(right, signed), signed, false),
        "$mod" => ops::divide(&wide(left, signed), &wide(right, signed), signed, true),
        "$and" => ops::and(&wide(left, signed), &wide(right, signed)),
        "$or" => ops::or(&wide(left, signed), &wide(right, signed)),
        "$xor" => ops::xor(&wide(left, signed), &wide(right, signed)),
        "$xnor" => ops::not(&ops::xor(&wide(left, signed), &wide(right, signed))),
        "$pow" => ops::power(&wide(left, a_signed), right, a_signed, b_signed),
        "$shl" | "$sshl" => ops::shift(&wide(left, a_signed), right, "<<", false),
        "$shr" => ops::shift(&wide(left, a_signed), right, ">>", false),
        "$sshr" => ops::shift(&wide(left, a_signed), right, ">>>", a_signed),
        "$eq" | "$ne" => {
            let (a, b) = compared();
            let same = ops::equal(&a, &b);
            one(if kind == "$eq" {
                same
            } else {
                same.map(|on| !on)
            })
        }
        "$eqx" | "$nex" => {
            let (a, b) = compared();
            let same = ops::same(&a, &b);
            one(Some(if kind == "$eqx" { same } else { !same }))
        }
        "$lt" | "$le" | "$gt" | "$ge" => {
            let (a, b) = compared();
            let op = match kind {
                "$lt" => "<",
                "$le" => "<=",
                "$gt" => ">",
                _ => ">=",
            };
            one(ops::compare(&a, &b, op, signed))
        }
        "$logic_and" | "$logic_or" => {
            let (a, b) = (ops::truth(left), ops::truth(right));
            let value = if kind == "$logic_and" {
                match (a, b) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                }
            } else {
                match (a, b) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                }
            };
            one(value)
        }
        _ => Value::filled(width, Bit::X),
    }
}
