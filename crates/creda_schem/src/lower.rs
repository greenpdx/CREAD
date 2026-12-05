//! Lowering: from a project of schematic modules to the bit level netlist
//! IR, where a net of width W is W wires. From there the simulator takes
//! over unchanged.
//!
//! A module with parameters is lowered once for each set of values it is
//! instantiated with. This is also where a schematic is checked as a
//! circuit: every width is worked out, and a pin connected to a net of
//! another width, or an input left open, is an error that names the
//! instance and the pin.

use std::collections::BTreeMap;
use std::fmt;

use creda_core::Value;
use creda_core::ir::{self, BitRef, Conn, Design, Param};

use crate::library::{self, Block};
use crate::model::{Dir, Instance, Module, Project};

/// The widest signal a schematic may have. A slip in a width expression
/// should be an error, not a request for a gigabyte.
const MAX_WIDTH: u64 = 1 << 20;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LowerError {
    /// The module the problem is in.
    pub module: String,
    pub what: String,
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "module `{}`: {}", self.module, self.what)
    }
}

impl std::error::Error for LowerError {}

/// Lowers a project, starting from its top module with its default
/// parameters.
pub fn lower(project: &Project) -> Result<Design, LowerError> {
    let mut lowering = Lowering {
        project,
        modules: Vec::new(),
        done: BTreeMap::new(),
        stack: Vec::new(),
    };
    let top = lowering.module(&project.top, &BTreeMap::new(), &project.top)?;
    let top = lowering
        .modules
        .iter()
        .position(|module| module.name == top)
        .expect("just lowered");
    Ok(Design {
        modules: lowering.modules,
        top,
    })
}

type Values = BTreeMap<String, u64>;

struct Lowering<'a> {
    project: &'a Project,
    modules: Vec<ir::Module>,
    /// The IR name of each module already lowered, by its name and
    /// parameter values.
    done: BTreeMap<(String, Vec<(String, u64)>), String>,
    /// The modules being lowered, outermost first, to catch one that
    /// contains itself.
    stack: Vec<String>,
}

fn dir(dir: Dir) -> ir::Dir {
    match dir {
        Dir::In => ir::Dir::In,
        Dir::Out => ir::Dir::Out,
        Dir::InOut => ir::Dir::InOut,
    }
}

fn wires(range: std::ops::Range<u32>) -> Vec<BitRef> {
    range.map(BitRef::Wire).collect()
}

pub(crate) fn number(value: u64) -> Param {
    Param::Bits(Value::from_u64(32, value))
}

/// One cell of the netlist.
pub(crate) fn cell(
    name: &str,
    kind: &str,
    params: &[(&str, Param)],
    conns: Vec<(&str, ir::Dir, Vec<BitRef>)>,
) -> ir::Instance {
    ir::Instance {
        name: name.to_owned(),
        kind: kind.to_owned(),
        public: true,
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        conns: conns
            .into_iter()
            .map(|(port, dir, bits)| Conn {
                port: port.to_owned(),
                dir: Some(dir),
                bits,
            })
            .collect(),
        src: None,
    }
}

impl Lowering<'_> {
    /// Lowers `name` with the parameter values `given`, and returns the
    /// name of the IR module. `user` is the module asking, for errors.
    fn module(&mut self, name: &str, given: &Values, user: &str) -> Result<String, LowerError> {
        let fail = |module: &str, what: String| LowerError {
            module: module.to_owned(),
            what,
        };
        let Some(module) = self.project.modules.get(name) else {
            return Err(fail(
                user,
                format!("there is no module `{name}` in the project"),
            ));
        };
        if let Some(problem) = module.problems().first() {
            return Err(fail(name, problem.clone()));
        }
        // A Verilog block is a netlist already: its modules join the
        // design as they are, once.
        if let Some(imported) = &module.verilog {
            if let Some(given) = given.keys().next() {
                return Err(fail(
                    user,
                    format!(
                        "`{name}` is Verilog, and its parameters were fixed when it was imported: it cannot be given `{given}` here"
                    ),
                ));
            }
            let key = (name.to_owned(), Vec::new());
            if let Some(done) = self.done.get(&key) {
                return Ok(done.clone());
            }
            let (modules, top) = crate::verilog::modules(name, imported);
            self.modules.extend(modules);
            self.done.insert(key, top.clone());
            return Ok(top);
        }

        // Parameter values: what the instance gave, or the default, which
        // may use the parameters before it.
        let mut values = Values::new();
        let mut defaults = Values::new();
        for param in &module.params {
            let default = param.default.eval(&defaults).map_err(|error| {
                fail(
                    name,
                    format!(
                        "the default of parameter `{}`, `{}`: {error}",
                        param.name, param.default
                    ),
                )
            })?;
            defaults.insert(param.name.clone(), default);
            let value = match given.get(&param.name) {
                Some(value) => *value,
                None => param
                    .default
                    .eval(&values)
                    .expect("it evaluated a moment ago"),
            };
            values.insert(param.name.clone(), value);
        }
        if let Some(unknown) = given.keys().find(|name| !values.contains_key(*name)) {
            return Err(fail(
                user,
                format!("module `{name}` has no parameter `{unknown}`"),
            ));
        }

        let key = (
            name.to_owned(),
            values
                .iter()
                .map(|(name, value)| (name.clone(), *value))
                .collect::<Vec<_>>(),
        );
        if let Some(done) = self.done.get(&key) {
            return Ok(done.clone());
        }
        // The plain name for the default values, and the values spelled
        // out otherwise.
        let ir_name = if values == defaults {
            name.to_owned()
        } else {
            let values: Vec<String> = values
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            format!("{name}#({})", values.join(","))
        };
        if self.stack.contains(&ir_name) {
            return Err(fail(
                name,
                "the module contains an instance of itself".into(),
            ));
        }
        self.stack.push(ir_name.clone());
        let lowered = self.body(module, &values, &ir_name)?;
        self.stack.pop();
        self.modules.push(lowered);
        self.done.insert(key, ir_name.clone());
        Ok(ir_name)
    }

    fn body(
        &mut self,
        module: &Module,
        values: &Values,
        ir_name: &str,
    ) -> Result<ir::Module, LowerError> {
        let fail = |what: String| LowerError {
            module: module.name.clone(),
            what,
        };
        let mut lowered = ir::Module {
            name: ir_name.to_owned(),
            ..ir::Module::default()
        };

        // Every port and net gets a run of wires as wide as it is.
        let mut signals: BTreeMap<&str, (std::ops::Range<u32>, &str)> = BTreeMap::new();
        let ports = module
            .ports
            .iter()
            .map(|port| (&port.id, &port.name, &port.width, Some(port.dir)));
        let nets = module
            .nets
            .iter()
            .map(|net| (&net.id, &net.name, &net.width, None));
        for (id, name, width, port_dir) in ports.chain(nets) {
            let width = match width.eval(values) {
                Ok(width @ 1..=MAX_WIDTH) => width as u32,
                Ok(width) => {
                    return Err(fail(format!(
                        "`{name}` has width {width}; a width is from 1 to {MAX_WIDTH}"
                    )));
                }
                Err(error) => {
                    return Err(fail(format!("the width of `{name}`, `{width}`: {error}")));
                }
            };
            let range = lowered.wire_count..lowered.wire_count + width;
            lowered.wire_count += width;
            if let Some(port_dir) = port_dir {
                lowered.ports.push(ir::Port {
                    name: name.clone(),
                    dir: dir(port_dir),
                    bits: wires(range.clone()),
                });
            }
            lowered.nets.push(ir::Net {
                name: name.clone(),
                bits: wires(range.clone()),
                public: true,
                init: None,
                src: None,
            });
            signals.insert(id, (range, name));
        }

        // A state machine is its cells, and has no instances.
        if let Some(fsm) = &module.fsm {
            crate::lower_fsm::lower(module, fsm, &mut lowered).map_err(fail)?;
            return Ok(lowered);
        }

        for instance in &module.instances {
            let at = |what: String| fail(format!("instance `{}`: {what}", instance.name));
            let mut given = Values::new();
            for (name, value) in &instance.params {
                let value = value
                    .eval(values)
                    .map_err(|error| at(format!("parameter `{name}`, `{value}`: {error}")))?;
                given.insert(name.clone(), value);
            }
            // The wires on a pin of the given width: those of the signal
            // it is connected to, or `None` if it is not connected.
            let connect = |pin: &str, width: u64, lowered: &mut ir::Module, open: bool| {
                let Some(signal) = instance.conn.get(pin) else {
                    // An open output drives wires nothing reads.
                    if !open {
                        return Ok(None);
                    }
                    let range = lowered.wire_count..lowered.wire_count + width as u32;
                    lowered.wire_count += width as u32;
                    return Ok(Some(wires(range)));
                };
                let (range, name) = &signals[signal.as_str()];
                if u64::from(range.len() as u32) != width {
                    return Err(at(format!(
                        "pin `{pin}` is {width} bits wide and `{name}` is {}",
                        range.len()
                    )));
                }
                Ok(Some(wires(range.clone())))
            };

            if let Some(block) = library::block(&instance.of) {
                let mut params = Values::new();
                for (name, default) in &block.params {
                    params.insert(
                        (*name).to_owned(),
                        given.get(*name).copied().unwrap_or(*default),
                    );
                }
                if let Some(unknown) = given.keys().find(|name| !params.contains_key(*name)) {
                    return Err(at(format!(
                        "a `{}` has no parameter `{unknown}`",
                        block.name
                    )));
                }
                // The pins it has with the values it is given: a gate
                // has as many inputs as it says.
                let block_pins = block.pins_for(&params);
                if let Some(unknown) = instance
                    .conn
                    .keys()
                    .find(|pin| block_pins.iter().all(|each| each.name != *pin))
                {
                    return Err(at(format!("a `{}` has no pin `{unknown}`", block.name)));
                }
                let mut pins: BTreeMap<&str, Vec<BitRef>> = BTreeMap::new();
                for pin in &block_pins {
                    let width = match pin.width.eval(&params) {
                        Ok(width @ 1..=MAX_WIDTH) => width,
                        Ok(width) => {
                            return Err(at(format!(
                                "pin `{}` would be {width} bits wide",
                                pin.name
                            )));
                        }
                        Err(error) => {
                            return Err(at(format!("the width of pin `{}`: {error}", pin.name)));
                        }
                    };
                    match connect(pin.name, width, &mut lowered, pin.dir == Dir::Out)? {
                        Some(bits) => {
                            pins.insert(pin.name, bits);
                        }
                        None if pin.optional => {}
                        None => {
                            return Err(at(format!("input pin `{}` is not connected", pin.name)));
                        }
                    }
                }
                let mut fresh = |width: usize| {
                    let range = lowered.wire_count..lowered.wire_count + width as u32;
                    lowered.wire_count += width as u32;
                    wires(range)
                };
                let memory = module.memories.get(&instance.id).map(String::as_str);
                let cells =
                    block_cells(&block, instance, &params, pins, memory, &mut fresh).map_err(at)?;
                lowered.instances.extend(cells);
                continue;
            }

            // An instance of another module of the project.
            if !self.project.modules.contains_key(&instance.of) {
                return Err(at(format!(
                    "there is no block or module named `{}`",
                    instance.of
                )));
            }
            let child_name = self.module(&instance.of, &given, &module.name)?;
            let child = self
                .modules
                .iter()
                .find(|module| module.name == child_name)
                .expect("just lowered");
            let child_ports: Vec<(String, ir::Dir, u64)> = child
                .ports
                .iter()
                .map(|port| (port.name.clone(), port.dir, port.bits.len() as u64))
                .collect();
            if let Some(unknown) = instance
                .conn
                .keys()
                .find(|pin| child_ports.iter().all(|port| port.0 != **pin))
            {
                return Err(at(format!(
                    "module `{}` has no port `{unknown}`",
                    instance.of
                )));
            }
            let mut conns = Vec::new();
            for (port, port_dir, width) in child_ports {
                match connect(&port, width, &mut lowered, port_dir == ir::Dir::Out)? {
                    Some(bits) => conns.push(Conn {
                        port,
                        dir: None,
                        bits,
                    }),
                    None => return Err(at(format!("input port `{port}` is not connected"))),
                }
            }
            lowered.instances.push(ir::Instance {
                name: instance.name.clone(),
                kind: child_name,
                public: true,
                params: BTreeMap::new(),
                conns,
                src: None,
            });
        }
        Ok(lowered)
    }
}

/// The cells a block becomes. `pins` has the wires on each connected pin.
fn block_cells(
    block: &Block,
    instance: &Instance,
    params: &BTreeMap<String, u64>,
    mut pins: BTreeMap<&str, Vec<BitRef>>,
    memory: Option<&str>,
    fresh: &mut dyn FnMut(usize) -> Vec<BitRef>,
) -> Result<Vec<ir::Instance>, String> {
    use ir::Dir::{In, Out};
    let name = instance.name.as_str();
    let param = |name: &str| params[name];
    // The optional pins of a register, taken first: they may be absent.
    let (enable, reset) = (pins.remove("EN"), pins.remove("RST"));
    let second = pins.remove("RADDR2");
    // A carry or borrow in: 0 when nothing is on it.
    let carry_in = pins.remove("CIN").or_else(|| pins.remove("BIN"));
    let mut pin = |name: &str| pins.remove(name).expect("checked connected");
    // A value that must fit the width it is given.
    let constant = |what: &str, value: u64, width: u64| -> Result<Value, String> {
        if width < 64 && value >> width != 0 {
            return Err(format!("{what} {value} does not fit in {width} bits"));
        }
        Ok(Value::from_u64(width as u32, value))
    };
    let unary = |kind: &str, a: Vec<BitRef>, y: Vec<BitRef>| {
        let params = [
            ("A_SIGNED", number(0)),
            ("A_WIDTH", number(a.len() as u64)),
            ("Y_WIDTH", number(y.len() as u64)),
        ];
        cell(name, kind, &params, vec![("A", In, a), ("Y", Out, y)])
    };
    let binary = |kind: &str, signed: u64, a: Vec<BitRef>, b: Vec<BitRef>, y: Vec<BitRef>| {
        let params = [
            ("A_SIGNED", number(signed)),
            ("B_SIGNED", number(signed)),
            ("A_WIDTH", number(a.len() as u64)),
            ("B_WIDTH", number(b.len() as u64)),
            ("Y_WIDTH", number(y.len() as u64)),
        ];
        cell(
            name,
            kind,
            &params,
            vec![("A", In, a), ("B", In, b), ("Y", Out, y)],
        )
    };

    // A gate of several inputs is a chain of cells of two: the first
    // two inputs into the first, and each further input into the next.
    // One that inverts has a `$not` after the last. The cell that drives
    // the output has the instance's name, and those before it are
    // numbered under it.
    if crate::library::GATES.contains(&block.name) {
        let kind = match block.name {
            "and" | "nand" => "$and",
            "or" | "nor" => "$or",
            _ => "$xor",
        };
        let count = block.count(params);
        let inputs: Vec<Vec<BitRef>> = crate::library::LETTERS[..count]
            .iter()
            .map(|letter| pin(letter))
            .collect();
        let y = pin("Y");
        let two = |name: &str, a: Vec<BitRef>, b: Vec<BitRef>, y: Vec<BitRef>| {
            let params = [
                ("A_SIGNED", number(0)),
                ("B_SIGNED", number(0)),
                ("A_WIDTH", number(a.len() as u64)),
                ("B_WIDTH", number(b.len() as u64)),
                ("Y_WIDTH", number(y.len() as u64)),
            ];
            cell(
                name,
                kind,
                &params,
                vec![("A", In, a), ("B", In, b), ("Y", Out, y)],
            )
        };
        let mut cells = Vec::new();
        let mut so_far = inputs[0].clone();
        for (step, next) in inputs[1..].iter().enumerate() {
            let last = step + 2 == count && !block.inverts;
            let (out, cell_name) = match last {
                true => (y.clone(), name.to_owned()),
                false => (fresh(y.len()), format!("{name}${}", step + 1)),
            };
            cells.push(two(&cell_name, so_far, next.clone(), out.clone()));
            so_far = out;
        }
        if block.inverts {
            cells.push(unary("$not", so_far, y));
        }
        return Ok(cells);
    }

    // The other blocks that are more than one cell.
    let zeros = |width: usize| -> Vec<BitRef> {
        let value = Value::zeros(width as u32);
        value.bits().map(BitRef::Const).collect()
    };
    let numbered = |value: u64, width: usize| -> Vec<BitRef> {
        let value = Value::from_u64(width as u32, value);
        value.bits().map(BitRef::Const).collect()
    };
    let arith = |name: &str, kind: &str, a: Vec<BitRef>, b: Vec<BitRef>, y: Vec<BitRef>| {
        let params = [
            ("A_SIGNED", number(0)),
            ("B_SIGNED", number(0)),
            ("A_WIDTH", number(a.len() as u64)),
            ("B_WIDTH", number(b.len() as u64)),
            ("Y_WIDTH", number(y.len() as u64)),
        ];
        cell(
            name,
            kind,
            &params,
            vec![("A", In, a), ("B", In, b), ("Y", Out, y)],
        )
    };
    match block.name {
        // With a carry or borrow in or out: A and B one bit wider, and
        // the carry or borrow in added or taken away from that. The top
        // bit of the result is the carry out, or the borrow: below zero.
        // With neither, the one cell of a plain `add` or `sub`.
        "add" | "sub" => {
            let (kind, out_pin) = match block.name {
                "add" => ("$add", "COUT"),
                _ => ("$sub", "BOUT"),
            };
            let (a, b, y, carry_out) = (pin("A"), pin("B"), pin("Y"), pin(out_pin));
            if carry_in.is_none() && !instance.conn.contains_key(out_pin) {
                return Ok(vec![arith(name, kind, a, b, y)]);
            }
            let mut out = y;
            out.extend(carry_out);
            return Ok(match carry_in {
                Some(carry_in) => {
                    let first = fresh(out.len());
                    vec![
                        arith(&format!("{name}$1"), kind, a, b, first.clone()),
                        arith(name, kind, first, carry_in, out),
                    ]
                }
                None => vec![arith(name, kind, a, b, out)],
            });
        }
        // Its inputs side by side, the first the upper bits: from the
        // last up, each put above what is below it.
        "join" => {
            let count = block.count(params);
            let inputs: Vec<Vec<BitRef>> = crate::library::LETTERS[..count]
                .iter()
                .map(|letter| pin(letter))
                .collect();
            let y = pin("Y");
            let mut cells = Vec::new();
            let mut below = inputs[count - 1].clone();
            for (step, above) in inputs[..count - 1].iter().rev().enumerate() {
                let last = step + 2 == count;
                let (out, cell_name) = match last {
                    true => (y.clone(), name.to_owned()),
                    false => (
                        fresh(below.len() + above.len()),
                        format!("{name}${}", step + 1),
                    ),
                };
                let params = [
                    ("A_WIDTH", number(below.len() as u64)),
                    ("B_WIDTH", number(above.len() as u64)),
                ];
                let conns = vec![
                    ("A", In, below),
                    ("B", In, above.clone()),
                    ("Y", Out, out.clone()),
                ];
                cells.push(cell(&cell_name, "$concat", &params, conns));
                below = out;
            }
            return Ok(cells);
        }
        // Which input is 1, the last if several are: nothing to begin
        // with, and each input in turn, if it is 1, its own number in
        // place of what the ones before it gave.
        "encoder" => {
            let count = block.count(params);
            let inputs: Vec<Vec<BitRef>> = crate::library::LETTERS[..count]
                .iter()
                .map(|letter| pin(letter))
                .collect();
            let (y, any) = (pin("Y"), pin("ANY"));
            let all: Vec<BitRef> = inputs.iter().flatten().cloned().collect();
            let reduce = [
                ("A_SIGNED", number(0)),
                ("A_WIDTH", number(all.len() as u64)),
                ("Y_WIDTH", number(1)),
            ];
            let mut cells = vec![cell(
                &format!("{name}$any"),
                "$reduce_or",
                &reduce,
                vec![("A", In, all), ("Y", Out, any)],
            )];
            let mut so_far = zeros(y.len());
            for (step, input) in inputs.iter().enumerate().skip(1) {
                let last = step + 1 == count;
                let (out, cell_name) = match last {
                    true => (y.clone(), name.to_owned()),
                    false => (fresh(y.len()), format!("{name}${step}")),
                };
                let conns = vec![
                    ("A", In, so_far),
                    ("B", In, numbered(step as u64, y.len())),
                    ("S", In, input.clone()),
                    ("Y", Out, out.clone()),
                ];
                cells.push(cell(
                    &cell_name,
                    "$mux",
                    &[("WIDTH", number(y.len() as u64))],
                    conns,
                ));
                so_far = out;
            }
            return Ok(cells);
        }
        _ => {}
    }

    if block.name == "alu" {
        return alu_cells(
            name,
            params,
            pin("A"),
            pin("B"),
            pin("OP"),
            carry_in,
            alu_outputs(&mut pin),
            fresh,
        );
    }

    let one = match block.name {
        "buf" => unary("$pos", pin("A"), pin("Y")),
        "reduce_xor" => unary("$reduce_xor", pin("A"), pin("Y")),
        "neg" => unary("$neg", pin("A"), pin("Y")),
        "mul" => binary(
            "$mul",
            u64::from(param("SIGNED") != 0),
            pin("A"),
            pin("B"),
            pin("Y"),
        ),
        "shl" => arith(name, "$shl", pin("A"), pin("B"), pin("Y")),
        // The amount is never signed; what is shifted may be, and then
        // its sign comes in at the top.
        "shr" => {
            let signed = param("SIGNED") != 0;
            let (a, b, y) = (pin("A"), pin("B"), pin("Y"));
            let params = [
                ("A_SIGNED", number(u64::from(signed))),
                ("B_SIGNED", number(0)),
                ("A_WIDTH", number(a.len() as u64)),
                ("B_WIDTH", number(b.len() as u64)),
                ("Y_WIDTH", number(y.len() as u64)),
            ];
            let kind = if signed { "$sshr" } else { "$shr" };
            cell(
                name,
                kind,
                &params,
                vec![("A", In, a), ("B", In, b), ("Y", Out, y)],
            )
        }
        "ne" => binary("$ne", 0, pin("A"), pin("B"), pin("Y")),
        "le" => binary(
            "$le",
            u64::from(param("SIGNED") != 0),
            pin("A"),
            pin("B"),
            pin("Y"),
        ),
        "extend" => {
            let (from, to) = (param("IN_WIDTH"), param("WIDTH"));
            if to < from {
                return Err(format!(
                    "it would make its input of {from} bits narrower, {to} bits: a tap does that"
                ));
            }
            let params = [
                ("A_SIGNED", number(u64::from(param("SIGNED") != 0))),
                ("A_WIDTH", number(from)),
                ("Y_WIDTH", number(to)),
            ];
            cell(
                name,
                "$pos",
                &params,
                vec![("A", In, pin("A")), ("Y", Out, pin("Y"))],
            )
        }
        // Two inputs are the cell there is for two. More are a table
        // of as many words as the select can name, the inputs first
        // and zeros after them.
        "mux" => {
            let count = block.count(params);
            let inputs: Vec<Vec<BitRef>> = crate::library::LETTERS[..count]
                .iter()
                .map(|letter| pin(letter))
                .collect();
            let (select, y) = (pin("S"), pin("Y"));
            let width = y.len();
            match count {
                2 => {
                    let conns = vec![
                        ("A", In, inputs[0].clone()),
                        ("B", In, inputs[1].clone()),
                        ("S", In, select),
                        ("Y", Out, y),
                    ];
                    cell(name, "$mux", &[("WIDTH", number(width as u64))], conns)
                }
                _ => {
                    let words = 1usize << select.len();
                    let mut table: Vec<BitRef> = inputs.into_iter().flatten().collect();
                    table.extend(zeros((words - count) * width));
                    let params = [
                        ("WIDTH", number(width as u64)),
                        ("S_WIDTH", number(select.len() as u64)),
                    ];
                    let conns = vec![("A", In, table), ("S", In, select), ("Y", Out, y)];
                    cell(name, "$bmux", &params, conns)
                }
            }
        }
        // One bit, EN or a constant 1, sent to the output that A names.
        // The outputs past the last it has go nowhere.
        "decoder" => {
            let count = block.count(params);
            let select = pin("A");
            let words = 1usize << select.len();
            let mut outs: Vec<BitRef> = crate::library::OUTS[..count]
                .iter()
                .flat_map(|name| pin(name))
                .collect();
            outs.extend(fresh(words - count));
            let data = enable.clone().unwrap_or_else(|| numbered(1, 1));
            let params = [
                ("WIDTH", number(1)),
                ("S_WIDTH", number(select.len() as u64)),
            ];
            let conns = vec![("A", In, data), ("S", In, select), ("Y", Out, outs)];
            cell(name, "$demux", &params, conns)
        }
        "tristate" => {
            let enable = enable.clone().ok_or("input pin `EN` is not connected")?;
            let conns = vec![
                ("A", In, pin("A")),
                ("EN", In, enable),
                ("Y", Out, pin("Y")),
            ];
            cell(name, "$tribuf", &[("WIDTH", number(param("WIDTH")))], conns)
        }
        "const" => {
            let value = constant("the value", param("VALUE"), param("WIDTH"))?;
            let bits: Vec<BitRef> = value.bits().map(BitRef::Const).collect();
            unary("$pos", bits, pin("Y"))
        }
        "not" => unary("$not", pin("A"), pin("Y")),
        "reduce_and" => unary("$reduce_and", pin("A"), pin("Y")),
        "reduce_or" => unary("$reduce_or", pin("A"), pin("Y")),
        "eq" => binary("$eq", 0, pin("A"), pin("B"), pin("Y")),
        "lt" => binary(
            "$lt",
            u64::from(param("SIGNED") != 0),
            pin("A"),
            pin("B"),
            pin("Y"),
        ),
        "mux2" => {
            let conns = vec![
                ("A", In, pin("A")),
                ("B", In, pin("B")),
                ("S", In, pin("S")),
                ("Y", Out, pin("Y")),
            ];
            cell(name, "$mux", &[("WIDTH", number(param("WIDTH")))], conns)
        }
        "slice" => {
            let (offset, width, from) = (param("OFFSET"), param("WIDTH"), param("IN_WIDTH"));
            if offset + width > from {
                return Err(format!(
                    "bits {} to {offset} are past the end of its input, which is {from} bits wide",
                    offset + width - 1
                ));
            }
            let params = [
                ("OFFSET", number(offset)),
                ("A_WIDTH", number(from)),
                ("Y_WIDTH", number(width)),
            ];
            cell(
                name,
                "$slice",
                &params,
                vec![("A", In, pin("A")), ("Y", Out, pin("Y"))],
            )
        }
        "reg" => {
            // Which flop depends on which of the optional pins are used,
            // and whether its reset waits for the clock.
            let width = param("WIDTH");
            let rising = u64::from(param("FALLING") == 0);
            let at_once = param("ASYNC") != 0;
            let mut params = vec![("WIDTH", number(width)), ("CLK_POLARITY", number(rising))];
            let mut conns = vec![("CLK", In, pin("CLK"))];
            if let Some(reset) = reset.clone() {
                let value = constant("the reset value", param("RESET_VALUE"), width)?;
                let (polarity, value_name, port) = match at_once {
                    true => ("ARST_POLARITY", "ARST_VALUE", "ARST"),
                    false => ("SRST_POLARITY", "SRST_VALUE", "SRST"),
                };
                params.extend([(polarity, number(1)), (value_name, Param::Bits(value))]);
                conns.push((port, In, reset));
            }
            if let Some(enable) = enable.clone() {
                params.push(("EN_POLARITY", number(1)));
                conns.push(("EN", In, enable));
            }
            conns.extend([("D", In, pin("D")), ("Q", Out, pin("Q"))]);
            let kind = match (reset.is_some(), at_once, enable.is_some()) {
                (false, _, false) => "$dff",
                (false, _, true) => "$dffe",
                (true, false, false) => "$sdff",
                (true, false, true) => "$sdffe",
                (true, true, false) => "$adff",
                (true, true, true) => "$adffe",
            };
            cell(name, kind, &params, conns)
        }
        "latch" => {
            let enable = enable.clone().ok_or("input pin `EN` is not connected")?;
            let params = [
                ("WIDTH", number(param("WIDTH"))),
                ("EN_POLARITY", number(1)),
            ];
            let conns = vec![
                ("EN", In, enable),
                ("D", In, pin("D")),
                ("Q", Out, pin("Q")),
            ];
            cell(name, "$dlatch", &params, conns)
        }
        "sr_latch" => {
            let params = [
                ("WIDTH", number(param("WIDTH"))),
                ("SET_POLARITY", number(1)),
                ("CLR_POLARITY", number(1)),
            ];
            let conns = vec![
                ("SET", In, pin("S")),
                ("CLR", In, pin("R")),
                ("Q", Out, pin("Q")),
            ];
            cell(name, "$sr", &params, conns)
        }
        "ram" | "rom" => {
            let (width, abits) = (param("WIDTH"), param("ADDR_WIDTH"));
            if abits > 20 {
                return Err(format!(
                    "{abits} address bits is more than a memory here may have, 20"
                ));
            }
            let size = 1u64 << abits;
            let init = match memory {
                Some(text) => crate::file::read_memory(text, width as u32, size)
                    .map_err(|error| format!("its contents: {error}"))?,
                None => Value::filled((size * width) as u32, creda_core::Bit::X),
            };
            let bits = |count: u64, value: u64| Param::Bits(Value::from_u64(count as u32, value));
            let ones = |count: u64| Param::Bits(Value::filled(count as u32, creda_core::Bit::One));
            let unknown = |count: u64| Param::Bits(Value::filled(count as u32, creda_core::Bit::X));
            let one = numbered(1, 1);
            let zero = zeros(1);
            // Its read ports: an address each, and the data each gives.
            let mut reads = Vec::new();
            let (write, clocked) = match block.name {
                "ram" => {
                    if second.is_none() && instance.conn.contains_key("RDATA2") {
                        return Err(
                            "`RDATA2` is connected and `RADDR2` is not: the second read needs an address"
                                .to_owned(),
                        );
                    }
                    reads.push((pin("RADDR"), pin("RDATA")));
                    let data2 = pin("RDATA2");
                    if let Some(address) = second.clone() {
                        reads.push((address, data2));
                    }
                    let clock = pin("CLK");
                    let enable: Vec<BitRef> =
                        std::iter::repeat_n(pin("WE")[0], width as usize).collect();
                    let write = (clock.clone(), enable, pin("WADDR"), pin("WDATA"));
                    (Some(write), (param("READ") != 0).then_some(clock))
                }
                _ => {
                    reads.push((pin("ADDR"), pin("DATA")));
                    (None, None)
                }
            };
            let count = reads.len() as u64;
            let writes = u64::from(write.is_some());
            let read_clock: Vec<BitRef> = (0..count)
                .flat_map(|_| clocked.clone().unwrap_or_else(|| zero.clone()))
                .collect();
            let repeat = |bit: &Vec<BitRef>, count: u64| -> Vec<BitRef> {
                (0..count).flat_map(|_| bit.clone()).collect()
            };
            let params = [
                ("MEMID", Param::Str(format!("\\{name}"))),
                ("SIZE", number(size)),
                ("OFFSET", number(0)),
                ("ABITS", number(abits)),
                ("WIDTH", number(width)),
                ("INIT", Param::Bits(init)),
                ("RD_PORTS", number(count)),
                (
                    "RD_CLK_ENABLE",
                    bits(count, if clocked.is_some() { u64::MAX } else { 0 }),
                ),
                ("RD_CLK_POLARITY", ones(count)),
                ("RD_TRANSPARENCY_MASK", bits(count * writes, 0)),
                ("RD_COLLISION_X_MASK", bits(count * writes, 0)),
                ("RD_WIDE_CONTINUATION", bits(count, 0)),
                ("RD_CE_OVER_SRST", bits(count, 0)),
                ("RD_ARST_VALUE", unknown(count * width)),
                ("RD_SRST_VALUE", unknown(count * width)),
                ("RD_INIT_VALUE", unknown(count * width)),
                ("WR_PORTS", number(writes)),
                ("WR_CLK_ENABLE", ones(writes)),
                ("WR_CLK_POLARITY", ones(writes)),
                ("WR_PRIORITY_MASK", bits(writes * writes, 0)),
                ("WR_WIDE_CONTINUATION", bits(writes, 0)),
            ];
            let (write_clock, write_enable, write_address, write_data) = write.unwrap_or_default();
            let conns = vec![
                ("RD_CLK", In, read_clock),
                ("RD_EN", In, repeat(&one, count)),
                ("RD_ARST", In, repeat(&zero, count)),
                ("RD_SRST", In, repeat(&zero, count)),
                (
                    "RD_ADDR",
                    In,
                    reads
                        .iter()
                        .flat_map(|(address, _)| address.clone())
                        .collect(),
                ),
                (
                    "RD_DATA",
                    Out,
                    reads.iter().flat_map(|(_, data)| data.clone()).collect(),
                ),
                ("WR_CLK", In, write_clock),
                ("WR_EN", In, write_enable),
                ("WR_ADDR", In, write_address),
                ("WR_DATA", In, write_data),
            ];
            cell(name, "$mem_v2", &params, conns)
        }
        other => return Err(format!("the block `{other}` has no lowering")),
    };
    Ok(vec![one])
}

/// The outputs of an `alu`: `Y`, then its four flags.
fn alu_outputs(pin: &mut dyn FnMut(&str) -> Vec<BitRef>) -> [Vec<BitRef>; 5] {
    ["Y", "ZERO", "NEG", "CARRY", "OVERFLOW"].map(pin)
}

/// An `alu` as cells: each operation it keeps by its own cell, one of
/// them chosen by a one-hot select from a compare of `OP` with each code.
/// `CARRY` and `OVERFLOW` are of ADD and SUB, and 0 for the rest. ADD
/// adds the carry in, if there is one, and SUB takes it away.
#[allow(clippy::too_many_arguments)]
fn alu_cells(
    name: &str,
    params: &BTreeMap<String, u64>,
    a: Vec<BitRef>,
    b: Vec<BitRef>,
    op: Vec<BitRef>,
    carry_in: Option<Vec<BitRef>>,
    [y, zero, neg, carry, overflow]: [Vec<BitRef>; 5],
    fresh: &mut dyn FnMut(usize) -> Vec<BitRef>,
) -> Result<Vec<ir::Instance>, String> {
    use creda_core::Bit;
    use ir::Dir::{In, Out};
    let width = a.len();
    let kept = params["OPS"];
    let mut cells = Vec::new();
    let mut count = 0;
    let mut next = || {
        count += 1;
        format!("{name}${count}")
    };
    let constant = |value: u64, width: usize| -> Vec<BitRef> {
        Value::from_u64(width as u32, value)
            .bits()
            .map(BitRef::Const)
            .collect()
    };
    // A cell of two inputs, signed or not, whose output is new wires.
    let two = |cells: &mut Vec<ir::Instance>,
               kind: &str,
               signed: bool,
               a: &[BitRef],
               b: &[BitRef],
               out: usize,
               fresh: &mut dyn FnMut(usize) -> Vec<BitRef>,
               name: String| {
        let y = fresh(out);
        let params = [
            ("A_SIGNED", number(u64::from(signed))),
            ("B_SIGNED", number(u64::from(signed))),
            ("A_WIDTH", number(a.len() as u64)),
            ("B_WIDTH", number(b.len() as u64)),
            ("Y_WIDTH", number(out as u64)),
        ];
        let conns = vec![
            ("A", In, a.to_vec()),
            ("B", In, b.to_vec()),
            ("Y", Out, y.clone()),
        ];
        cells.push(cell(&name, kind, &params, conns));
        y
    };
    let one_bit =
        |cells: &mut Vec<ir::Instance>, kind: &str, a: &[BitRef], y: Vec<BitRef>, name: String| {
            let params = [
                ("A_SIGNED", number(0)),
                ("A_WIDTH", number(a.len() as u64)),
                ("Y_WIDTH", number(y.len() as u64)),
            ];
            cells.push(cell(
                &name,
                kind,
                &params,
                vec![("A", In, a.to_vec()), ("Y", Out, y)],
            ));
        };

    // The amount of a shift: as many low bits of B as it takes to count
    // the bits of A, as RISC-V takes five of 32.
    let bits = (width as u64).next_power_of_two().trailing_zeros().max(1) as usize;
    let amount: Vec<BitRef> = b.iter().take(bits.min(width)).cloned().collect();
    let sign = |bits: &[BitRef]| bits[bits.len() - 1];

    // Each operation kept, with the bit that says OP chose it.
    let mut results: Vec<BitRef> = Vec::new();
    let mut chosen: Vec<BitRef> = Vec::new();
    let is = |cells: &mut Vec<ir::Instance>,
              code: u64,
              fresh: &mut dyn FnMut(usize) -> Vec<BitRef>,
              name: String| {
        two(cells, "$eq", false, &op, &constant(code, 4), 1, fresh, name)
    };
    let mut add_or_sub: [Option<(Vec<BitRef>, Vec<BitRef>)>; 2] = [None, None];
    for (index, (op_name, code)) in crate::library::ALU_OPS.iter().enumerate() {
        if kept >> index & 1 == 0 {
            continue;
        }
        let picked = is(&mut cells, *code, fresh, next());
        let result = match *op_name {
            // One bit wider, the carry in added or taken away: the top
            // bit is the carry out of ADD, or what SUB borrowed.
            "ADD" | "SUB" => {
                let kind = if *op_name == "ADD" { "$add" } else { "$sub" };
                let mut wide = two(&mut cells, kind, false, &a, &b, width + 1, fresh, next());
                if let Some(carry_in) = &carry_in {
                    wide = two(
                        &mut cells,
                        kind,
                        false,
                        &wide,
                        carry_in,
                        width + 1,
                        fresh,
                        next(),
                    );
                }
                add_or_sub[usize::from(*op_name == "SUB")] = Some((picked.clone(), wide.clone()));
                wide[..width].to_vec()
            }
            "SLL" => two(&mut cells, "$shl", false, &a, &amount, width, fresh, next()),
            "SRL" => two(&mut cells, "$shr", false, &a, &amount, width, fresh, next()),
            "SRA" => {
                let out = fresh(width);
                let params = [
                    ("A_SIGNED", number(1)),
                    ("B_SIGNED", number(0)),
                    ("A_WIDTH", number(width as u64)),
                    ("B_WIDTH", number(amount.len() as u64)),
                    ("Y_WIDTH", number(width as u64)),
                ];
                let conns = vec![
                    ("A", In, a.clone()),
                    ("B", In, amount.clone()),
                    ("Y", Out, out.clone()),
                ];
                cells.push(cell(&next(), "$sshr", &params, conns));
                out
            }
            "SLT" | "SLTU" => {
                let less = two(
                    &mut cells,
                    "$lt",
                    *op_name == "SLT",
                    &a,
                    &b,
                    1,
                    fresh,
                    next(),
                );
                let mut out = less;
                out.extend(constant(0, width - 1));
                out
            }
            "XOR" => two(&mut cells, "$xor", false, &a, &b, width, fresh, next()),
            "OR" => two(&mut cells, "$or", false, &a, &b, width, fresh, next()),
            "AND" => two(&mut cells, "$and", false, &a, &b, width, fresh, next()),
            // ROL: A three times over, shifted left by less than two
            // words, and the middle of the top read off: A turned by the
            // amount less a whole turn.
            "ROL" => {
                let thrice: Vec<BitRef> = a.iter().chain(&a).chain(&a).cloned().collect();
                let shifted = two(
                    &mut cells,
                    "$shl",
                    false,
                    &thrice,
                    &amount,
                    3 * width,
                    fresh,
                    next(),
                );
                shifted[2 * width..].to_vec()
            }
            // The smaller or the larger, signed: S of a mux chooses B.
            "MIN" | "MAX" => {
                let less = two(&mut cells, "$lt", true, &a, &b, 1, fresh, next());
                let (when_not, when_less) = if *op_name == "MIN" {
                    (&b, &a)
                } else {
                    (&a, &b)
                };
                let out = fresh(width);
                let conns = vec![
                    ("A", In, when_not.clone()),
                    ("B", In, when_less.clone()),
                    ("S", In, less),
                    ("Y", Out, out.clone()),
                ];
                cells.push(cell(
                    &next(),
                    "$mux",
                    &[("WIDTH", number(width as u64))],
                    conns,
                ));
                out
            }
            "XNOR" => two(&mut cells, "$xnor", false, &a, &b, width, fresh, next()),
            // ORN and ANDN: with B turned over.
            _ => {
                let not_b = fresh(width);
                one_bit(&mut cells, "$not", &b, not_b.clone(), next());
                let kind = if *op_name == "ORN" { "$or" } else { "$and" };
                two(&mut cells, kind, false, &a, &not_b, width, fresh, next())
            }
        };
        results.extend(result);
        chosen.extend(picked);
    }

    // The result: the one chosen, or 0 for a code of none kept.
    match chosen.len() {
        0 => one_bit(
            &mut cells,
            "$pos",
            &constant(0, width),
            y.clone(),
            name.to_owned(),
        ),
        count => {
            let params = [
                ("WIDTH", number(width as u64)),
                ("S_WIDTH", number(count as u64)),
            ];
            let conns = vec![
                ("A", In, constant(0, width)),
                ("B", In, results),
                ("S", In, chosen),
                ("Y", Out, y.clone()),
            ];
            cells.push(cell(name, "$pmux", &params, conns));
        }
    }

    // ZERO and NEG, of the result.
    let any = fresh(1);
    one_bit(&mut cells, "$reduce_or", &y, any.clone(), next());
    one_bit(&mut cells, "$not", &any, zero, next());
    one_bit(&mut cells, "$pos", &[sign(&y)], neg, next());

    // CARRY: out of the top of ADD; for SUB, A + ~B + 1, which is 1 when
    // nothing is borrowed, A at least B. OVERFLOW: a result whose sign
    // is wrong for those of A and B.
    let not_one = |cells: &mut Vec<ir::Instance>,
                   bit: &[BitRef],
                   fresh: &mut dyn FnMut(usize) -> Vec<BitRef>,
                   name: String| {
        let out = fresh(1);
        one_bit(cells, "$not", bit, out.clone(), name);
        out
    };
    let mut carries: Vec<Vec<BitRef>> = Vec::new();
    let mut overflows: Vec<Vec<BitRef>> = Vec::new();
    let (sa, sb) = ([sign(&a)], [sign(&b)]);
    let differ = two(&mut cells, "$xor", false, &sa, &sb, 1, fresh, next());
    if let Some((picked, sum)) = add_or_sub[0].clone() {
        carries.push(two(
            &mut cells,
            "$and",
            false,
            &picked,
            &[sum[width]],
            1,
            fresh,
            next(),
        ));
        let same = not_one(&mut cells, &differ, fresh, next());
        let changed = two(
            &mut cells,
            "$xor",
            false,
            &[sum[width - 1]],
            &sa,
            1,
            fresh,
            next(),
        );
        let wrong = two(&mut cells, "$and", false, &same, &changed, 1, fresh, next());
        overflows.push(two(
            &mut cells,
            "$and",
            false,
            &picked,
            &wrong,
            1,
            fresh,
            next(),
        ));
    }
    if let Some((picked, difference)) = add_or_sub[1].clone() {
        // Nothing borrowed: A at least B and the borrow in.
        let at_least = not_one(&mut cells, &[difference[width]], fresh, next());
        carries.push(two(
            &mut cells,
            "$and",
            false,
            &picked,
            &at_least,
            1,
            fresh,
            next(),
        ));
        let changed = two(
            &mut cells,
            "$xor",
            false,
            &[difference[width - 1]],
            &sa,
            1,
            fresh,
            next(),
        );
        let wrong = two(
            &mut cells,
            "$and",
            false,
            &differ,
            &changed,
            1,
            fresh,
            next(),
        );
        overflows.push(two(
            &mut cells,
            "$and",
            false,
            &picked,
            &wrong,
            1,
            fresh,
            next(),
        ));
    }
    for (flag, parts) in [(carry, carries), (overflow, overflows)] {
        let bits: Vec<BitRef> = parts.into_iter().flatten().collect();
        match bits.len() {
            0 => one_bit(
                &mut cells,
                "$pos",
                &[BitRef::Const(Bit::Zero)],
                flag,
                next(),
            ),
            _ => one_bit(&mut cells, "$reduce_or", &bits, flag, next()),
        }
    }
    Ok(cells)
}
