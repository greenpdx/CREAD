//! A project's drawn modules written as Verilog a person would write,
//! part for part as the drawing is: a module's ports and wires by their
//! names, and everything it places an instance, by the instance's name.
//! Each block of the library it places is a module of its own, written
//! once for each way it is set: an `assign` for a gate or an operator,
//! an `always` for a register, a memory as an array. A state machine is
//! a `case`. Parameters stay parameters: a block's width is a parameter
//! of its module, given by the instance. A Verilog block is its own
//! source, as it was imported.
//!
//! What is written means what the drawing does: each block as its cells
//! in `lower` do (a carry out of the top, a zero past a multiplexer's
//! last input, a reset over an enable). A memory's contents come from its
//! file, by its path in the project's folder, with `$readmemh`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::cond::{Binary, Cond, Unary};
use crate::expr::Expr;
use crate::fsm::{Fsm, ResetKind};
use crate::library::{self, ALU_OPS, GATES, LETTERS, OUTS};
use crate::model::{Dir, Instance, Module, ParamDef, Port, Project};

/// The parameters of a block that shape what its Verilog is (how many
/// inputs, which edge, signed or not), not only how wide: a module of the
/// block is written for each set of their values, the rest are its
/// parameters.
const SHAPES: [&str; 5] = ["FALLING", "ASYNC", "READ", "OPS", "SIGNED"];

/// The project as Verilog: the top and every module it uses, each once,
/// those it places before it.
/// The modules of the library's blocks it places come first, each once.
pub fn write(project: &Project) -> Result<String, String> {
    let mut order = Vec::new();
    used(project, &project.top, &mut order, &mut Vec::new())?;
    let mut modules = String::new();
    let mut blocks = BTreeMap::new();
    let mut sources = BTreeSet::new();
    for name in &order {
        // A Verilog block's source once, however many blocks are of it.
        if let Some(imported) = project
            .modules
            .get(name)
            .and_then(|module| module.verilog.as_ref())
            && !sources.insert(imported.source.clone())
        {
            continue;
        }
        let (text, used) = written(project, name)?;
        blocks.extend(used);
        modules.push_str(&text);
        modules.push('\n');
    }
    let mut out = String::new();
    for text in blocks.values() {
        out.push_str(text);
        out.push('\n');
    }
    out.push_str(&modules);
    format(&out)
}

/// A Verilog block's module as its source names it, and the values of
/// its parameters it was made with, from the netlist Yosys made.
fn block_made(imported: &crate::verilog::Imported) -> (String, Vec<(String, u64)>) {
    let design = &imported.design;
    let top = design.modules[design.top].name.clone();
    let root: serde_json::Value = serde_json::from_str(&imported.netlist).unwrap_or_default();
    let mut params = Vec::new();
    if let Some(values) = root["modules"][&top]["parameter_default_values"].as_object() {
        for (name, bits) in values {
            if let Some(number) = bits
                .as_str()
                .and_then(|bits| u64::from_str_radix(bits, 2).ok())
            {
                params.push((name.clone(), number));
            }
        }
    }
    (top, params)
}

/// One module of the project as Verilog, alone: the modules of the blocks
/// it places are [`block_modules`].
pub fn write_module(project: &Project, name: &str) -> Result<String, String> {
    written(project, name).map(|(text, _)| text)
}

/// One module of the project as a file of its own: the modules of the
/// library's blocks it places first, then it. The project's modules it
/// places are named, not written: each is a file of its own too.
pub fn write_alone(project: &Project, name: &str) -> Result<String, String> {
    let (text, blocks) = written(project, name)?;
    let mut out = String::new();
    for block in blocks.values() {
        out.push_str(block);
        out.push('\n');
    }
    out.push_str(&text);
    format(&out)
}

/// The modules of the library's blocks a module of the project places,
/// by name, as Verilog.
pub fn block_modules(project: &Project, name: &str) -> Result<BTreeMap<String, String>, String> {
    written(project, name).map(|(_, blocks)| blocks)
}

/// A module as Verilog, and the modules of the blocks it places.
fn written(project: &Project, name: &str) -> Result<(String, BTreeMap<String, String>), String> {
    let module = project
        .modules
        .get(name)
        .ok_or_else(|| format!("there is no module `{name}`"))?;
    if let Some(imported) = &module.verilog {
        if imported.source.trim().is_empty() {
            return Err(format!(
                "`{name}` is a Verilog block whose Verilog is not kept with it"
            ));
        }
        return Ok((imported.source.clone(), BTreeMap::new()));
    }
    let (text, blocks) = Writer::new(project, module).module()?;
    let laid = |name: &str, text: &str| {
        creda_verilog::format(&format!("{name}.v"), text)
            .map_err(|error| format!("what was written is not Verilog: {error}"))
    };
    let blocks = blocks
        .iter()
        .map(|(name, text)| Ok((name.clone(), laid(name, text)?)))
        .collect::<Result<_, String>>()?;
    Ok((laid(name, &text)?, blocks))
}

/// In the one layout, and read back to be sure it is Verilog.
fn format(text: &str) -> Result<String, String> {
    // A Verilog block's own source is written as it was, so the whole
    // is only checked to read, not laid out again.
    let read = creda_verilog::read_text("project.v", text);
    if let Some(problem) = read.said().into_iter().next() {
        return Err(format!("what was written is not Verilog: {problem}"));
    }
    Ok(text.to_owned())
}

/// The modules a module uses, below it first, each once.
fn used(
    project: &Project,
    name: &str,
    order: &mut Vec<String>,
    stack: &mut Vec<String>,
) -> Result<(), String> {
    if order.iter().any(|done| done == name) {
        return Ok(());
    }
    if stack.iter().any(|open| open == name) {
        return Err(format!("`{name}` contains an instance of itself"));
    }
    let module = project
        .modules
        .get(name)
        .ok_or_else(|| format!("there is no module `{name}`"))?;
    stack.push(name.to_owned());
    for instance in &module.instances {
        if library::block(&instance.of).is_none() {
            used(project, &instance.of, order, stack)?;
        }
    }
    stack.pop();
    order.push(name.to_owned());
    Ok(())
}

/// Whether `expr` is written in the parameter `name`.
fn mentions(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Int(_) => false,
        Expr::Name(each) => each == name,
        Expr::Add(a, b) | Expr::Sub(a, b) | Expr::Mul(a, b) | Expr::Div(a, b) => {
            mentions(a, name) || mentions(b, name)
        }
        Expr::Clog2(a) => mentions(a, name),
    }
}

/// A name as Verilog has it: escaped if it is not a plain one.
fn ident(name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !creda_verilog::lex::is_keyword(name);
    if plain {
        name.to_owned()
    } else {
        format!("\\{name} ")
    }
}

/// A width or parameter expression as Verilog.
fn expr(value: &Expr) -> String {
    let tight = |inner: &Expr, own: u8| match inner {
        Expr::Add(..) | Expr::Sub(..) if own > 1 => format!("({})", expr(inner)),
        _ => expr(inner),
    };
    match value {
        Expr::Int(number) => number.to_string(),
        Expr::Name(name) => ident(name),
        Expr::Add(a, b) => format!("{} + {}", expr(a), tight(b, 1)),
        Expr::Sub(a, b) => format!(
            "{} - {}",
            expr(a),
            match **b {
                Expr::Add(..) | Expr::Sub(..) => format!("({})", expr(b)),
                _ => expr(b),
            }
        ),
        Expr::Mul(a, b) => format!(
            "{}*{}",
            tight(a, 2),
            match **b {
                Expr::Add(..) | Expr::Sub(..) | Expr::Mul(..) | Expr::Div(..) =>
                    format!("({})", expr(b)),
                _ => expr(b),
            }
        ),
        Expr::Div(a, b) => format!(
            "{}/{}",
            tight(a, 2),
            match **b {
                Expr::Add(..) | Expr::Sub(..) | Expr::Mul(..) | Expr::Div(..) =>
                    format!("({})", expr(b)),
                _ => expr(b),
            }
        ),
        Expr::Clog2(a) => format!("$clog2({})", expr(a)),
    }
}

/// `[W-1:0] ` for a width, nothing for one bit.
fn range(width: &Expr) -> String {
    match width {
        Expr::Int(1) => String::new(),
        Expr::Int(number) => format!("[{}:0] ", number - 1),
        other => {
            let text = expr(other);
            let simple = matches!(
                other,
                Expr::Name(_) | Expr::Mul(..) | Expr::Div(..) | Expr::Clog2(_) | Expr::Add(..)
            );
            if simple {
                format!("[{text}-1:0] ")
            } else {
                format!("[({text})-1:0] ")
            }
        }
    }
}

struct Writer<'a> {
    project: &'a Project,
    module: &'a Module,
    /// Each port's and net's name, by its ID.
    names: BTreeMap<&'a str, &'a str>,
    /// The values the module's parameters have by default, for the
    /// parameters of a block that shape what is written.
    defaults: BTreeMap<String, u64>,
    /// The signals given values in an `always`, which are `reg`s.
    regs: BTreeSet<String>,
    body: String,
    /// Declarations needed before the body: arrays, wide sums.
    decls: String,
    /// Each block placed an instance of a module of its own, written
    /// here by name; else written in the module's body itself.
    structural: bool,
    blocks: BTreeMap<String, String>,
    /// Where a memory's contents are kept in the project, when this is
    /// the module of one memory's block.
    memory_path: Option<String>,
}

impl<'a> Writer<'a> {
    fn new(project: &'a Project, module: &'a Module) -> Self {
        let mut names = BTreeMap::new();
        for port in &module.ports {
            names.insert(port.id.as_str(), port.name.as_str());
        }
        for net in &module.nets {
            names.insert(net.id.as_str(), net.name.as_str());
        }
        let mut defaults = BTreeMap::new();
        for param in &module.params {
            if let Ok(value) = param.default.eval(&defaults) {
                defaults.insert(param.name.clone(), value);
            }
        }
        Writer {
            project,
            module,
            names,
            defaults,
            regs: BTreeSet::new(),
            body: String::new(),
            decls: String::new(),
            structural: true,
            blocks: BTreeMap::new(),
            memory_path: None,
        }
    }

    fn module(mut self) -> Result<(String, BTreeMap<String, String>), String> {
        if let Some(fsm) = &self.module.fsm {
            self.machine(fsm)?;
        } else {
            for instance in &self.module.instances {
                self.instance(instance).map_err(|error| {
                    format!(
                        "module `{}`, instance `{}`: {error}",
                        self.module.name, instance.name
                    )
                })?;
            }
        }
        let module = self.module;
        let mut out = String::new();
        if !module.note.trim().is_empty() {
            for line in module.note.lines() {
                writeln!(out, "// {line}").unwrap();
            }
        }
        write!(out, "module {}", ident(&module.name)).unwrap();
        if !module.params.is_empty() {
            let params: Vec<String> = module
                .params
                .iter()
                .map(|param| {
                    format!(
                        "parameter {} = {}",
                        ident(&param.name),
                        expr(&param.default)
                    )
                })
                .collect();
            write!(out, " #({})", params.join(", ")).unwrap();
        }
        let ports: Vec<String> = module
            .ports
            .iter()
            .map(|port| {
                let dir = match port.dir {
                    Dir::In => "input",
                    Dir::Out => "output",
                    Dir::InOut => "inout",
                };
                let kind = if self.regs.contains(&port.name) {
                    "reg "
                } else {
                    ""
                };
                format!("{dir} {kind}{}{}", range(&port.width), ident(&port.name))
            })
            .collect();
        writeln!(out, " ({});", ports.join(", ")).unwrap();
        for net in &module.nets {
            let kind = if self.regs.contains(&net.name) {
                "reg"
            } else {
                "wire"
            };
            let note = if net.note.trim().is_empty() {
                String::new()
            } else {
                format!(" // {}", net.note.trim())
            };
            writeln!(
                out,
                "{kind} {}{};{note}",
                range(&net.width),
                ident(&net.name)
            )
            .unwrap();
        }
        out.push_str(&self.decls);
        out.push_str(&self.body);
        out.push_str("endmodule\n");
        Ok((out, self.blocks))
    }

    // ---- a block, as an instance of a module of it ----

    /// A block of the library placed as an instance of a module of the
    /// block, the module written if it is not yet: one for each way the
    /// block is set (what shapes it, and which of its optional inputs are
    /// connected), its width and the like its parameters. A memory with
    /// contents has a module of its own.
    fn structural(&mut self, instance: &Instance, block: &library::Block) -> Result<(), String> {
        let shapes = |param: &str| {
            SHAPES.contains(&param) || block.many.is_some_and(|(many, _, _)| many == param)
        };
        let contents = self.module.memories.get(&instance.id).cloned();
        let mut shape: Vec<(String, u64)> = Vec::new();
        for (param, _) in &block.params {
            // A memory's contents are written for its width and depth.
            if shapes(param) || contents.is_some() {
                let mut value = self.value(instance, block, param)?;
                if let Some((many, least, most)) = block.many
                    && many == *param
                {
                    value = value.clamp(least, most);
                }
                shape.push(((*param).to_owned(), value));
            }
        }
        let mut numbers: BTreeMap<String, u64> = block
            .params
            .iter()
            .map(|(param, value)| ((*param).to_owned(), *value))
            .collect();
        numbers.extend(shape.iter().cloned());
        let pins = block.pins_for(&numbers);
        let left_out: Vec<&str> = pins
            .iter()
            .filter(|pin| pin.optional && !instance.conn.contains_key(pin.name))
            .map(|pin| pin.name)
            .collect();
        let passed: Vec<(&str, u64)> = block
            .params_for(&numbers)
            .into_iter()
            .filter(|(param, _)| !shape.iter().any(|(each, _)| each == param))
            .collect();

        // Its name: the block's, unless Verilog has that word, then how
        // it is set where that is not as it comes.
        // SystemVerilog keeps more words than Verilog does: `const` too.
        let kept = |word: &str| {
            creda_verilog::lex::is_keyword(word)
                || [
                    "const", "logic", "bit", "byte", "int", "type", "string", "enum", "struct",
                    "union", "unique", "priority", "final", "alias",
                ]
                .contains(&word)
        };
        let mut name = match kept(block.name) {
            true => format!("creda_{}", block.name),
            false => block.name.to_owned(),
        };
        let plain = |text: &str| -> String {
            text.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect()
        };
        if contents.is_some() {
            name = format!(
                "{name}_{}_{}",
                plain(&self.module.name),
                plain(&instance.name)
            );
        } else {
            for (param, value) in &shape {
                let default = block
                    .params
                    .iter()
                    .find(|(each, _)| each == param)
                    .map(|(_, value)| *value);
                if default != Some(*value) {
                    name = format!("{name}_{}{value}", param.to_lowercase());
                }
            }
        }
        for pin in &left_out {
            name = format!("{name}_no{}", pin.to_lowercase());
        }

        if !self.blocks.contains_key(&name) {
            let ports: Vec<Port> = pins
                .iter()
                .filter(|pin| !left_out.contains(&pin.name))
                .map(|pin| Port {
                    id: format!("p_{}", pin.name),
                    name: pin.name.to_owned(),
                    dir: pin.dir,
                    width: pin.width.clone(),
                    side: Default::default(),
                    show: Default::default(),
                    note: String::new(),
                    start: None,
                })
                .collect();
            let mut params: BTreeMap<String, Expr> = shape
                .iter()
                .map(|(param, value)| (param.clone(), Expr::Int(*value)))
                .collect();
            for (param, _) in &passed {
                params.insert((*param).to_owned(), Expr::Name((*param).to_owned()));
            }
            let core = Instance {
                id: "u_core".into(),
                name: "core".into(),
                of: block.name.to_owned(),
                params,
                conn: ports
                    .iter()
                    .map(|port| (port.name.clone(), port.id.clone()))
                    .collect(),
                note: String::new(),
            };
            let mut module = Module {
                name: name.clone(),
                note: format!("CReda's block `{}`: {}", block.name, block.summary),
                // What it is set by that its pins' widths are written in
                // (a decoder's outputs, a memory's width) is a parameter of
                // it still, as it is set.
                params: passed
                    .iter()
                    .map(|(param, value)| ((*param).to_owned(), *value))
                    .chain(
                        shape
                            .iter()
                            .filter(|(param, _)| {
                                contents.is_some()
                                    || pins.iter().any(|pin| mentions(&pin.width, param))
                            })
                            .cloned(),
                    )
                    .map(|(name, value)| ParamDef {
                        name,
                        default: Expr::Int(value),
                    })
                    .collect(),
                ports,
                instances: vec![core],
                ..Module::default()
            };
            if let Some(text) = &contents {
                module.memories.insert("u_core".into(), text.clone());
            }
            let mut writer = Writer::new(self.project, &module);
            writer.structural = false;
            if contents.is_some() {
                writer.memory_path =
                    Some(crate::file::memory_path(&self.module.name, &instance.name));
            }
            let (text, _) = writer.module()?;
            self.blocks.insert(name.clone(), text);
        }

        for note in instance.note.lines().filter(|line| !line.trim().is_empty()) {
            self.line(format!("// {}", note.trim()));
        }
        let given: Vec<String> = passed
            .iter()
            .map(|(param, _)| {
                format!(
                    ".{}({})",
                    ident(param),
                    expr(&self.param(instance, block, param))
                )
            })
            .collect();
        let given = match given.is_empty() {
            true => String::new(),
            false => format!(" #({})", given.join(", ")),
        };
        let conns: Vec<String> = pins
            .iter()
            .filter(|pin| !left_out.contains(&pin.name))
            .map(|pin| {
                format!(
                    ".{}({})",
                    ident(pin.name),
                    self.on(instance, pin.name).unwrap_or_default()
                )
            })
            .collect();
        self.line(format!(
            "{}{given} {} ({});",
            ident(&name),
            self.instance_name(instance),
            conns.join(", ")
        ));
        Ok(())
    }

    // ---- an instance ----

    /// An instance's name as written: its own, unless a port or a wire of
    /// the module has it, which Verilog does not let them share: then
    /// with `_i` after it.
    fn instance_name(&self, instance: &Instance) -> String {
        let taken = self.names.values().any(|name| *name == instance.name);
        ident(&match taken {
            true => format!("{}_i", instance.name),
            false => instance.name.clone(),
        })
    }

    /// The signal on a pin, by its name, if the pin is connected.
    fn on(&self, instance: &Instance, pin: &str) -> Option<String> {
        let id = instance.conn.get(pin)?;
        self.names.get(id.as_str()).map(|name| ident(name))
    }

    fn needs(&self, instance: &Instance, pin: &str) -> Result<String, String> {
        self.on(instance, pin)
            .ok_or_else(|| format!("input pin `{pin}` is not connected"))
    }

    /// A parameter of a block's instance, as written: given, or its
    /// default.
    fn param(&self, instance: &Instance, block: &library::Block, name: &str) -> Expr {
        match instance.params.get(name) {
            Some(value) => value.clone(),
            None => Expr::Int(
                block
                    .params
                    .iter()
                    .find(|(each, _)| *each == name)
                    .map_or(0, |(_, value)| *value),
            ),
        }
    }

    /// Its value with the module's parameters at their defaults: for what
    /// shapes the Verilog (how many inputs, signed or not).
    fn value(
        &self,
        instance: &Instance,
        block: &library::Block,
        name: &str,
    ) -> Result<u64, String> {
        self.param(instance, block, name)
            .eval(&self.defaults)
            .map_err(|error| format!("parameter `{name}`: {error}"))
    }

    fn line(&mut self, text: String) {
        self.body.push_str(&text);
        self.body.push('\n');
    }

    fn instance(&mut self, instance: &Instance) -> Result<(), String> {
        let Some(block) = library::block(&instance.of) else {
            return self.placed(instance);
        };
        if self.structural {
            return self.structural(instance, &block);
        }
        let name = ident(&instance.name);
        let names = self.names.clone();
        let on = |pin: &str| {
            instance
                .conn
                .get(pin)
                .and_then(|id| names.get(id.as_str()))
                .map(|name| ident(name))
        };
        // Its note, on a line of its own before it.
        for note in instance.note.lines().filter(|line| !line.trim().is_empty()) {
            self.line(format!("// {}", note.trim()));
        }
        let count = block
            .many
            .map(|(param, least, most)| {
                self.value(instance, &block, param)
                    .map(|value| value.clamp(least, most) as usize)
            })
            .transpose()?
            .unwrap_or(0);
        // The inputs A, B and on, of a block with as many as it is told.
        let lettered =
            GATES.contains(&block.name) || matches!(block.name, "mux" | "join" | "encoder");
        let letters: Vec<String> = match lettered {
            true => LETTERS[..count.min(16)]
                .iter()
                .map(|pin| self.needs(instance, pin))
                .collect::<Result<_, _>>()?,
            false => Vec::new(),
        };
        if GATES.contains(&block.name) {
            let Some(y) = on("Y") else { return Ok(()) };
            let op = match block.name {
                "and" | "nand" => " & ",
                "or" | "nor" => " | ",
                _ => " ^ ",
            };
            let joined = letters.join(op);
            let value = if block.inverts {
                format!("~({joined})")
            } else {
                joined
            };
            self.line(format!("assign {y} = {value};"));
            return Ok(());
        }
        let signed = |writer: &Self| -> Result<bool, String> {
            Ok(writer.value(instance, &block, "SIGNED")? != 0)
        };
        let wrap = |text: &str, signed: bool| {
            if signed {
                format!("$signed({text})")
            } else {
                text.to_owned()
            }
        };
        match block.name {
            "not" | "buf" | "neg" | "reduce_and" | "reduce_or" | "reduce_xor" => {
                let (Some(y), a) = (on("Y"), self.needs(instance, "A")?) else {
                    return Ok(());
                };
                let op = match block.name {
                    "not" => "~",
                    "buf" => "",
                    "neg" => "-",
                    "reduce_and" => "&",
                    "reduce_or" => "|",
                    _ => "^",
                };
                self.line(format!("assign {y} = {op}{a};"));
            }
            "const" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let width = self.param(instance, &block, "WIDTH");
                let value = self.param(instance, &block, "VALUE");
                let text = match (&width, &value) {
                    (Expr::Int(width), Expr::Int(value)) => format!("{width}'d{value}"),
                    _ => expr(&value),
                };
                self.line(format!("assign {y} = {text};"));
            }
            "tristate" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let (a, en) = (self.needs(instance, "A")?, self.needs(instance, "EN")?);
                let width = self.param(instance, &block, "WIDTH");
                self.line(format!(
                    "assign {y} = {en} ? {a} : {{{}{{1'bz}}}};",
                    expr(&width)
                ));
            }
            "add" | "sub" => {
                let (a, b) = (self.needs(instance, "A")?, self.needs(instance, "B")?);
                let (op, carry_in, carry_out) = match block.name {
                    "add" => ("+", "CIN", "COUT"),
                    _ => ("-", "BIN", "BOUT"),
                };
                let mut value = format!("{a} {op} {b}");
                if let Some(carry) = on(carry_in) {
                    value.push_str(&format!(" {op} {carry}"));
                }
                // With the carry or borrow out, one bit wider: its top
                // bit is that.
                let target = match (on("Y"), on(carry_out)) {
                    (Some(y), Some(carry)) => format!("{{{carry}, {y}}}"),
                    (Some(y), None) => y,
                    (None, Some(carry)) => {
                        let width = self.param(instance, &block, "WIDTH");
                        let wide = format!("{}_wide", instance.name);
                        writeln!(
                            self.decls,
                            "wire {}{};",
                            range(&Expr::Add(Box::new(width.clone()), Box::new(Expr::Int(1)))),
                            ident(&wide)
                        )
                        .unwrap();
                        self.line(format!("assign {} = {value};", ident(&wide)));
                        self.line(format!(
                            "assign {carry} = {}[{}];",
                            ident(&wide),
                            expr(&width)
                        ));
                        return Ok(());
                    }
                    (None, None) => return Ok(()),
                };
                self.line(format!("assign {target} = {value};"));
            }
            "mul" | "lt" | "le" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let signed = signed(self)?;
                let (a, b) = (
                    wrap(&self.needs(instance, "A")?, signed),
                    wrap(&self.needs(instance, "B")?, signed),
                );
                let op = match block.name {
                    "mul" => "*",
                    "lt" => "<",
                    _ => "<=",
                };
                self.line(format!("assign {y} = {a} {op} {b};"));
            }
            "eq" | "ne" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let (a, b) = (self.needs(instance, "A")?, self.needs(instance, "B")?);
                let op = if block.name == "eq" { "==" } else { "!=" };
                self.line(format!("assign {y} = {a} {op} {b};"));
            }
            "shl" | "shr" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let (a, b) = (self.needs(instance, "A")?, self.needs(instance, "B")?);
                let text = match (block.name, block.name == "shr" && signed(self)?) {
                    ("shl", _) => format!("{a} << {b}"),
                    (_, true) => format!("$signed({a}) >>> {b}"),
                    _ => format!("{a} >> {b}"),
                };
                self.line(format!("assign {y} = {text};"));
            }
            "extend" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let a = wrap(&self.needs(instance, "A")?, signed(self)?);
                self.line(format!("assign {y} = {a};"));
            }
            "slice" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let a = self.needs(instance, "A")?;
                let (offset, width) = (
                    self.param(instance, &block, "OFFSET"),
                    self.param(instance, &block, "WIDTH"),
                );
                let text = match (&offset, &width) {
                    (Expr::Int(offset), Expr::Int(1)) => format!("{a}[{offset}]"),
                    (Expr::Int(offset), Expr::Int(width)) => {
                        format!("{a}[{}:{offset}]", offset + width - 1)
                    }
                    _ => format!("{a}[{} +: {}]", expr(&offset), expr(&width)),
                };
                self.line(format!("assign {y} = {text};"));
            }
            "join" => {
                let Some(y) = on("Y") else { return Ok(()) };
                self.line(format!("assign {y} = {{{}}};", letters.join(", ")));
            }
            "mux2" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let (a, b, s) = (
                    self.needs(instance, "A")?,
                    self.needs(instance, "B")?,
                    self.needs(instance, "S")?,
                );
                self.line(format!("assign {y} = {s} ? {b} : {a};"));
            }
            "mux" => {
                let Some(y) = on("Y") else { return Ok(()) };
                let s = self.needs(instance, "S")?;
                if count == 2 {
                    self.line(format!(
                        "assign {y} = {s} ? {} : {};",
                        letters[1], letters[0]
                    ));
                } else {
                    // Each input by its number; 0 for a number past the last.
                    let mut text = String::from("0");
                    for (number, input) in letters.iter().enumerate().rev() {
                        text = format!("{s} == {number} ? {input} : {text}");
                    }
                    self.line(format!("assign {y} = {text};"));
                }
            }
            "decoder" => {
                let a = self.needs(instance, "A")?;
                let enable = on("EN");
                for (number, out) in OUTS[..count].iter().enumerate() {
                    let Some(y) = on(out) else { continue };
                    let test = format!("{a} == {number}");
                    let text = match &enable {
                        Some(enable) => format!("{enable} & ({test})"),
                        None => test,
                    };
                    self.line(format!("assign {y} = {text};"));
                }
            }
            "encoder" => {
                if let Some(any) = on("ANY") {
                    self.line(format!("assign {any} = |{{{}}};", letters.join(", ")));
                }
                if let Some(y) = on("Y") {
                    // The last that is 1: from the last down.
                    let mut text = String::from("0");
                    for (number, input) in letters.iter().enumerate().skip(1) {
                        text = format!("{input} ? {number} : {text}");
                    }
                    self.line(format!("assign {y} = {text};"));
                }
            }
            "reg" => {
                let Some(q) = on("Q") else { return Ok(()) };
                let (clock, d) = (self.needs(instance, "CLK")?, self.needs(instance, "D")?);
                let edge = if self.value(instance, &block, "FALLING")? != 0 {
                    "negedge"
                } else {
                    "posedge"
                };
                let at_once = self.value(instance, &block, "ASYNC")? != 0;
                let width = self.param(instance, &block, "WIDTH");
                let reset_value = self.param(instance, &block, "RESET_VALUE");
                let reset_text = match (&width, &reset_value) {
                    (Expr::Int(width), Expr::Int(value)) => format!("{width}'d{value}"),
                    _ => expr(&reset_value),
                };
                self.regs
                    .insert(self.names[instance.conn["Q"].as_str()].to_owned());
                let reset = on("RST");
                let enable = on("EN");
                let events = match (&reset, at_once) {
                    (Some(reset), true) => format!("{edge} {clock} or posedge {reset}"),
                    _ => format!("{edge} {clock}"),
                };
                let load = match &enable {
                    Some(enable) => format!("if ({enable}) {q} <= {d};"),
                    None => format!("{q} <= {d};"),
                };
                let body = match &reset {
                    Some(reset) => format!("if ({reset}) {q} <= {reset_text}; else {load}"),
                    None => load,
                };
                self.line(format!("always @({events})\n  {body}"));
            }
            "latch" => {
                let Some(q) = on("Q") else { return Ok(()) };
                let (d, enable) = (self.needs(instance, "D")?, self.needs(instance, "EN")?);
                self.regs
                    .insert(self.names[instance.conn["Q"].as_str()].to_owned());
                self.line(format!("always @*\n  if ({enable}) {q} = {d};"));
            }
            "sr_latch" => {
                let Some(q) = on("Q") else { return Ok(()) };
                let (set, clear) = (self.needs(instance, "S")?, self.needs(instance, "R")?);
                self.regs
                    .insert(self.names[instance.conn["Q"].as_str()].to_owned());
                // Bit by bit: R clears, S sets, and R wins.
                self.line(format!("always @*\n  {q} = ({q} | {set}) & ~{clear};"));
            }
            "ram" | "rom" => self.memory(instance, &block, &name)?,
            "alu" => self.alu(instance, &block)?,
            other => return Err(format!("the block `{other}` is not written as Verilog")),
        }
        Ok(())
    }

    fn memory(
        &mut self,
        instance: &Instance,
        block: &library::Block,
        name: &str,
    ) -> Result<(), String> {
        let names = self.names.clone();
        let on = |pin: &str| {
            instance
                .conn
                .get(pin)
                .and_then(|id| names.get(id.as_str()))
                .map(|name| ident(name))
        };
        let width = self.param(instance, block, "WIDTH");
        let address = self.param(instance, block, "ADDR_WIDTH");
        let words = match &address {
            Expr::Int(bits) => format!("0:{}", (1u64 << bits) - 1),
            other => format!("0:(1 << {})-1", expr(other)),
        };
        writeln!(self.decls, "reg {}{name} [{words}];", range(&width)).unwrap();
        // Its contents, word by word as its file gives them; those not
        // given power up unknown, as a `reg` does.
        if let Some(text) = self.module.memories.get(&instance.id) {
            let bits = width
                .eval(&self.defaults)
                .map_err(|error| format!("its width: {error}"))? as u32;
            let abits = address
                .eval(&self.defaults)
                .map_err(|error| format!("its address: {error}"))?;
            let contents = crate::file::read_memory(text, bits, 1 << abits)
                .map_err(|error| format!("its contents: {error}"))?;
            let mut lines = Vec::new();
            for word in 0..(1u64 << abits) as u32 {
                let value = contents.slice(word * bits, bits);
                if value.bits().all(|bit| bit == creda_core::Bit::X) {
                    continue;
                }
                let text = match value.to_u64() {
                    Some(number) if bits <= 64 => format!("{bits}'h{number:x}"),
                    _ => format!("{bits}'b{value}"),
                };
                lines.push(format!("  {name}[{word}] = {text};"));
            }
            if !lines.is_empty() {
                let path = self
                    .memory_path
                    .clone()
                    .unwrap_or_else(|| crate::file::memory_path(&self.module.name, &instance.name));
                self.line(format!(
                    "// {path}\ninitial begin\n{}\nend",
                    lines.join("\n")
                ));
            }
        }
        if block.name == "rom" {
            let (addr, data) = (self.needs(instance, "ADDR")?, on("DATA"));
            if let Some(data) = data {
                self.line(format!("assign {data} = {name}[{addr}];"));
            }
            return Ok(());
        }
        let clock = self.needs(instance, "CLK")?;
        let (we, waddr, wdata) = (
            self.needs(instance, "WE")?,
            self.needs(instance, "WADDR")?,
            self.needs(instance, "WDATA")?,
        );
        self.line(format!(
            "always @(posedge {clock})\n  if ({we}) {name}[{waddr}] <= {wdata};"
        ));
        let clocked = self.value(instance, block, "READ")? != 0;
        let mut reads = vec![(self.needs(instance, "RADDR")?, on("RDATA"), "RDATA")];
        if let Some(second) = on("RADDR2") {
            reads.push((second, on("RDATA2"), "RDATA2"));
        }
        for (addr, data, pin) in reads {
            let Some(data) = data else { continue };
            if clocked {
                self.regs
                    .insert(self.names[instance.conn[pin].as_str()].to_owned());
                self.line(format!(
                    "always @(posedge {clock})\n  {data} <= {name}[{addr}];"
                ));
            } else {
                self.line(format!("assign {data} = {name}[{addr}];"));
            }
        }
        Ok(())
    }

    fn alu(&mut self, instance: &Instance, block: &library::Block) -> Result<(), String> {
        let names = self.names.clone();
        let on = |pin: &str| {
            instance
                .conn
                .get(pin)
                .and_then(|id| names.get(id.as_str()))
                .map(|name| ident(name))
        };
        let (a, b, op) = (
            self.needs(instance, "A")?,
            self.needs(instance, "B")?,
            self.needs(instance, "OP")?,
        );
        let carry_in = on("CIN");
        let width = self.param(instance, block, "WIDTH");
        let w = expr(&width);
        let kept = self.value(instance, block, "OPS")?;
        let base = instance.name.clone();
        let local = |what: &str| ident(&format!("{base}_{what}"));
        let wide = range(&Expr::Add(Box::new(width.clone()), Box::new(Expr::Int(1))));
        let top = |text: &str| match &width {
            Expr::Int(number) => format!("{text}[{}]", number - 1),
            _ => format!("{text}[{w}-1]"),
        };
        let at_width = |text: &str| match &width {
            Expr::Int(number) => format!("{text}[{}]", number),
            _ => format!("{text}[{w}]"),
        };
        let low = |text: &str| match &width {
            Expr::Int(1) => format!("{text}[0]"),
            Expr::Int(number) => format!("{text}[{}:0]", number - 1),
            _ => format!("{text}[{w}-1:0]"),
        };
        // The amount of a shift: as many low bits of B as count A's bits.
        let amount = match &width {
            Expr::Int(number) => {
                let bits = number
                    .next_power_of_two()
                    .trailing_zeros()
                    .max(1)
                    .min(*number as u32);
                if bits == 1 {
                    format!("{b}[0]")
                } else {
                    format!("{b}[{}:0]", bits - 1)
                }
            }
            _ => {
                writeln!(
                    self.decls,
                    "localparam {} = {w} > 1 ? $clog2({w}) : 1;",
                    local("shift")
                )
                .unwrap();
                format!("{b}[{}-1:0]", local("shift"))
            }
        };
        writeln!(self.decls, "// {}: an ALU", instance.name).unwrap();
        let mut arms = Vec::new();
        let mut sums: [Option<String>; 2] = [None, None];
        for (index, (name, code)) in ALU_OPS.iter().enumerate() {
            if kept >> index & 1 == 0 {
                continue;
            }
            let result = match *name {
                "ADD" | "SUB" => {
                    let (sign, which) = if *name == "ADD" {
                        ("+", "sum")
                    } else {
                        ("-", "difference")
                    };
                    let held = local(which);
                    writeln!(self.decls, "wire {wide}{held};").unwrap();
                    let mut value = format!("{a} {sign} {b}");
                    if let Some(carry) = &carry_in {
                        value.push_str(&format!(" {sign} {carry}"));
                    }
                    self.line(format!("assign {held} = {value};"));
                    sums[usize::from(*name == "SUB")] = Some(held.clone());
                    low(&held)
                }
                "SLL" => format!("{a} << {amount}"),
                "SRL" => format!("{a} >> {amount}"),
                // In braces: worked out signed, though what is around it
                // is not.
                "SRA" => format!("{{$signed({a}) >>> {amount}}}"),
                "SLT" => format!("$signed({a}) < $signed({b})"),
                "SLTU" => format!("{a} < {b}"),
                "XOR" => format!("{a} ^ {b}"),
                "OR" => format!("{a} | {b}"),
                "AND" => format!("{a} & {b}"),
                // ROL: A three times over, shifted left by less than two
                // words; its top word but one is A turned.
                "ROL" => {
                    let held = local("rol");
                    let (whole, turned) = match &width {
                        Expr::Int(number) => (
                            format!("[{}:0]", 3 * number - 1),
                            format!("[{}:{}]", 3 * number - 1, 2 * number),
                        ),
                        _ => (format!("[3*({w})-1:0]"), format!("[3*({w})-1:2*({w})]")),
                    };
                    writeln!(self.decls, "wire {whole} {held};").unwrap();
                    self.line(format!("assign {held} = {{{a}, {a}, {a}}} << {amount};"));
                    format!("{held}{turned}")
                }
                "MIN" => format!("($signed({a}) < $signed({b}) ? {a} : {b})"),
                "MAX" => format!("($signed({a}) < $signed({b}) ? {b} : {a})"),
                "XNOR" => format!("~({a} ^ {b})"),
                "ORN" => format!("{a} | ~{b}"),
                _ => format!("{a} & ~{b}"),
            };
            arms.push((*code, result));
        }
        let y = on("Y");
        let result = match &y {
            Some(y) => y.clone(),
            None => {
                let held = local("y");
                writeln!(self.decls, "wire {}{held};", range(&width)).unwrap();
                held
            }
        };
        // The one OP chooses; 0 for a code of none kept.
        let mut text = String::from("0");
        for (code, value) in arms.iter().rev() {
            text = format!("{op} == 4'd{code} ? {value} : {text}");
        }
        self.line(format!("assign {result} = {text};"));
        if let Some(zero) = on("ZERO") {
            self.line(format!("assign {zero} = ~|{result};"));
        }
        if let Some(negative) = on("NEG") {
            self.line(format!("assign {negative} = {};", top(&result)));
        }
        let (sign_a, sign_b) = (top(&a), top(&b));
        let mut carries = Vec::new();
        let mut overflows = Vec::new();
        if let Some(sum) = &sums[0] {
            carries.push(format!("{op} == 4'd0 & {}", at_width(sum)));
            overflows.push(format!(
                "{op} == 4'd0 & ~({sign_a} ^ {sign_b}) & ({} ^ {sign_a})",
                top(sum)
            ));
        }
        if let Some(difference) = &sums[1] {
            carries.push(format!("{op} == 4'd8 & ~{}", at_width(difference)));
            overflows.push(format!(
                "{op} == 4'd8 & ({sign_a} ^ {sign_b}) & ({} ^ {sign_a})",
                top(difference)
            ));
        }
        for (pin, parts) in [("CARRY", carries), ("OVERFLOW", overflows)] {
            if let Some(flag) = on(pin) {
                let text = if parts.is_empty() {
                    "1'b0".to_owned()
                } else {
                    parts
                        .iter()
                        .map(|part| format!("({part})"))
                        .collect::<Vec<_>>()
                        .join(" | ")
                };
                self.line(format!("assign {flag} = {text};"));
            }
        }
        Ok(())
    }

    /// An instance of another module of the project.
    fn placed(&mut self, instance: &Instance) -> Result<(), String> {
        let module = self
            .project
            .modules
            .get(&instance.of)
            .ok_or_else(|| format!("there is no block or module named `{}`", instance.of))?;
        let mut text = ident(&module.name);
        if let Some(imported) = &module.verilog {
            // As it was made: its own name, its parameters as given then.
            let (top, params) = block_made(imported);
            text = ident(&top);
            if !params.is_empty() {
                let given: Vec<String> = params
                    .iter()
                    .map(|(name, value)| format!(".{}({value})", ident(name)))
                    .collect();
                text.push_str(&format!(" #({})", given.join(", ")));
            }
        } else if !instance.params.is_empty() {
            let given: Vec<String> = instance
                .params
                .iter()
                .map(|(name, value)| format!(".{}({})", ident(name), expr(value)))
                .collect();
            text.push_str(&format!(" #({})", given.join(", ")));
        }
        let conns: Vec<String> = module
            .ports
            .iter()
            .map(|port| {
                format!(
                    ".{}({})",
                    ident(&port.name),
                    self.on(instance, &port.name).unwrap_or_default()
                )
            })
            .collect();
        for note in instance.note.lines().filter(|line| !line.trim().is_empty()) {
            self.line(format!("// {}", note.trim()));
        }
        self.line(format!(
            "{text} {} ({});",
            self.instance_name(instance),
            conns.join(", ")
        ));
        Ok(())
    }

    // ---- a state machine ----

    fn machine(&mut self, fsm: &Fsm) -> Result<(), String> {
        let module = self.module;
        let port = |id: &str| -> Result<String, String> {
            module
                .ports
                .iter()
                .find(|port| port.id == id)
                .map(|port| ident(&port.name))
                .ok_or_else(|| format!("the machine's port `{id}` is not one of the module's"))
        };
        let widths: BTreeMap<String, u32> = module
            .ports
            .iter()
            .filter(|port| port.dir == Dir::In)
            .filter_map(|port| {
                Some((
                    port.name.clone(),
                    port.width.eval(&self.defaults).ok()? as u32,
                ))
            })
            .collect();
        let defaults = self.defaults.clone();
        let out_width = |id: &str| -> u32 {
            module
                .ports
                .iter()
                .find(|port| port.id == id)
                .and_then(|port| port.width.eval(&defaults).ok())
                .unwrap_or(1) as u32
        };
        if fsm.states.is_empty() {
            return Err("the state machine has no states".into());
        }
        let (width, codes) = crate::lower_fsm::codes(fsm);
        let index = |id: &str| {
            fsm.states
                .iter()
                .position(|state| state.id == id)
                .unwrap_or(0)
        };
        let state = ident(crate::fsm::state_name(module));
        let next = ident(&format!("{}_next", crate::fsm::state_name(module)));
        let code = |number: usize| format!("{width}'d{}", codes[number]);
        // A name for each state's code.
        let names: Vec<String> = fsm
            .states
            .iter()
            .map(|each| ident(&each.name.to_uppercase()))
            .collect();
        let distinct = names.iter().collect::<BTreeSet<_>>().len() == names.len()
            && names
                .iter()
                .all(|name| module.ports.iter().all(|port| ident(&port.name) != *name));
        let named = |number: usize| {
            if distinct {
                names[number].clone()
            } else {
                code(number)
            }
        };
        if distinct {
            let each: Vec<String> = names
                .iter()
                .enumerate()
                .map(|(number, name)| format!("{name} = {}", code(number)))
                .collect();
            writeln!(
                self.decls,
                "localparam [{}:0] {};",
                width - 1,
                each.join(", ")
            )
            .unwrap();
        }
        writeln!(self.decls, "reg [{}:0] {state}, {next};", width - 1).unwrap();
        let start = named(index(&fsm.start));
        let clock = port(&fsm.clock)?;
        match &fsm.reset {
            None => self.line(format!("always @(posedge {clock})\n  {state} <= {next};")),
            Some(reset) => {
                let name = port(&reset.port)?;
                let active = if reset.low {
                    format!("!{name}")
                } else {
                    name.clone()
                };
                let events = match reset.kind {
                    ResetKind::Async => format!(
                        "posedge {clock} or {} {name}",
                        if reset.low { "negedge" } else { "posedge" }
                    ),
                    ResetKind::Sync => format!("posedge {clock}"),
                };
                self.line(format!("always @({events})\n  if ({active}) {state} <= {start}; else {state} <= {next};"));
            }
        }
        // The next state and the outputs, from the state and the inputs.
        let outputs: Vec<&crate::model::Port> = module
            .ports
            .iter()
            .filter(|port| port.dir == Dir::Out)
            .collect();
        for output in &outputs {
            self.regs.insert(output.name.clone());
        }
        let value = |text: &str, out: u32| -> Result<String, String> {
            let cond = crate::cond::parse(text).map_err(|error| format!("`{text}`: {error}"))?;
            Ok(cond_text(&cond, out, &widths))
        };
        let default_of = |id: &str| -> Result<String, String> {
            match fsm.defaults.get(id) {
                Some(text) => value(text, out_width(id)),
                None => Ok(format!("{}'d0", out_width(id))),
            }
        };
        let mut body = String::from("always @* begin\n");
        writeln!(
            body,
            "  {next} = {};",
            if fsm.safe {
                start.clone()
            } else {
                state.clone()
            }
        )
        .unwrap();
        for output in &outputs {
            writeln!(
                body,
                "  {} = {};",
                ident(&output.name),
                default_of(&output.id)?
            )
            .unwrap();
        }
        writeln!(body, "  case ({state})").unwrap();
        for (number, each) in fsm.states.iter().enumerate() {
            writeln!(body, "    {}: begin", named(number)).unwrap();
            // A safe machine goes to its start from a code no state has;
            // in a state it has, it stays unless a transition is taken.
            if fsm.safe {
                writeln!(body, "      {next} = {state};").unwrap();
            }
            for output in &outputs {
                if let Some(text) = each.outputs.get(&output.id) {
                    writeln!(
                        body,
                        "      {} = {};",
                        ident(&output.name),
                        value(text, out_width(&output.id))?
                    )
                    .unwrap();
                }
            }
            let mut first = true;
            for transition in fsm
                .transitions
                .iter()
                .filter(|transition| transition.from == each.id)
            {
                let mut inner = format!("{next} = {};", named(index(&transition.to)));
                for output in &outputs {
                    if let Some(text) = transition.outputs.get(&output.id) {
                        write!(
                            inner,
                            " {} = {};",
                            ident(&output.name),
                            value(text, out_width(&output.id))?
                        )
                        .unwrap();
                    }
                }
                let when = transition.when.trim();
                let head = if first { "      " } else { "      else " };
                if when.is_empty() {
                    writeln!(body, "{head}begin {inner} end").unwrap();
                    break;
                }
                let cond =
                    crate::cond::parse(when).map_err(|error| format!("`{when}`: {error}"))?;
                let own = cond.width(&widths)?;
                writeln!(
                    body,
                    "{head}if ({}) begin {inner} end",
                    cond_text(&cond, own, &widths)
                )
                .unwrap();
                first = false;
            }
            writeln!(body, "    end").unwrap();
        }
        writeln!(body, "    default: ;\n  endcase\nend").unwrap();
        self.line(body.trim_end().to_owned());
        Ok(())
    }
}

/// A condition as Verilog, at `context` bits: what is its own width there
/// is wrapped in braces, so that it is worked out at its own width as the
/// machine has it, and then widened with zeros.
fn cond_text(cond: &Cond, context: u32, widths: &BTreeMap<String, u32>) -> String {
    cond_in(cond, context, widths, false)
}

/// `nested`: inside another operator, so in parentheses if it is one.
fn cond_in(cond: &Cond, context: u32, widths: &BTreeMap<String, u32>, nested: bool) -> String {
    let own = cond.width(widths).unwrap_or(1);
    let braced = own < context;
    let wrap = |text: String| {
        if braced {
            format!("{{{text}}}")
        } else if nested {
            format!("({text})")
        } else {
            text
        }
    };
    match cond {
        Cond::Number(value, width) => format!("{}'d{value}", (*width).max(context)),
        Cond::Input(name) => ident(name),
        Cond::Bits(name, high, low) if high == low => format!("{}[{high}]", ident(name)),
        Cond::Bits(name, high, low) => format!("{}[{high}:{low}]", ident(name)),
        Cond::Unary(op, operand) => {
            let inner = if *op == Unary::Not {
                operand.width(widths).unwrap_or(1)
            } else {
                own
            };
            let sign = match op {
                Unary::Not => "!",
                Unary::Invert => "~",
                Unary::Negate => "-",
            };
            let text = format!("{sign}{}", cond_in(operand, inner, widths, true));
            if braced { format!("{{{text}}}") } else { text }
        }
        Cond::Binary(op, left, right) => {
            let (lw, rw) = (
                left.width(widths).unwrap_or(1),
                right.width(widths).unwrap_or(1),
            );
            let text = |op: &str, lc: u32, rc: u32| {
                format!(
                    "{} {op} {}",
                    cond_in(left, lc, widths, true),
                    cond_in(right, rc, widths, true)
                )
            };
            match op {
                Binary::LogicOr => wrap(text("||", lw, rw)),
                Binary::LogicAnd => wrap(text("&&", lw, rw)),
                Binary::Eq | Binary::Ne | Binary::Lt | Binary::Le | Binary::Gt | Binary::Ge => {
                    let both = lw.max(rw);
                    let sign = match op {
                        Binary::Eq => "==",
                        Binary::Ne => "!=",
                        Binary::Lt => "<",
                        Binary::Le => "<=",
                        Binary::Gt => ">",
                        _ => ">=",
                    };
                    wrap(text(sign, both, both))
                }
                Binary::Shl | Binary::Shr => {
                    let sign = if *op == Binary::Shl { "<<" } else { ">>" };
                    wrap(text(sign, own, rw))
                }
                _ => {
                    let sign = match op {
                        Binary::Or => "|",
                        Binary::Xor => "^",
                        Binary::And => "&",
                        Binary::Add => "+",
                        _ => "-",
                    };
                    wrap(text(sign, own, own))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter() -> Project {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/projects/counter");
        let read = |path: &str| std::fs::read_to_string(format!("{dir}/{path}")).unwrap();
        crate::file::read_project(
            &read("creda.toml"),
            &[("counter.ron".into(), read("modules/counter.ron"))],
        )
        .unwrap()
    }

    #[test]
    fn names_and_widths_as_verilog_has_them() {
        assert_eq!(ident("q"), "q");
        assert_eq!(ident("reg"), "\\reg ");
        assert_eq!(ident("a b"), "\\a b ");
        assert_eq!(ident("2x"), "\\2x ");
        let parse = |text: &str| Expr::parse(text).unwrap();
        assert_eq!(expr(&parse("W*2 + 1")), "W*2 + 1");
        assert_eq!(expr(&parse("(W + 1)*2")), "(W + 1)*2");
        assert_eq!(expr(&parse("W - (A - 1)")), "W - (A - 1)");
        assert_eq!(expr(&parse("clog2(W)")), "$clog2(W)");
        assert_eq!(range(&Expr::Int(1)), "");
        assert_eq!(range(&Expr::Int(8)), "[7:0] ");
        assert_eq!(range(&parse("W")), "[W-1:0] ");
        assert_eq!(range(&parse("W - 1")), "[(W - 1)-1:0] ");
    }

    #[test]
    fn a_condition_worked_out_at_its_own_width() {
        let widths = BTreeMap::from([
            ("a".to_owned(), 4),
            ("b".to_owned(), 4),
            ("c".to_owned(), 8),
        ]);
        let text = |cond: &str, context: u32| {
            cond_text(&crate::cond::parse(cond).unwrap(), context, &widths)
        };
        // The sum is four bits as the machine has it: braced against the
        // eight of what it is compared with.
        assert_eq!(text("a + b == c", 1), "{a + b} == c");
        assert_eq!(text("a + b == 3", 1), "(a + b) == 4'd3");
        assert_eq!(text("a + b", 8), "{a + b}");
        assert_eq!(text("a + b", 4), "a + b");
        assert_eq!(text("!a && (b == 1)", 1), "!a && (b == 4'd1)");
        assert_eq!(text("5", 8), "8'd5");
    }

    #[test]
    fn the_counter_written() {
        // Each block a module of its own, once, before the counter; the
        // counter their instances by the drawing's names, its width given
        // to each.
        let written = write(&counter()).unwrap();
        let modules: Vec<&str> = written
            .lines()
            .filter_map(|line| line.strip_prefix("module "))
            .map(|rest| rest.split([' ', '(']).next().unwrap())
            .collect();
        assert_eq!(
            modules,
            [
                "add_nocin_nocout",
                "creda_const",
                "creda_reg",
                "reduce_and",
                "counter"
            ]
        );
        assert!(
            written.contains(
                "module creda_reg #(parameter WIDTH = 1, parameter RESET_VALUE = 0) (\n\
             \x20 input CLK,\n\
             \x20 input [WIDTH-1:0] D,\n\
             \x20 input EN,\n\
             \x20 input RST,\n\
             \x20 output reg [WIDTH-1:0] Q\n\
             );\n\
             \x20 always @(posedge CLK)\n\
             \x20   if (RST)\n\
             \x20     Q <= RESET_VALUE;\n\
             \x20   else if (EN)\n\
             \x20     Q <= D;\n\
             endmodule\n"
            ),
            "{written}"
        );
        let counter = &written[written.find("// The counter").unwrap()..];
        assert_eq!(
            counter,
            "// The counter of tests/designs/counter, drawn from starter blocks. It must behave as that Verilog does.\n\
             module counter #(parameter WIDTH = 8) (\n\
             \x20 input clk,\n\
             \x20 input rst,\n\
             \x20 input en,\n\
             \x20 output [WIDTH-1:0] q,\n\
             \x20 output wrap\n\
             );\n\
             \x20 wire [WIDTH-1:0] next;\n\
             \x20 wire [WIDTH-1:0] one;\n\
             \x20 reduce_and #(.WIDTH(WIDTH)) all_ones (.A(q), .Y(wrap));\n\
             \x20 add_nocin_nocout #(.WIDTH(WIDTH)) inc (.A(q), .B(one), .Y(next));\n\
             \x20 creda_const #(.WIDTH(WIDTH), .VALUE(1)) step (.Y(one));\n\
             \x20 // reset wins over enable\n\
             \x20 creda_reg #(.WIDTH(WIDTH), .RESET_VALUE(0)) count (\n\
             \x20   .CLK(clk),\n\
             \x20   .D(next),\n\
             \x20   .EN(en),\n\
             \x20   .RST(rst),\n\
             \x20   .Q(q)\n\
             \x20 );\n\
             endmodule\n\n"
        );
    }

    #[test]
    fn what_cannot_be_written_says_why() {
        let mut project = counter();
        let module = project.modules.get_mut("counter").unwrap();
        module.instances[0].of = "nothing".into();
        let name = module.instances[0].name.clone();
        assert_eq!(
            write_module(&project, "counter").unwrap_err(),
            format!(
                "module `counter`, instance `{name}`: there is no block or module named `nothing`"
            )
        );
        assert_eq!(
            write_module(&project, "gone").unwrap_err(),
            "there is no module `gone`"
        );
    }
}
