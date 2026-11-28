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

fn number(value: u64) -> Param {
    Param::Bits(Value::from_u64(32, value))
}

/// One cell of the netlist.
fn cell(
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
                let cells = block_cells(&block, instance, &params, pins, &mut fresh).map_err(at)?;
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
    fresh: &mut dyn FnMut(usize) -> Vec<BitRef>,
) -> Result<Vec<ir::Instance>, String> {
    use ir::Dir::{In, Out};
    let name = instance.name.as_str();
    let param = |name: &str| params[name];
    // The optional pins of a register, taken first: they may be absent.
    let (enable, reset) = (pins.remove("EN"), pins.remove("RST"));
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
    if block.many.is_some() {
        let kind = match block.name {
            "and" | "nand" => "$and",
            "or" | "nor" => "$or",
            _ => "$xor",
        };
        let count = param("INPUTS").clamp(2, crate::library::LETTERS.len() as u64) as usize;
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

    let one = match block.name {
        "buf" => unary("$pos", pin("A"), pin("Y")),
        "const" => {
            let value = constant("the value", param("VALUE"), param("WIDTH"))?;
            let bits: Vec<BitRef> = value.bits().map(BitRef::Const).collect();
            unary("$pos", bits, pin("Y"))
        }
        "not" => unary("$not", pin("A"), pin("Y")),
        "reduce_and" => unary("$reduce_and", pin("A"), pin("Y")),
        "reduce_or" => unary("$reduce_or", pin("A"), pin("Y")),
        "add" | "sub" | "eq" => {
            binary(&format!("${}", block.name), 0, pin("A"), pin("B"), pin("Y"))
        }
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
        "join" => {
            let params = [
                ("A_WIDTH", number(param("LOW_WIDTH"))),
                ("B_WIDTH", number(param("HIGH_WIDTH"))),
            ];
            cell(
                name,
                "$concat",
                &params,
                vec![
                    ("A", In, pin("LOW")),
                    ("B", In, pin("HIGH")),
                    ("Y", Out, pin("Y")),
                ],
            )
        }
        "reg" => {
            // Which flop depends on which of the optional pins are used.
            let width = param("WIDTH");
            let mut params = vec![("WIDTH", number(width)), ("CLK_POLARITY", number(1))];
            let mut conns = vec![("CLK", In, pin("CLK"))];
            if let Some(reset) = reset.clone() {
                let value = constant("the reset value", param("RESET_VALUE"), width)?;
                params.extend([
                    ("SRST_POLARITY", number(1)),
                    ("SRST_VALUE", Param::Bits(value)),
                ]);
                conns.push(("SRST", In, reset));
            }
            if let Some(enable) = enable.clone() {
                params.push(("EN_POLARITY", number(1)));
                conns.push(("EN", In, enable));
            }
            conns.extend([("D", In, pin("D")), ("Q", Out, pin("Q"))]);
            let kind = match (reset.is_some(), enable.is_some()) {
                (false, false) => "$dff",
                (false, true) => "$dffe",
                (true, false) => "$sdff",
                (true, true) => "$sdffe",
            };
            cell(name, kind, &params, conns)
        }
        other => return Err(format!("the block `{other}` has no lowering")),
    };
    Ok(vec![one])
}
