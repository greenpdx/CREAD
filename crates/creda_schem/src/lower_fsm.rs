//! A state machine lowered to cells: a register of the state's code, a
//! compare of it with each state's code, the next state chosen by the
//! transitions in their order, and the outputs chosen likewise.
//!
//! Every state is found by comparing the register with its whole code,
//! whatever the encoding, so that a code no state has is no state: the
//! machine stays in it, or with `safe` goes to its start, and its
//! outputs are their defaults.

use std::collections::BTreeMap;

use creda_core::Value;
use creda_core::ir::{self, BitRef, Param};

use crate::cond::{Binary, Cond, Unary};
use crate::fsm::{Encoding, Fsm, ResetKind};
use crate::lower::{cell, number};
use crate::model::{Dir, Module};

/// The width of the register and each state's code in it.
pub fn codes(fsm: &Fsm) -> (u32, Vec<u64>) {
    let count = fsm.states.len().max(1) as u64;
    match fsm.encoding {
        Encoding::OneHot => (
            count as u32,
            (0..fsm.states.len() as u64)
                .map(|index| 1 << index)
                .collect(),
        ),
        encoding => {
            let width = (64 - (count - 1).leading_zeros()).max(1);
            let code = |index: u64| match encoding {
                Encoding::Gray => index ^ (index >> 1),
                _ => index,
            };
            (width, (0..fsm.states.len() as u64).map(code).collect())
        }
    }
}

/// What the cells are made from: the wires of each port, by name, and
/// where new wires and cells go.
struct Builder<'a> {
    lowered: &'a mut ir::Module,
    ports: BTreeMap<String, Vec<BitRef>>,
    count: usize,
}

fn constant(value: u64, width: u32) -> Vec<BitRef> {
    Value::from_u64(width, value)
        .bits()
        .map(BitRef::Const)
        .collect()
}

impl Builder<'_> {
    fn fresh(&mut self, width: u32) -> Vec<BitRef> {
        let range = self.lowered.wire_count..self.lowered.wire_count + width;
        self.lowered.wire_count += width;
        range.map(BitRef::Wire).collect()
    }

    fn name(&mut self) -> String {
        self.count += 1;
        format!("fsm${}", self.count)
    }

    fn push(
        &mut self,
        kind: &str,
        params: &[(&str, Param)],
        conns: Vec<(&str, ir::Dir, Vec<BitRef>)>,
    ) {
        let name = self.name();
        self.lowered
            .instances
            .push(cell(&name, kind, params, conns));
    }

    fn unary(&mut self, kind: &str, a: Vec<BitRef>, width: u32) -> Vec<BitRef> {
        let y = self.fresh(width);
        let params = [
            ("A_SIGNED", number(0)),
            ("A_WIDTH", number(a.len() as u64)),
            ("Y_WIDTH", number(u64::from(width))),
        ];
        use ir::Dir::{In, Out};
        self.push(kind, &params, vec![("A", In, a), ("Y", Out, y.clone())]);
        y
    }

    fn binary(&mut self, kind: &str, a: Vec<BitRef>, b: Vec<BitRef>, width: u32) -> Vec<BitRef> {
        let y = self.fresh(width);
        let params = [
            ("A_SIGNED", number(0)),
            ("B_SIGNED", number(0)),
            ("A_WIDTH", number(a.len() as u64)),
            ("B_WIDTH", number(b.len() as u64)),
            ("Y_WIDTH", number(u64::from(width))),
        ];
        use ir::Dir::{In, Out};
        self.push(
            kind,
            &params,
            vec![("A", In, a), ("B", In, b), ("Y", Out, y.clone())],
        );
        y
    }

    /// `if select { when_one } else { when_zero }`.
    fn mux(
        &mut self,
        select: Vec<BitRef>,
        when_zero: Vec<BitRef>,
        when_one: Vec<BitRef>,
    ) -> Vec<BitRef> {
        let y = self.fresh(when_zero.len() as u32);
        use ir::Dir::{In, Out};
        self.push(
            "$mux",
            &[("WIDTH", number(when_zero.len() as u64))],
            vec![
                ("A", In, when_zero),
                ("B", In, when_one),
                ("S", In, select),
                ("Y", Out, y.clone()),
            ],
        );
        y
    }

    /// The choice of one of `cases` by the one bit of `select` that is
    /// 1, or `otherwise` with none, into the wires `into`. A `$mux` for
    /// each case, not one `$pmux`: with the state unknown, as at power-up,
    /// a `$mux` still gives what every case agrees on, as the `case` of
    /// Verilog does where its branches give the same.
    fn pick(
        &mut self,
        select: Vec<BitRef>,
        cases: Vec<Vec<BitRef>>,
        otherwise: Vec<BitRef>,
        into: Vec<BitRef>,
    ) {
        use ir::Dir::{In, Out};
        let mut value = otherwise;
        for (bit, case) in select.into_iter().zip(cases) {
            value = self.mux(vec![bit], value, case);
        }
        let width = value.len() as u64;
        self.push(
            "$pos",
            &[
                ("A_SIGNED", number(0)),
                ("A_WIDTH", number(width)),
                ("Y_WIDTH", number(width)),
            ],
            vec![("A", In, value), ("Y", Out, into)],
        );
    }

    /// The wires of an expression's value, as wide as it is.
    fn cond(&mut self, cond: &Cond, widths: &BTreeMap<String, u32>) -> Vec<BitRef> {
        let width = cond
            .width(widths)
            .expect("checked by the machine's problems");
        match cond {
            Cond::Number(value, width) => constant(*value, *width),
            Cond::Input(name) => self.ports[name].clone(),
            Cond::Bits(name, high, low) => {
                self.ports[name][*low as usize..=*high as usize].to_vec()
            }
            Cond::Unary(op, operand) => {
                let a = self.cond(operand, widths);
                let kind = match op {
                    Unary::Not => "$logic_not",
                    Unary::Invert => "$not",
                    Unary::Negate => "$neg",
                };
                self.unary(kind, a, width)
            }
            Cond::Binary(op, left, right) => {
                let (a, b) = (self.cond(left, widths), self.cond(right, widths));
                let kind = match op {
                    Binary::Or => "$or",
                    Binary::Xor => "$xor",
                    Binary::And => "$and",
                    Binary::LogicOr => "$logic_or",
                    Binary::LogicAnd => "$logic_and",
                    Binary::Eq => "$eq",
                    Binary::Ne => "$ne",
                    Binary::Lt => "$lt",
                    Binary::Le => "$le",
                    Binary::Gt => "$gt",
                    Binary::Ge => "$ge",
                    Binary::Shl => "$shl",
                    Binary::Shr => "$shr",
                    Binary::Add => "$add",
                    Binary::Sub => "$sub",
                };
                self.binary(kind, a, b, width)
            }
        }
    }

    /// A value for an output of `width` bits: its wires, widened with
    /// zeros.
    fn value(&mut self, text: &str, width: u32, widths: &BTreeMap<String, u32>) -> Vec<BitRef> {
        let cond = crate::cond::parse(text).expect("checked by the machine's problems");
        let mut bits = self.cond(&cond, widths);
        bits.extend(constant(0, width - bits.len() as u32));
        bits
    }
}

/// Adds the cells of a module's state machine to its lowered body, whose
/// ports have their wires. The state's code is a net called `state`, or
/// `state_` if a port has that name.
pub(crate) fn lower(module: &Module, fsm: &Fsm, lowered: &mut ir::Module) -> Result<(), String> {
    use ir::Dir::{In, Out};
    let ports: BTreeMap<String, Vec<BitRef>> = lowered
        .ports
        .iter()
        .map(|port| (port.name.clone(), port.bits.clone()))
        .collect();
    let by_id = |id: &str| {
        module
            .ports
            .iter()
            .find(|port| port.id == id)
            .map(|port| ports[&port.name].clone())
            .expect("checked by the machine's problems")
    };
    let widths: BTreeMap<String, u32> = module
        .ports
        .iter()
        .filter(|port| port.dir == Dir::In)
        .map(|port| (port.name.clone(), ports[&port.name].len() as u32))
        .collect();
    if fsm.states.is_empty() {
        return Err("the state machine has no states".to_owned());
    }
    let mut build = Builder {
        lowered,
        ports: ports.clone(),
        count: 0,
    };

    // The register, and each state found in it.
    let (width, codes) = codes(fsm);
    let index = |id: &str| {
        fsm.states
            .iter()
            .position(|state| state.id == id)
            .expect("checked by the machine's problems")
    };
    let state = build.fresh(width);
    let taken: Vec<&str> = build
        .lowered
        .nets
        .iter()
        .map(|net| net.name.as_str())
        .collect();
    let net_name = if taken.contains(&"state") {
        "state_"
    } else {
        "state"
    };
    build.lowered.nets.push(ir::Net {
        name: net_name.to_owned(),
        bits: state.clone(),
        public: true,
        init: None,
        src: None,
    });
    let in_state: Vec<Vec<BitRef>> = codes
        .iter()
        .map(|code| build.binary("$eq", state.clone(), constant(*code, width), 1))
        .collect();
    let one = || constant(1, 1);
    let conditions: Vec<Vec<BitRef>> = fsm
        .transitions
        .iter()
        .map(|transition| match transition.when.trim() {
            "" => one(),
            text => {
                let cond = crate::cond::parse(text).expect("checked by the machine's problems");
                build.cond(&cond, &widths)
            }
        })
        .collect();

    // In each state, the transitions out of it from the last to the
    // first, each chosen over what comes after it: the first that holds
    // is taken, and with none the machine stays.
    let start = codes[index(&fsm.start)];
    let mut next_cases = Vec::new();
    for (number, each) in fsm.states.iter().enumerate() {
        let mut next = constant(codes[number], width);
        for (transition, condition) in fsm.transitions.iter().zip(&conditions).rev() {
            if transition.from == each.id {
                let to = constant(codes[index(&transition.to)], width);
                next = build.mux(condition.clone(), next, to);
            }
        }
        next_cases.push(next);
    }
    let otherwise = match fsm.safe {
        true => constant(start, width),
        false => state.clone(),
    };
    let next = build.fresh(width);
    build.pick(in_state.concat(), next_cases, otherwise, next.clone());

    let clock = by_id(&fsm.clock);
    let mut params = vec![
        ("WIDTH", number(u64::from(width))),
        ("CLK_POLARITY", number(1)),
    ];
    let mut conns = vec![("CLK", In, clock)];
    let kind = match &fsm.reset {
        None => "$dff",
        Some(reset) => {
            let polarity = number(u64::from(!reset.low));
            let value = Param::Bits(Value::from_u64(width, start));
            let (polarity_name, value_name, port, kind) = match reset.kind {
                ResetKind::Sync => ("SRST_POLARITY", "SRST_VALUE", "SRST", "$sdff"),
                ResetKind::Async => ("ARST_POLARITY", "ARST_VALUE", "ARST", "$adff"),
            };
            params.extend([(polarity_name, polarity), (value_name, value)]);
            conns.push((port, In, by_id(&reset.port)));
            kind
        }
    };
    conns.extend([("D", In, next), ("Q", Out, state.clone())]);
    let name = build.name();
    build
        .lowered
        .instances
        .push(cell(&name, kind, &params, conns));

    // Each output: in each state, what the transition taken sets, else
    // what the state sets, else the default; in a code no state has, the
    // default.
    for port in module.ports.iter().filter(|port| port.dir == Dir::Out) {
        let into = build.ports[&port.name].clone();
        let bits = into.len() as u32;
        let default = match fsm.defaults.get(&port.id) {
            Some(text) => build.value(text, bits, &widths),
            None => constant(0, bits),
        };
        let set_anywhere = fsm
            .states
            .iter()
            .any(|state| state.outputs.contains_key(&port.id))
            || fsm
                .transitions
                .iter()
                .any(|transition| transition.outputs.contains_key(&port.id));
        if !set_anywhere {
            build.pick(Vec::new(), Vec::new(), default, into);
            continue;
        }
        let mut cases = Vec::new();
        for each in &fsm.states {
            let base = match each.outputs.get(&port.id) {
                Some(text) => build.value(text, bits, &widths),
                None => default.clone(),
            };
            // From the last transition out to the first: the first that
            // holds is the one taken, and sets the output if it says.
            let mut value = base.clone();
            for (transition, condition) in fsm.transitions.iter().zip(&conditions).rev() {
                if transition.from != each.id {
                    continue;
                }
                let taken = match transition.outputs.get(&port.id) {
                    Some(text) => build.value(text, bits, &widths),
                    None => base.clone(),
                };
                value = build.mux(condition.clone(), value, taken);
            }
            cases.push(value);
        }
        build.pick(in_state.concat(), cases, default, into);
    }
    Ok(())
}
