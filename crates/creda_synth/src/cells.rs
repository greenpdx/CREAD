//! Cells as Yosys's library has them, made into a module being built: or,
//! where every bit they take is a constant, worked out at once.

use std::collections::BTreeMap;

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

/// The module being made: its wires, nets and cells.
pub struct Builder {
    pub module: ir::Module,
    count: usize,
}

impl Builder {
    pub fn new(name: &str) -> Self {
        Builder {
            module: ir::Module {
                name: name.to_owned(),
                ..ir::Module::default()
            },
            count: 0,
        }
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
            let value = match kind {
                "$not" => ops::not(&ops::resize(&value, width, signed)),
                "$neg" => ops::neg(&ops::resize(&value, width, signed)),
                "$pos" => ops::resize(&value, width, signed),
                "$logic_not" => ops::resize(
                    &ops::bool_value(ops::truth(&value).map(|on| !on)),
                    width,
                    false,
                ),
                "$reduce_bool" => ops::resize(&ops::bool_value(ops::truth(&value)), width, false),
                "$reduce_and" => ops::resize(&ops::reduce("&", &value), width, false),
                "$reduce_or" => ops::resize(&ops::reduce("|", &value), width, false),
                "$reduce_xor" => ops::resize(&ops::reduce("^", &value), width, false),
                _ => ops::resize(&ops::reduce("~^", &value), width, false),
            };
            return constant(&value);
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
        y
    }

    /// `kind` of two operands, each as wide as the cell takes it.
    pub fn binary(&mut self, kind: &str, a: Sig, b: Sig, signed: (bool, bool), width: u32) -> Sig {
        if let (Some(left), Some(right)) = (value_of(&a), value_of(&b)) {
            return constant(&fold(kind, &left, &right, signed, width));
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
        let width = a.len() as u32;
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
        y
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
