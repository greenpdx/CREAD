//! A testbench's syntax tree made into a program: its variables, the
//! design's ports and wires by name, and each `initial` and `always` as
//! steps a process goes through, waiting where time must pass.

use std::collections::HashMap;

use creda_core::value::Value;
use creda_verilog::Span;
use creda_verilog::ast::{self, DeclKind, Dim, Event, ExprKind, ItemKind, Ports, StmtKind, Timing};

use super::format::unquote;
use creda_core::ops as bits;

/// An expression made ready: what it reads resolved, its own width and
/// signedness worked out as Verilog's rules have them.
#[derive(Clone, Debug)]
pub struct Node {
    pub x: X,
    pub width: u32,
    pub signed: bool,
}

#[derive(Clone, Debug)]
pub enum X {
    Const(Value),
    Var(usize),
    /// A word of an array: the array and the index.
    Elem(usize, Box<Node>),
    /// A port or wire of the design, by its name in the session.
    Dut(String),
    /// A word of a memory of the design, `dut.ram.mem[i]`: the memory by
    /// its name in the session, and the index.
    DutWord(String, Box<Node>),
    /// `base[index]`, with the base's declared `msb` and `lsb`.
    Bit(Box<Node>, Box<Node>, i64, i64),
    /// `base[a:b]`, `[a+:b]`, `[a-:b]`.
    Part(Box<Node>, String, Box<Node>, Box<Node>, i64, i64),
    Unary(String, Box<Node>),
    Binary(Box<Node>, String, Box<Node>),
    Ternary(Box<Node>, Box<Node>, Box<Node>),
    Concat(Vec<Node>),
    Repeat(u32, Vec<Node>),
    Time,
    /// `$random`, with its seed if given.
    Random(Option<Box<LVal>>),
    /// `$urandom`
    Urandom(Option<Box<LVal>>),
    Signed(Box<Node>),
    Unsigned(Box<Node>),
    /// A function called.
    Call(usize, Vec<Node>),
    /// `$test$plusargs("name")`, or `$value$plusargs("fmt", var)`.
    Plusargs(String, Option<Box<LVal>>),
}

/// What is assigned to.
#[derive(Clone, Debug)]
pub enum LVal {
    Var(usize),
    Bit(usize, Node),
    Part(usize, String, Node, Node),
    Elem(usize, Node),
    ElemBit(usize, Node, Node),
    /// Bits of one word of an array, `mem[a][7:0]`: the word, the kind
    /// of select, and its two bounds.
    ElemPart(usize, Box<(Node, String, Node, Node)>),
    Concat(Vec<LVal>),
    /// A word of a memory of the design: its name in the session, the
    /// index.
    DutWord(String, Node),
}

#[derive(Clone, Debug)]
pub enum VarKind {
    /// `reg`, `integer`, `time`, `logic` and the like: holds what it is
    /// given.
    Store,
    /// A `wire` given by an `assign` or its declaration; Z with none.
    Wire(Option<Node>),
    /// A wire the design's output port drives.
    Output(String),
    /// A `reg` that is a clock of the simulation's: `always #h clk = ~clk`.
    Clock(String),
    /// A named `event`: a count of times it was triggered.
    Event,
}

#[derive(Clone, Debug)]
pub struct Var {
    pub name: String,
    pub width: u32,
    pub signed: bool,
    pub msb: i64,
    pub lsb: i64,
    /// An array's first and last index as declared.
    pub array: Option<(i64, i64)>,
    pub kind: VarKind,
    pub init: Option<Node>,
}

impl Var {
    pub fn words(&self) -> usize {
        self.array
            .map_or(1, |(a, b)| (a - b).unsigned_abs() as usize + 1)
    }

    /// Where index `i` of an array is among its words.
    pub fn word(&self, index: i64) -> Option<usize> {
        let (a, b) = self.array?;
        let (low, high) = (a.min(b), a.max(b));
        (low..=high)
            .contains(&index)
            .then(|| (index - low) as usize)
    }
}

/// An argument to `$display` and its kin.
#[derive(Clone, Debug)]
pub enum DArg {
    Format(String),
    Value(Node),
    Empty,
}

#[derive(Clone, Debug)]
pub enum Op {
    /// `lhs = rhs`, or `<=`; a delay before it takes for `#d` in it.
    Assign {
        lhs: LVal,
        rhs: Node,
        nonblocking: bool,
        delay: Option<Node>,
    },
    Delay(Node),
    /// `@(...)`: each with its edge.
    Event(Vec<(Option<String>, Node)>),
    Wait(Node),
    Jump(usize),
    JumpIfNot(Node, usize),
    /// A `case`: its kind, each item's values and where it starts, and
    /// where `default` (or the end) is.
    Case {
        kind: String,
        subject: Node,
        arms: Vec<(Vec<Node>, usize)>,
        default: usize,
    },
    /// A `repeat`'s count set, in the process's counter.
    CountFrom(usize, Node),
    /// Down one; on past the loop when none are left.
    CountDown(usize, usize),
    /// A task called: its arguments, each as a value given or a place
    /// for what it gives back.
    Call(usize, Vec<(Option<Node>, Option<LVal>)>),
    Return,
    /// `$display` and its kin: which, and what to write.
    Show(String, Vec<DArg>),
    Monitor(Vec<DArg>),
    Finish,
    Trigger(usize),
    /// `$dumpfile`: the name, as written or in a variable.
    DumpFile(DArg),
    /// `$dumpvars`: what to dump, each as how many levels down (0 for
    /// all) from where; see [`Dump`].
    DumpVars(Vec<Dump>),
    /// A step that does nothing, said once: `$dumpvars`, `$timeformat`.
    Nothing,
    /// The end of an `initial`; an `always` jumps back to its start.
    End,
}

/// What a `$dumpvars` names: so many levels (0 for every one) from a
/// place in the design, by the names of the instances on the way to it
/// from the one the testbench places (empty for that one), or one of its
/// signals by its way; or from the testbench itself, whose first level is
/// its own and the design's next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dump {
    pub levels: u32,
    pub from: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Sub {
    pub name: String,
    pub entry: usize,
    /// Each port: its direction and variable.
    pub ports: Vec<(String, usize)>,
    /// A function's result.
    pub result: Option<usize>,
}

pub struct Process {
    pub entry: usize,
    pub always: bool,
}

pub struct Program {
    pub vars: Vec<Var>,
    /// The variables declared in the testbench module itself, not in a
    /// task, function or block, by their places in `vars`, in order.
    pub own: Vec<usize>,
    pub code: Vec<Op>,
    /// Where each step is in the file.
    pub spans: Vec<Span>,
    pub processes: Vec<Process>,
    pub subs: Vec<Sub>,
    pub counters: usize,
    /// Each input of the design and what drives it.
    pub inputs: Vec<(String, u32, Option<Node>)>,
    /// Each clock found: the design's input and half its period.
    pub clocks: Vec<(String, u64)>,
    pub module: String,
    /// Steps of the precision in a time unit, for `%t`.
    pub scale: u64,
}

/// What the compiler knows of the design: its ports and signals.
pub struct Design {
    pub top: String,
    /// Each port in order: name, `in`, width.
    pub ports: Vec<(String, bool, u32)>,
    /// Every signal by its name in the session, and its width.
    pub signals: HashMap<String, u32>,
    /// Every memory by its name in the session, and its words' width.
    pub memories: HashMap<String, u32>,
}

#[derive(Clone, Copy)]
enum Sym {
    Var(usize),
    Param(usize),
    Task(usize),
    Function(usize),
}

pub struct Problem {
    pub span: Span,
    pub message: String,
}

type Made<T> = Result<T, Problem>;

fn problem<T>(span: Span, message: impl Into<String>) -> Made<T> {
    Err(Problem {
        span,
        message: message.into(),
    })
}

struct Compiler<'a> {
    design: &'a Design,
    program: Program,
    scopes: Vec<HashMap<String, Sym>>,
    params: Vec<(Value, bool)>,
    /// The name the design is placed under.
    instance: Option<String>,
    /// Each loop being made: where `continue` goes, and the `break`s to
    /// point past it.
    loops: Vec<(usize, Vec<usize>)>,
    problems: Vec<Problem>,
    /// Each task's and function's names, kept from its head for its body.
    sub_scopes: HashMap<usize, HashMap<String, Sym>>,
    /// How many statements give each variable a value.
    assigned: HashMap<String, usize>,
    /// Wires given a value where they are declared, made once the design
    /// is placed: what they are given may be of it (`wire [31:0] pc =
    /// dut.cpu.pc;`).
    wire_inits: Vec<(usize, ast::Expr)>,
}

/// Makes a program of the testbench module `module` in `source`.
pub fn compile(source: &ast::Source, design: &Design) -> Result<Program, Vec<Problem>> {
    let mut compiler = Compiler {
        design,
        program: Program {
            vars: Vec::new(),
            own: Vec::new(),
            code: Vec::new(),
            spans: Vec::new(),
            processes: Vec::new(),
            subs: Vec::new(),
            counters: 0,
            inputs: Vec::new(),
            clocks: Vec::new(),
            module: String::new(),
            scale: 1,
        },
        scopes: vec![HashMap::new()],
        params: Vec::new(),
        instance: None,
        wire_inits: Vec::new(),
        loops: Vec::new(),
        problems: Vec::new(),
        sub_scopes: HashMap::new(),
        assigned: HashMap::new(),
    };
    compiler.source(source);
    if compiler.problems.is_empty() {
        Ok(compiler.program)
    } else {
        Err(compiler.problems)
    }
}

/// `1ns`, `10ps` as seconds' exponent and count: 1ns is (−9, 1).
fn time_unit(text: &str) -> Option<i32> {
    let text = text.trim();
    let digits: String = text.chars().take_while(|ch| ch.is_ascii_digit()).collect();
    let unit = text[digits.len()..].trim();
    let power = match digits.as_str() {
        "1" => 0,
        "10" => 1,
        "100" => 2,
        _ => return None,
    };
    let base = match unit {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ns" => -9,
        "ps" => -12,
        "fs" => -15,
        _ => return None,
    };
    Some(base + power)
}

impl Compiler<'_> {
    fn fail(&mut self, problem: Problem) {
        self.problems.push(problem);
    }

    fn lookup(&self, name: &str) -> Option<Sym> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn declare(&mut self, name: &str, sym: Sym) {
        if let (1, Sym::Var(slot)) = (self.scopes.len(), sym)
            && !self.program.own.contains(&slot)
        {
            self.program.own.push(slot);
        }
        self.scopes.last_mut().unwrap().insert(name.to_owned(), sym);
    }

    fn here(&self) -> usize {
        self.program.code.len()
    }

    fn emit(&mut self, op: Op, span: Span) -> usize {
        self.program.code.push(op);
        self.program.spans.push(span);
        self.program.code.len() - 1
    }

    fn patch(&mut self, at: usize, to: usize) {
        match &mut self.program.code[at] {
            Op::Jump(target) | Op::JumpIfNot(_, target) | Op::CountDown(_, target) => *target = to,
            _ => {}
        }
    }

    // ---- the file ----

    fn source(&mut self, source: &ast::Source) {
        let design_modules = [self.design.top.as_str()];
        let mut benches = Vec::new();
        for item in &source.items {
            match &item.kind {
                ItemKind::Module(module) if !design_modules.contains(&module.name.as_str()) => {
                    benches.push(module)
                }
                ItemKind::Directive(text) if text.starts_with("`timescale") => {
                    let rest = text.trim_start_matches("`timescale");
                    if let Some((unit, precision)) = rest.split_once('/')
                        && let (Some(unit), Some(precision)) =
                            (time_unit(unit), time_unit(precision))
                    {
                        self.program.scale = 10u64.pow((unit - precision).max(0) as u32);
                    }
                }
                _ => {}
            }
        }
        // The testbench: the module that places the top, or the only one.
        let placing = |module: &&ast::Module| {
            module.items.iter().any(|item| matches!(&item.kind, ItemKind::Instance(instance) if instance.module == self.design.top))
        };
        let bench = match benches.iter().filter(|module| placing(module)).count() {
            1 => benches.iter().find(|module| placing(module)).copied(),
            0 if benches.len() == 1 => Some(benches[0]),
            _ => None,
        };
        let Some(bench) = bench else {
            let span = source
                .items
                .first()
                .map(|item| item.span)
                .unwrap_or_default();
            let said = if benches.is_empty() {
                "there is no testbench module here".to_owned()
            } else {
                format!(
                    "which module is the testbench? Several place `{}`, or none does",
                    self.design.top
                )
            };
            self.fail(Problem {
                span,
                message: said,
            });
            return;
        };
        if !matches!(bench.ports, Ports::None | Ports::Old(_))
            || matches!(&bench.ports, Ports::Old(ports) if !ports.is_empty())
        {
            let span = source
                .items
                .iter()
                .find(|item| matches!(&item.kind, ItemKind::Module(m) if m.name == bench.name))
                .map(|item| item.span)
                .unwrap_or_default();
            self.fail(Problem {
                span,
                message: format!("a testbench has no ports, and `{}` has", bench.name),
            });
            return;
        }
        self.program.module = bench.name.clone();
        if let Err(problem) = self.module(bench) {
            self.fail(problem);
        }
    }

    fn module(&mut self, module: &ast::Module) -> Made<()> {
        if let Some(params) = &module.params {
            for decl in params {
                self.decl(decl)?;
            }
        }
        // Declarations, tasks and functions first: they may be used
        // before they are written.
        for item in &module.items {
            match &item.kind {
                ItemKind::Decl(decl) => {
                    if let Err(problem) = self.decl(decl) {
                        self.fail(problem);
                    }
                }
                ItemKind::Task(sub) | ItemKind::Function(sub) => {
                    let function = matches!(item.kind, ItemKind::Function(_));
                    if let Err(problem) = self.sub_head(sub, function, item.span) {
                        self.fail(problem);
                    }
                }
                _ => {}
            }
        }
        // What gives each variable a value, to know a clock by.
        for item in &module.items {
            if let ItemKind::Process { stmt, .. } = &item.kind {
                count_assigned(stmt, &mut self.assigned);
            }
        }
        // The design first: a clock is known by the input it drives.
        for item in module
            .items
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::Instance(_)))
        {
            if let Err(problem) = self.item(item) {
                self.fail(problem);
            }
        }
        // Wires' values where they are declared, the design now placed.
        for (slot, init) in std::mem::take(&mut self.wire_inits) {
            match self.expr(&init) {
                Ok(node) => self.program.vars[slot].kind = VarKind::Wire(Some(node)),
                Err(problem) => self.fail(problem),
            }
        }
        for item in module
            .items
            .iter()
            .filter(|item| !matches!(item.kind, ItemKind::Instance(_)))
        {
            if let Err(problem) = self.item(item) {
                self.fail(problem);
            }
        }
        Ok(())
    }

    fn item(&mut self, item: &ast::Item) -> Made<()> {
        match &item.kind {
            ItemKind::Decl(_) | ItemKind::Directive(_) | ItemKind::Empty => Ok(()),
            ItemKind::Task(sub) | ItemKind::Function(sub) => self.sub_body(sub, item.span),
            ItemKind::Assign { assigns, delay, .. } => {
                if delay.is_some() {
                    return problem(
                        item.span,
                        "a delay on an `assign` is not taken in a testbench",
                    );
                }
                for (lhs, rhs) in assigns {
                    let ExprKind::Name(name) = &lhs.kind else {
                        return problem(lhs.span, "an `assign` in a testbench is to a whole wire");
                    };
                    let Some(Sym::Var(slot)) = self.lookup(name) else {
                        return problem(lhs.span, format!("there is no wire `{name}`"));
                    };
                    let rhs = self.expr(rhs)?;
                    match &self.program.vars[slot].kind {
                        VarKind::Wire(None) => {
                            self.program.vars[slot].kind = VarKind::Wire(Some(rhs))
                        }
                        _ => return problem(lhs.span, format!("`{name}` is not a wire to assign")),
                    }
                }
                Ok(())
            }
            ItemKind::Instance(instance) => self.instance(instance, item.span),
            ItemKind::Process { keyword, stmt } => self.process(keyword, stmt, item.span),
            ItemKind::Module(_) => problem(item.span, "a module inside a module is not Verilog"),
            ItemKind::Gate(_) => problem(item.span, "gates in a testbench are not taken"),
            ItemKind::Generate(_)
            | ItemKind::GenFor { .. }
            | ItemKind::GenIf { .. }
            | ItemKind::GenCase { .. }
            | ItemKind::GenBlock(_) => problem(item.span, "`generate` in a testbench is not taken"),
            ItemKind::Defparam(_) => problem(item.span, "`defparam` is not taken"),
            ItemKind::Specify(_) => Ok(()),
            ItemKind::Typedef { .. } => problem(item.span, "`typedef` in a testbench is not taken"),
            ItemKind::Call(_) => problem(item.span, "a system task outside `initial` is not taken"),
        }
    }

    // ---- declarations ----

    fn range(&mut self, dims: &[Dim]) -> Made<(i64, i64)> {
        match dims {
            [] => Ok((0, 0)),
            [Dim::Range(msb, lsb)] => Ok((self.constant(msb)?, self.constant(lsb)?)),
            [Dim::Size(size)] => Ok((self.constant(size)? - 1, 0)),
            [first, ..] => {
                let span = match first {
                    Dim::Range(e, _) | Dim::Size(e) => e.span,
                };
                problem(span, "more than one packed range is not taken")
            }
        }
    }

    /// A type's width, signedness and range.
    fn shape(&mut self, ty: &ast::DataType, span: Span) -> Made<(u32, bool, i64, i64)> {
        let keyword = ty.keyword.as_deref();
        let (base_width, base_signed): (Option<u32>, bool) = match keyword {
            None | Some("reg" | "logic" | "bit") => (None, false),
            Some("integer" | "int") => (Some(32), true),
            Some("time") => (Some(64), false),
            Some("byte") => (Some(8), true),
            Some("shortint") => (Some(16), true),
            Some("longint") => (Some(64), true),
            Some(other) => return problem(span, format!("`{other}` in a testbench is not taken")),
        };
        if ty.enumeration.is_some() {
            return problem(span, "`enum` in a testbench is not taken");
        }
        let signed = match ty.signing.as_deref() {
            Some("signed") => true,
            Some("unsigned") => false,
            _ => base_signed,
        };
        if let Some(width) = base_width {
            if !ty.packed.is_empty() {
                return problem(span, "a range on a type with a width of its own");
            }
            return Ok((width, signed, i64::from(width) - 1, 0));
        }
        let (msb, lsb) = self.range(&ty.packed)?;
        let width = (msb - lsb).unsigned_abs() + 1;
        Ok((width as u32, signed, msb, lsb))
    }

    fn new_var(
        &mut self,
        name: &str,
        width: u32,
        signed: bool,
        msb: i64,
        lsb: i64,
        kind: VarKind,
    ) -> usize {
        self.program.vars.push(Var {
            name: name.to_owned(),
            width,
            signed,
            msb,
            lsb,
            array: None,
            kind,
            init: None,
        });
        self.program.vars.len() - 1
    }

    fn decl(&mut self, decl: &ast::Decl) -> Made<()> {
        let span = decl.span;
        match &decl.kind {
            DeclKind::Param { ty, names, .. } => {
                for one in names {
                    let init = one.init.as_ref().unwrap();
                    let node = self.expr(init)?;
                    let Some(value) = fold(&node) else {
                        return problem(
                            init.span,
                            format!("`{}` is not given a constant", one.name),
                        );
                    };
                    let (value, signed) =
                        if ty.keyword.is_some() || !ty.packed.is_empty() || ty.signing.is_some() {
                            let (width, signed, _, _) = self.shape(ty, span)?;
                            (bits::resize(&value, width, node.signed), signed)
                        } else {
                            (value, node.signed)
                        };
                    self.params.push((value, signed));
                    let at = self.params.len() - 1;
                    self.declare(&one.name, Sym::Param(at));
                }
                Ok(())
            }
            DeclKind::Var { ty, names, .. } => {
                let (width, signed, msb, lsb) = self.shape(ty, span)?;
                for one in names {
                    let slot = self.new_var(&one.name, width, signed, msb, lsb, VarKind::Store);
                    self.array(slot, &one.dims)?;
                    if let Some(init) = &one.init {
                        let node = self.expr(init)?;
                        self.program.vars[slot].init = Some(node);
                    }
                    self.declare(&one.name, Sym::Var(slot));
                }
                Ok(())
            }
            DeclKind::Net {
                ty,
                names,
                delay,
                keyword,
                ..
            } => {
                if delay.is_some() {
                    return problem(span, "a delay on a wire is not taken in a testbench");
                }
                if keyword != "wire" && keyword != "tri" {
                    return problem(span, format!("`{keyword}` in a testbench is not taken"));
                }
                let (width, signed, msb, lsb) = self.shape(ty, span)?;
                for one in names {
                    let slot =
                        self.new_var(&one.name, width, signed, msb, lsb, VarKind::Wire(None));
                    if !one.dims.is_empty() {
                        return problem(span, "an array of wires is not taken in a testbench");
                    }
                    if let Some(init) = &one.init {
                        // Before the design is placed, its value waits for
                        // it; after, inside a block, it is made here.
                        if self.instance.is_none() {
                            self.wire_inits.push((slot, init.clone()));
                        } else {
                            let node = self.expr(init)?;
                            self.program.vars[slot].kind = VarKind::Wire(Some(node));
                        }
                    }
                    self.declare(&one.name, Sym::Var(slot));
                }
                Ok(())
            }
            DeclKind::Port { .. } => problem(span, "a testbench has no ports"),
            DeclKind::Genvar(_) => Ok(()),
            DeclKind::Event(names) => {
                for one in names {
                    let slot = self.new_var(&one.name, 64, false, 63, 0, VarKind::Event);
                    self.declare(&one.name, Sym::Var(slot));
                }
                Ok(())
            }
        }
    }

    fn array(&mut self, slot: usize, dims: &[Dim]) -> Made<()> {
        match dims {
            [] => Ok(()),
            [Dim::Range(a, b)] => {
                let range = (self.constant(a)?, self.constant(b)?);
                self.program.vars[slot].array = Some(range);
                Ok(())
            }
            [Dim::Size(size)] => {
                let size = self.constant(size)?;
                self.program.vars[slot].array = Some((0, size - 1));
                Ok(())
            }
            [first, ..] => {
                let span = match first {
                    Dim::Range(e, _) | Dim::Size(e) => e.span,
                };
                problem(span, "an array of more than one dimension is not taken")
            }
        }
    }

    fn constant(&mut self, expr: &ast::Expr) -> Made<i64> {
        let node = self.expr(expr)?;
        match fold(&node).and_then(|value| bits::to_i64(&value, node.signed)) {
            Some(value) => Ok(value),
            None => problem(expr.span, "expected a constant"),
        }
    }

    // ---- the design placed ----

    fn instance(&mut self, instance: &ast::Instance, span: Span) -> Made<()> {
        if instance.module != self.design.top {
            return problem(
                span,
                format!(
                    "only the design's top, `{}`, can be placed in a testbench, not `{}`",
                    self.design.top, instance.module
                ),
            );
        }
        if self.instance.is_some() || instance.items.len() != 1 {
            return problem(
                span,
                format!("`{}` is placed more than once", self.design.top),
            );
        }
        let item = &instance.items[0];
        self.instance = Some(item.name.clone());
        let mut given: Vec<Option<&ast::Expr>> = vec![None; self.design.ports.len()];
        let named = item.conns.iter().any(|conn| conn.name.is_some());
        for (at, conn) in item.conns.iter().enumerate() {
            if conn.star {
                return problem(span, "`.*` is not taken: name each port");
            }
            let number = if named {
                let Some(name) = &conn.name else {
                    return problem(span, "ports named and in order both");
                };
                match self
                    .design
                    .ports
                    .iter()
                    .position(|(port, _, _)| port == name)
                {
                    Some(number) => number,
                    None => {
                        return problem(
                            item.span,
                            format!("`{}` has no port `{name}`", self.design.top),
                        );
                    }
                }
            } else {
                if at >= self.design.ports.len() {
                    return problem(
                        item.span,
                        format!(
                            "`{}` has {} ports, not more",
                            self.design.top,
                            self.design.ports.len()
                        ),
                    );
                }
                at
            };
            given[number] = if conn.bare { None } else { conn.expr.as_ref() };
            if conn.bare {
                return problem(
                    item.span,
                    "`.name` with nothing after it is not taken: write `.name(name)`",
                );
            }
        }
        for (number, (port, input, width)) in self.design.ports.clone().into_iter().enumerate() {
            let expr = given[number];
            if input {
                let node = match expr {
                    Some(expr) => Some(self.expr(expr)?),
                    None => None,
                };
                self.program.inputs.push((port, width, node));
                continue;
            }
            let Some(expr) = expr else {
                continue;
            };
            let ExprKind::Name(name) = &expr.kind else {
                return problem(
                    expr.span,
                    format!("the output `{port}` goes to a wire by its name"),
                );
            };
            match self.lookup(name) {
                Some(Sym::Var(slot))
                    if matches!(self.program.vars[slot].kind, VarKind::Wire(None)) =>
                {
                    self.program.vars[slot].kind = VarKind::Output(port);
                }
                Some(Sym::Var(_)) => {
                    return problem(
                        expr.span,
                        format!("the output `{port}` goes to a wire, and `{name}` is not one"),
                    );
                }
                _ => return problem(expr.span, format!("there is no wire `{name}`")),
            }
        }
        Ok(())
    }

    // ---- tasks and functions ----

    fn sub_head(&mut self, sub: &ast::Subroutine, function: bool, span: Span) -> Made<()> {
        let index = self.program.subs.len();
        self.program.subs.push(Sub {
            name: sub.name.clone(),
            entry: 0,
            ports: Vec::new(),
            result: None,
        });
        self.declare(
            &sub.name,
            if function {
                Sym::Function(index)
            } else {
                Sym::Task(index)
            },
        );
        // Its ports and variables, in a scope of its own.
        self.scopes.push(HashMap::new());
        let result = if function {
            let (width, signed, msb, lsb) =
                if sub.ty.keyword.is_none() && sub.ty.packed.is_empty() && sub.ty.signing.is_none()
                {
                    (1, false, 0, 0)
                } else {
                    self.shape(&sub.ty, span)?
                };
            let slot = self.new_var(&sub.name, width, signed, msb, lsb, VarKind::Store);
            self.declare(&sub.name, Sym::Var(slot));
            Some(slot)
        } else {
            None
        };
        let mut ports = Vec::new();
        if let Some(list) = &sub.ports {
            let mut dir = "input".to_owned();
            let mut ty = ast::DataType::default();
            for port in list {
                if let Some(given) = &port.dir {
                    dir = given.clone();
                    ty = port.ty.clone();
                } else if port.ty.keyword.is_some() || !port.ty.packed.is_empty() {
                    ty = port.ty.clone();
                }
                let (width, signed, msb, lsb) = self.shape(&ty, port.span)?;
                let slot = self.new_var(&port.name, width, signed, msb, lsb, VarKind::Store);
                self.declare(&port.name, Sym::Var(slot));
                ports.push((dir.clone(), slot));
            }
        }
        for decl in &sub.decls {
            match &decl.kind {
                ItemKind::Decl(ast::Decl {
                    kind: DeclKind::Port { dir, ty, names, .. },
                    ..
                }) => {
                    let (width, signed, msb, lsb) = self.shape(ty, decl.span)?;
                    for one in names {
                        let slot = self.new_var(&one.name, width, signed, msb, lsb, VarKind::Store);
                        self.declare(&one.name, Sym::Var(slot));
                        ports.push((dir.clone(), slot));
                    }
                }
                ItemKind::Decl(decl) => self.decl(decl)?,
                _ => return problem(decl.span, "only declarations before a task's statements"),
            }
        }
        let names = self.scopes.pop().unwrap();
        self.program.subs[index].ports = ports;
        self.program.subs[index].result = result;
        // Kept for the body: the scope is made again from the names.
        self.sub_scopes.insert(index, names);
        Ok(())
    }

    fn sub_body(&mut self, sub: &ast::Subroutine, span: Span) -> Made<()> {
        let Some(index) = self
            .program
            .subs
            .iter()
            .position(|each| each.name == sub.name)
        else {
            return Ok(());
        };
        let names = self.sub_scopes.remove(&index).unwrap_or_default();
        self.scopes.push(names);
        let entry = self.here();
        self.program.subs[index].entry = entry;
        let mut result = Ok(());
        for stmt in &sub.body {
            if let Err(problem) = self.stmt(stmt) {
                result = Err(problem);
                break;
            }
        }
        self.emit(Op::Return, span);
        self.scopes.pop();
        result
    }

    // ---- processes ----

    fn process(&mut self, keyword: &str, stmt: &ast::Stmt, span: Span) -> Made<()> {
        let always = match keyword {
            "initial" => false,
            "always" => true,
            other => return problem(span, format!("`{other}` in a testbench is not taken")),
        };
        if always && let Some((port, half)) = self.clock(stmt) {
            self.program.clocks.push((port, half));
            return Ok(());
        }
        let entry = self.here();
        self.stmt(stmt)?;
        self.emit(Op::End, span);
        self.program.processes.push(Process { entry, always });
        Ok(())
    }

    /// `always #h clk = ~clk;` with `clk` a reg starting at 0 that drives
    /// an input of the design and is given nothing else: a clock.
    fn clock(&mut self, stmt: &ast::Stmt) -> Option<(String, u64)> {
        let StmtKind::Timed {
            timing: Timing::Delay(delay),
            stmt: Some(inner),
        } = &stmt.kind
        else {
            return None;
        };
        let [half] = &delay.values[..] else {
            return None;
        };
        let half = self.constant(half).ok().filter(|half| *half > 0)? as u64;
        let StmtKind::Assign {
            lhs,
            op,
            timing: None,
            rhs,
        } = &inner.kind
        else {
            return None;
        };
        let (ExprKind::Name(name), "=", ExprKind::Unary(not, operand)) =
            (&lhs.kind, op.as_str(), &rhs.kind)
        else {
            return None;
        };
        if !matches!(not.as_str(), "~" | "!")
            || !matches!(&operand.kind, ExprKind::Name(same) if same == name)
        {
            return None;
        }
        let Some(Sym::Var(slot)) = self.lookup(name) else {
            return None;
        };
        let var = &self.program.vars[slot];
        let starts_low = var
            .init
            .as_ref()
            .and_then(fold)
            .is_some_and(|value| value.to_u64() == Some(0));
        if var.width != 1
            || !matches!(var.kind, VarKind::Store)
            || !starts_low
            || self.assigned.get(name).copied().unwrap_or(0) != 1
        {
            return None;
        }
        let port = self.program.inputs.iter().find_map(|(port, _, node)| {
            match node.as_ref().map(|node| &node.x) {
                Some(X::Var(driven)) if *driven == slot => Some(port.clone()),
                _ => None,
            }
        })?;
        self.program.vars[slot].kind = VarKind::Clock(port.clone());
        Some((port, half))
    }

    // ---- statements ----

    fn stmts(&mut self, stmts: &[ast::Stmt]) -> Made<()> {
        for stmt in stmts {
            self.stmt(stmt)?;
        }
        Ok(())
    }

    fn body(&mut self, body: &Option<Box<ast::Stmt>>) -> Made<()> {
        match body {
            Some(stmt) => self.stmt(stmt),
            None => Ok(()),
        }
    }

    fn stmt(&mut self, stmt: &ast::Stmt) -> Made<()> {
        let span = stmt.span;
        match &stmt.kind {
            StmtKind::Block {
                keyword,
                decls,
                stmts,
                ..
            } => {
                if keyword != "begin" {
                    return problem(span, "`fork` is not taken in a testbench");
                }
                self.scopes.push(HashMap::new());
                for decl in decls {
                    match &decl.kind {
                        ItemKind::Decl(decl) => self.decl(decl)?,
                        _ => {
                            return problem(decl.span, "only declarations at the start of a block");
                        }
                    }
                    self.init_locals(span);
                }
                let result = self.stmts(stmts);
                self.scopes.pop();
                result
            }
            StmtKind::Assign {
                lhs,
                op,
                timing,
                rhs,
            } => {
                let target = self.lval(lhs)?;
                let mut value = self.expr(rhs)?;
                if let Some(base) = op
                    .strip_suffix('=')
                    .filter(|base| !base.is_empty() && *base != "<")
                {
                    let current = self.expr(lhs)?;
                    value = self.binary(current, base, value, span)?;
                }
                let nonblocking = op == "<=";
                match timing {
                    None => {
                        self.emit(
                            Op::Assign {
                                lhs: target,
                                rhs: value,
                                nonblocking,
                                delay: None,
                            },
                            span,
                        );
                    }
                    Some(Timing::Delay(delay)) if nonblocking => {
                        let delay = self.delay(delay)?;
                        self.emit(
                            Op::Assign {
                                lhs: target,
                                rhs: value,
                                nonblocking,
                                delay: Some(delay),
                            },
                            span,
                        );
                    }
                    Some(timing) => {
                        // The value now, then the wait, then the assignment.
                        let temp = self.new_var(
                            "(value)",
                            value.width,
                            value.signed,
                            i64::from(value.width) - 1,
                            0,
                            VarKind::Store,
                        );
                        self.emit(
                            Op::Assign {
                                lhs: LVal::Var(temp),
                                rhs: value.clone(),
                                nonblocking: false,
                                delay: None,
                            },
                            span,
                        );
                        self.timing(timing, span)?;
                        let read = Node {
                            x: X::Var(temp),
                            width: value.width,
                            signed: value.signed,
                        };
                        self.emit(
                            Op::Assign {
                                lhs: target,
                                rhs: read,
                                nonblocking,
                                delay: None,
                            },
                            span,
                        );
                    }
                }
                Ok(())
            }
            StmtKind::Step { target, op, .. } => {
                let lhs = self.lval(target)?;
                let current = self.expr(target)?;
                let one = Node {
                    x: X::Const(Value::from_u64(32, 1)),
                    width: 32,
                    signed: true,
                };
                let value = self.binary(current, &op[..1], one, span)?;
                self.emit(
                    Op::Assign {
                        lhs,
                        rhs: value,
                        nonblocking: false,
                        delay: None,
                    },
                    span,
                );
                Ok(())
            }
            StmtKind::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                let cond = self.expr(cond)?;
                let skip = self.emit(Op::JumpIfNot(cond, 0), span);
                self.body(then)?;
                match otherwise {
                    Some(otherwise) => {
                        let past = self.emit(Op::Jump(0), span);
                        let at = self.here();
                        self.patch(skip, at);
                        self.body(otherwise)?;
                        let end = self.here();
                        self.patch(past, end);
                    }
                    None => {
                        let at = self.here();
                        self.patch(skip, at);
                    }
                }
                Ok(())
            }
            StmtKind::Case {
                keyword,
                expr,
                items,
                ..
            } => {
                let subject = self.expr(expr)?;
                let at = self.emit(Op::Nothing, span);
                let mut arms = Vec::new();
                let mut default = None;
                let mut ends = Vec::new();
                for item in items {
                    let start = self.here();
                    if item.exprs.is_empty() {
                        default = Some(start);
                    } else {
                        let mut values = Vec::new();
                        for value in &item.exprs {
                            values.push(self.expr(value)?);
                        }
                        arms.push((values, start));
                    }
                    if let Some(stmt) = &item.stmt {
                        self.stmt(stmt)?;
                    }
                    ends.push(self.emit(Op::Jump(0), span));
                }
                let end = self.here();
                for jump in ends {
                    self.patch(jump, end);
                }
                self.program.code[at] = Op::Case {
                    kind: keyword.clone(),
                    subject,
                    arms,
                    default: default.unwrap_or(end),
                };
                Ok(())
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                self.scopes.push(HashMap::new());
                for part in init {
                    self.stmt(part)?;
                    self.init_locals(span);
                }
                let top = self.here();
                let exit = match cond {
                    Some(cond) => {
                        let cond = self.expr(cond)?;
                        Some(self.emit(Op::JumpIfNot(cond, 0), span))
                    }
                    None => None,
                };
                self.loops.push((usize::MAX, Vec::new()));
                self.body(body)?;
                let next = self.here();
                for part in step {
                    self.stmt(part)?;
                }
                self.emit(Op::Jump(top), span);
                let end = self.here();
                self.close_loop(next, end);
                if let Some(exit) = exit {
                    self.patch(exit, end);
                }
                self.scopes.pop();
                Ok(())
            }
            StmtKind::While { cond, body } => {
                let top = self.here();
                let cond = self.expr(cond)?;
                let exit = self.emit(Op::JumpIfNot(cond, 0), span);
                self.loops.push((usize::MAX, Vec::new()));
                self.body(body)?;
                self.emit(Op::Jump(top), span);
                let end = self.here();
                self.close_loop(top, end);
                self.patch(exit, end);
                Ok(())
            }
            StmtKind::DoWhile { body, cond } => {
                let top = self.here();
                self.loops.push((usize::MAX, Vec::new()));
                self.body(body)?;
                let test = self.here();
                let cond = self.expr(cond)?;
                let exit = self.emit(Op::JumpIfNot(cond, 0), span);
                self.emit(Op::Jump(top), span);
                let end = self.here();
                self.close_loop(test, end);
                self.patch(exit, end);
                Ok(())
            }
            StmtKind::Repeat { count, body } => {
                let counter = self.program.counters;
                self.program.counters += 1;
                let count = self.expr(count)?;
                self.emit(Op::CountFrom(counter, count), span);
                let top = self.emit(Op::CountDown(counter, 0), span);
                self.loops.push((usize::MAX, Vec::new()));
                self.body(body)?;
                self.emit(Op::Jump(top), span);
                let end = self.here();
                self.close_loop(top, end);
                self.patch(top, end);
                Ok(())
            }
            StmtKind::Forever(body) => {
                let top = self.here();
                self.loops.push((usize::MAX, Vec::new()));
                self.body(body)?;
                self.emit(Op::Jump(top), span);
                let end = self.here();
                self.close_loop(top, end);
                Ok(())
            }
            StmtKind::Timed {
                timing,
                stmt: inner,
            } => {
                self.timing(timing, span)?;
                self.body(inner)
            }
            StmtKind::Wait { cond, stmt: inner } => {
                let cond = self.expr(cond)?;
                self.emit(Op::Wait(cond), span);
                self.body(inner)
            }
            StmtKind::Call(call) => self.call(call, span),
            StmtKind::Trigger(target) => {
                let ExprKind::Name(name) = &target.kind else {
                    return problem(span, "`->` triggers an event by its name");
                };
                match self.lookup(name) {
                    Some(Sym::Var(slot))
                        if matches!(self.program.vars[slot].kind, VarKind::Event) =>
                    {
                        self.emit(Op::Trigger(slot), span);
                        Ok(())
                    }
                    _ => problem(span, format!("there is no event `{name}`")),
                }
            }
            StmtKind::Break => match self.loops.last_mut() {
                Some(_) => {
                    let at = self.emit(Op::Jump(0), span);
                    self.loops.last_mut().unwrap().1.push(at);
                    Ok(())
                }
                None => problem(span, "`break` outside a loop"),
            },
            StmtKind::Continue => match self.loops.last() {
                Some(_) => {
                    // Where it goes is known when the loop is done.
                    let at = self.emit(Op::Jump(usize::MAX - 1), span);
                    self.loops.last_mut().unwrap().1.push(at);
                    Ok(())
                }
                None => problem(span, "`continue` outside a loop"),
            },
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    let Some(result) = self.current_result() else {
                        return problem(span, "`return` with a value outside a function");
                    };
                    let node = self.expr(value)?;
                    self.emit(
                        Op::Assign {
                            lhs: LVal::Var(result),
                            rhs: node,
                            nonblocking: false,
                            delay: None,
                        },
                        span,
                    );
                }
                self.emit(Op::Return, span);
                Ok(())
            }
            StmtKind::Decl(decl) => {
                self.decl(decl)?;
                self.init_locals(span);
                Ok(())
            }
            StmtKind::Disable(_) => problem(span, "`disable` is not taken in a testbench"),
            StmtKind::Procedural { keyword, .. } => {
                problem(span, format!("`{keyword}` is not taken in a testbench"))
            }
            StmtKind::Directive(_) | StmtKind::Empty => Ok(()),
        }
    }

    /// A loop made: its `break`s past `end`, its `continue`s to `next`.
    fn close_loop(&mut self, next: usize, end: usize) {
        let (_, jumps) = self.loops.pop().unwrap();
        for jump in jumps {
            let to = if matches!(self.program.code[jump], Op::Jump(target) if target == usize::MAX - 1)
            {
                next
            } else {
                end
            };
            self.patch(jump, to);
        }
    }

    /// Variables declared with a value in a block or a `for`: given it
    /// where they are declared.
    fn init_locals(&mut self, span: Span) {
        let scope: Vec<usize> = self
            .scopes
            .last()
            .unwrap()
            .values()
            .filter_map(|sym| match sym {
                Sym::Var(slot) => Some(*slot),
                _ => None,
            })
            .collect();
        for slot in scope {
            if let Some(init) = self.program.vars[slot].init.take() {
                self.emit(
                    Op::Assign {
                        lhs: LVal::Var(slot),
                        rhs: init,
                        nonblocking: false,
                        delay: None,
                    },
                    span,
                );
            }
        }
    }

    fn current_result(&self) -> Option<usize> {
        // The function whose scope this is: the innermost name that is a
        // function's own variable.
        for scope in self.scopes.iter().rev() {
            for sym in scope.values() {
                if let Sym::Var(slot) = sym
                    && self
                        .program
                        .subs
                        .iter()
                        .any(|sub| sub.result == Some(*slot))
                {
                    return Some(*slot);
                }
            }
        }
        None
    }

    fn delay(&mut self, delay: &ast::Delay) -> Made<Node> {
        match &delay.values[..] {
            [value] => {
                if matches!(value.kind, ExprKind::Real(_)) {
                    return problem(value.span, "a delay of part of a time unit is not taken");
                }
                self.expr(value)
            }
            _ => problem(
                delay.values[0].span,
                "rise, fall and turn-off delays are not taken in a testbench",
            ),
        }
    }

    fn timing(&mut self, timing: &Timing, span: Span) -> Made<()> {
        match timing {
            Timing::Delay(delay) => {
                let node = self.delay(delay)?;
                self.emit(Op::Delay(node), span);
            }
            Timing::Event(event) => self.event(event, span)?,
            Timing::Repeat(count, event) => {
                let counter = self.program.counters;
                self.program.counters += 1;
                let count = self.expr(count)?;
                self.emit(Op::CountFrom(counter, count), span);
                let top = self.emit(Op::CountDown(counter, 0), span);
                self.event(event, span)?;
                self.emit(Op::Jump(top), span);
                let end = self.here();
                self.patch(top, end);
            }
        }
        Ok(())
    }

    fn event(&mut self, event: &Event, span: Span) -> Made<()> {
        match event {
            Event::Star { .. } => problem(span, "`@*` is not taken in a testbench"),
            Event::Name(name) => {
                let node = self.expr(name)?;
                self.emit(Op::Event(vec![(None, node)]), span);
                Ok(())
            }
            Event::List(items) => {
                let mut list = Vec::new();
                for item in items {
                    list.push((item.edge.clone(), self.expr(&item.expr)?));
                }
                self.emit(Op::Event(list), span);
                Ok(())
            }
        }
    }

    fn darg(&mut self, arg: &Option<ast::Expr>) -> Made<DArg> {
        Ok(match arg {
            None => DArg::Empty,
            Some(ast::Expr {
                kind: ExprKind::Str(text),
                ..
            }) => DArg::Format(unquote(text)),
            Some(expr) => DArg::Value(self.expr(expr)?),
        })
    }

    fn call(&mut self, call: &ast::Expr, span: Span) -> Made<()> {
        match &call.kind {
            ExprKind::System(name, args) => {
                let args = args.clone().unwrap_or_default();
                match name.as_str() {
                    "$display" | "$displayb" | "$displayh" | "$displayo" | "$write" | "$writeb"
                    | "$writeh" | "$writeo" | "$strobe" | "$error" | "$warning" | "$info" => {
                        let mut list = Vec::new();
                        for arg in &args {
                            list.push(self.darg(arg)?);
                        }
                        self.emit(Op::Show(name.clone(), list), span);
                    }
                    "$fatal" => {
                        // `$fatal(finish_number, "message", ...)`
                        let mut list = Vec::new();
                        let rest = match args.first() {
                            Some(Some(ast::Expr {
                                kind: ExprKind::Number(_),
                                ..
                            })) => &args[1..],
                            _ => &args[..],
                        };
                        for arg in rest {
                            list.push(self.darg(arg)?);
                        }
                        self.emit(Op::Show(name.clone(), list), span);
                        self.emit(Op::Finish, span);
                    }
                    "$monitor" => {
                        let mut list = Vec::new();
                        for arg in &args {
                            list.push(self.darg(arg)?);
                        }
                        self.emit(Op::Monitor(list), span);
                    }
                    "$finish" | "$stop" => {
                        self.emit(Op::Finish, span);
                    }
                    "$dumpfile" => {
                        let file = match args.first() {
                            Some(arg) => self.darg(arg)?,
                            None => DArg::Format("dump.vcd".into()),
                        };
                        self.emit(Op::DumpFile(file), span);
                    }
                    "$dumpvars" => {
                        let dumps = self.dumps(&args, span)?;
                        self.emit(Op::DumpVars(dumps), span);
                    }
                    "$dumpoff" | "$dumpon" | "$dumpall" | "$dumpflush" | "$timeformat"
                    | "$monitoron" | "$monitoroff" => {
                        self.emit(Op::Nothing, span);
                    }
                    "$value$plusargs" | "$test$plusargs" | "$random" | "$urandom" => {
                        // Called for what it does, its value let go.
                        let node = self.expr(call)?;
                        let temp = self.new_var(
                            "(value)",
                            node.width,
                            node.signed,
                            i64::from(node.width) - 1,
                            0,
                            VarKind::Store,
                        );
                        self.emit(
                            Op::Assign {
                                lhs: LVal::Var(temp),
                                rhs: node,
                                nonblocking: false,
                                delay: None,
                            },
                            span,
                        );
                    }
                    "$readmemh" | "$readmemb" => {
                        return problem(span, format!("`{name}` is not taken yet in a testbench"));
                    }
                    other => {
                        return problem(span, format!("`{other}` is not taken in a testbench"));
                    }
                }
                Ok(())
            }
            ExprKind::Name(name) => self.task(name, &[], span),
            ExprKind::Call(target, args) => match &target.kind {
                ExprKind::Name(name) => self.task(name, args, span),
                _ => problem(span, "a task is called by its name"),
            },
            _ => problem(span, "expected a task to call"),
        }
    }

    fn task(&mut self, name: &str, args: &[Option<ast::Expr>], span: Span) -> Made<()> {
        let index = match self.lookup(name) {
            Some(Sym::Task(index)) => index,
            Some(Sym::Function(index)) => index,
            _ => return problem(span, format!("there is no task `{name}`")),
        };
        let ports = self.program.subs[index].ports.clone();
        if args.len() != ports.len() && !(args.is_empty() && ports.is_empty()) {
            return problem(
                span,
                format!(
                    "`{name}` takes {} arguments, not {}",
                    ports.len(),
                    args.len()
                ),
            );
        }
        let mut given = Vec::new();
        for ((dir, _), arg) in ports.iter().zip(args) {
            let Some(arg) = arg else {
                return problem(span, format!("an argument of `{name}` is missing"));
            };
            let value = if dir != "output" {
                Some(self.expr(arg)?)
            } else {
                None
            };
            let back = if dir != "input" {
                Some(self.lval(arg)?)
            } else {
                None
            };
            given.push((value, back));
        }
        self.emit(Op::Call(index, given), span);
        Ok(())
    }

    // ---- what is assigned to ----

    fn var_for(&self, name: &str, span: Span) -> Made<usize> {
        match self.lookup(name) {
            Some(Sym::Var(slot)) => Ok(slot),
            Some(Sym::Param(_)) => problem(
                span,
                format!("`{name}` is a parameter, and cannot be given a value"),
            ),
            _ => problem(span, format!("there is no variable `{name}`")),
        }
    }

    fn lval(&mut self, expr: &ast::Expr) -> Made<LVal> {
        let span = expr.span;
        let checked = |compiler: &Self, slot: usize| -> Made<usize> {
            match compiler.program.vars[slot].kind {
                VarKind::Store => Ok(slot),
                VarKind::Clock(_) => problem(
                    span,
                    format!(
                        "`{}` is the clock, and is given its value by `always`",
                        compiler.program.vars[slot].name
                    ),
                ),
                _ => problem(
                    span,
                    format!(
                        "`{}` is a wire: give it a value with `assign`, or make it a `reg`",
                        compiler.program.vars[slot].name
                    ),
                ),
            }
        };
        match &expr.kind {
            ExprKind::Name(name) => {
                let slot = self.var_for(name, span)?;
                let slot = checked(self, slot)?;
                if self.program.vars[slot].array.is_some() {
                    return problem(span, format!("`{name}` is an array: give one word of it"));
                }
                Ok(LVal::Var(slot))
            }
            ExprKind::Index(base, index) => {
                // A word of a memory of the design, by the way to it.
                if let ExprKind::Member(..) = &base.kind
                    && let Some(path) = self.dut_path(base)
                {
                    if !self.design.memories.contains_key(&path) {
                        return problem(span, format!("the design has no memory `{path}`"));
                    }
                    let index = self.expr(index)?;
                    return Ok(LVal::DutWord(path, index));
                }
                if let ExprKind::Index(inner, word) = &base.kind
                    && let ExprKind::Name(name) = &inner.kind
                {
                    let slot = self.var_for(name, span)?;
                    let slot = checked(self, slot)?;
                    let word = self.expr(word)?;
                    let index = self.expr(index)?;
                    return Ok(LVal::ElemBit(slot, word, index));
                }
                let ExprKind::Name(name) = &base.kind else {
                    return problem(span, "a select is of a variable by its name");
                };
                let slot = self.var_for(name, span)?;
                let slot = checked(self, slot)?;
                let index = self.expr(index)?;
                if self.program.vars[slot].array.is_some() {
                    Ok(LVal::Elem(slot, index))
                } else {
                    Ok(LVal::Bit(slot, index))
                }
            }
            ExprKind::Range(base, op, first, second) => {
                // Bits of one word of an array.
                if let ExprKind::Index(inner, word) = &base.kind
                    && let ExprKind::Name(name) = &inner.kind
                {
                    let slot = self.var_for(name, span)?;
                    let slot = checked(self, slot)?;
                    if self.program.vars[slot].array.is_none() {
                        return problem(
                            span,
                            format!("`{name}` is not an array: select its bits once"),
                        );
                    }
                    let word = self.expr(word)?;
                    let first = self.expr(first)?;
                    let second = self.expr(second)?;
                    return Ok(LVal::ElemPart(
                        slot,
                        Box::new((word, op.clone(), first, second)),
                    ));
                }
                let ExprKind::Name(name) = &base.kind else {
                    return problem(span, "a part select is of a variable by its name");
                };
                let slot = self.var_for(name, span)?;
                let slot = checked(self, slot)?;
                let first = self.expr(first)?;
                let second = self.expr(second)?;
                Ok(LVal::Part(slot, op.clone(), first, second))
            }
            ExprKind::Concat(items) => {
                let mut parts = Vec::new();
                for item in items {
                    parts.push(self.lval(item)?);
                }
                Ok(LVal::Concat(parts))
            }
            _ => problem(span, "this cannot be given a value"),
        }
    }

    // ---- expressions ----

    fn binary(&mut self, left: Node, op: &str, right: Node, span: Span) -> Made<Node> {
        let (width, signed) = match op {
            "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "~^" | "^~" => {
                (left.width.max(right.width), left.signed && right.signed)
            }
            "**" | "<<" | ">>" | "<<<" | ">>>" => (left.width, left.signed),
            "==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">=" | "&&" | "||" => (1, false),
            "==?" | "!=?" => return problem(span, format!("`{op}` is not taken")),
            _ => return problem(span, format!("`{op}` is not an operator here")),
        };
        Ok(Node {
            x: X::Binary(Box::new(left), op.to_owned(), Box::new(right)),
            width,
            signed,
        })
    }

    /// What a `$dumpvars` names: its levels, then each place. With no
    /// place, the testbench; a place not of the design (a variable of
    /// the testbench) names nothing of it.
    fn dumps(&mut self, args: &[Option<ast::Expr>], span: Span) -> Made<Vec<Dump>> {
        let Some((first, places)) = args.split_first() else {
            return Ok(vec![Dump {
                levels: 0,
                from: None,
            }]);
        };
        let levels = match first {
            Some(first) => self.constant(first)?,
            None => 0,
        };
        let levels = u32::try_from(levels).map_err(|_| Problem {
            span,
            message: "`$dumpvars` takes a number of levels, 0 or more".into(),
        })?;
        if places.is_empty() {
            return Ok(vec![Dump { levels, from: None }]);
        }
        let mut dumps = Vec::new();
        for place in places.iter().flatten() {
            match &place.kind {
                ExprKind::Name(name) if Some(name) == self.instance.as_ref() => dumps.push(Dump {
                    levels,
                    from: Some(String::new()),
                }),
                ExprKind::Name(name) if *name == self.program.module => {
                    dumps.push(Dump { levels, from: None })
                }
                ExprKind::Member(..) => match self.dut_path(place) {
                    Some(path) => dumps.push(Dump {
                        levels,
                        from: Some(path),
                    }),
                    None => {
                        return problem(
                            place.span,
                            "a place to dump is of the design placed, by its instance's name",
                        );
                    }
                },
                _ => {}
            }
        }
        Ok(dumps)
    }

    /// A design's signal named by the way to it: `dut.inner.x`.
    fn dut_path(&self, expr: &ast::Expr) -> Option<String> {
        match &expr.kind {
            ExprKind::Member(base, name) => match &base.kind {
                ExprKind::Name(first) if Some(first) == self.instance.as_ref() => {
                    Some(name.clone())
                }
                _ => Some(format!("{}.{name}", self.dut_path(base)?)),
            },
            _ => None,
        }
    }

    fn select_base(&mut self, base: &ast::Expr) -> Made<(Node, i64, i64)> {
        let node = self.expr(base)?;
        let (msb, lsb) = match &node.x {
            X::Var(slot) | X::Elem(slot, _) => {
                (self.program.vars[*slot].msb, self.program.vars[*slot].lsb)
            }
            _ => (i64::from(node.width) - 1, 0),
        };
        Ok((node, msb, lsb))
    }

    fn expr(&mut self, expr: &ast::Expr) -> Made<Node> {
        let span = expr.span;
        let node = |x: X, width: u32, signed: bool| Node { x, width, signed };
        match &expr.kind {
            ExprKind::Number(text) => match bits::number(text) {
                Some((value, signed)) => Ok(node(X::Const(value.clone()), value.width(), signed)),
                None => problem(span, format!("`{text}` is not a number")),
            },
            ExprKind::Real(_) => problem(span, "real numbers are not taken in a testbench"),
            ExprKind::Str(text) => {
                let value = bits::from_string(unquote(text).as_bytes());
                Ok(node(X::Const(value.clone()), value.width(), false))
            }
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Sym::Var(slot)) => {
                    let var = &self.program.vars[slot];
                    if var.array.is_some() {
                        return problem(span, format!("`{name}` is an array: read one word of it"));
                    }
                    Ok(node(X::Var(slot), var.width, var.signed))
                }
                Some(Sym::Param(at)) => {
                    let (value, signed) = self.params[at].clone();
                    Ok(node(X::Const(value.clone()), value.width(), signed))
                }
                Some(Sym::Function(index)) => self.function(index, &[], span),
                Some(Sym::Task(_)) => problem(span, format!("`{name}` is a task, not a value")),
                None => problem(span, format!("there is no `{name}`")),
            },
            ExprKind::Member(..) => match self.dut_path(expr) {
                Some(path) => match self.design.signals.get(&path) {
                    Some(&width) => Ok(node(X::Dut(path), width, false)),
                    None if self.design.memories.contains_key(&path) => {
                        problem(span, format!("`{path}` is a memory: read one word of it"))
                    }
                    None => problem(span, format!("the design has no `{path}`")),
                },
                None => problem(
                    span,
                    "a name with dots is of the design placed, by its instance's name",
                ),
            },
            ExprKind::Index(base, index) => {
                // A word of a memory of the design, by the way to it.
                if let ExprKind::Member(..) = &base.kind
                    && let Some(path) = self.dut_path(base)
                    && let Some(&width) = self.design.memories.get(&path)
                {
                    let index = self.expr(index)?;
                    return Ok(node(X::DutWord(path, Box::new(index)), width, false));
                }
                if let ExprKind::Name(name) = &base.kind
                    && let Some(Sym::Var(slot)) = self.lookup(name)
                    && self.program.vars[slot].array.is_some()
                {
                    let index = self.expr(index)?;
                    let var = &self.program.vars[slot];
                    return Ok(node(X::Elem(slot, Box::new(index)), var.width, var.signed));
                }
                let (base, msb, lsb) = self.select_base(base)?;
                let index = self.expr(index)?;
                Ok(node(
                    X::Bit(Box::new(base), Box::new(index), msb, lsb),
                    1,
                    false,
                ))
            }
            ExprKind::Range(base, op, first, second) => {
                let (base, msb, lsb) = self.select_base(base)?;
                let first = self.expr(first)?;
                let second = self.expr(second)?;
                let width = if op == ":" {
                    let (Some(a), Some(b)) = (
                        fold(&first).and_then(|v| bits::to_i64(&v, first.signed)),
                        fold(&second).and_then(|v| bits::to_i64(&v, second.signed)),
                    ) else {
                        return problem(span, "a part select's bounds are constants");
                    };
                    (a - b).unsigned_abs() as u32 + 1
                } else {
                    let Some(width) = fold(&second).and_then(|v| bits::to_i64(&v, second.signed))
                    else {
                        return problem(span, "a part select's width is a constant");
                    };
                    width as u32
                };
                Ok(node(
                    X::Part(
                        Box::new(base),
                        op.clone(),
                        Box::new(first),
                        Box::new(second),
                        msb,
                        lsb,
                    ),
                    width,
                    false,
                ))
            }
            ExprKind::Unary(op, inner) => {
                let inner = self.expr(inner)?;
                let (width, signed) = match op.as_str() {
                    "+" | "-" | "~" => (inner.width, inner.signed),
                    _ => (1, false),
                };
                Ok(node(X::Unary(op.clone(), Box::new(inner)), width, signed))
            }
            ExprKind::Binary(left, op, right) => {
                let left = self.expr(left)?;
                let right = self.expr(right)?;
                self.binary(left, op, right, span)
            }
            ExprKind::Ternary(cond, yes, no) => {
                let cond = self.expr(cond)?;
                let yes = self.expr(yes)?;
                let no = self.expr(no)?;
                let (width, signed) = (yes.width.max(no.width), yes.signed && no.signed);
                Ok(node(
                    X::Ternary(Box::new(cond), Box::new(yes), Box::new(no)),
                    width,
                    signed,
                ))
            }
            ExprKind::Concat(items) => {
                let mut parts = Vec::new();
                for item in items {
                    parts.push(self.expr(item)?);
                }
                let width = parts.iter().map(|part| part.width).sum();
                Ok(node(X::Concat(parts), width, false))
            }
            ExprKind::Repeat(count, items) => {
                let count = self.constant(count)?;
                let mut parts = Vec::new();
                for item in items {
                    parts.push(self.expr(item)?);
                }
                let width = parts.iter().map(|part| part.width).sum::<u32>() * count.max(0) as u32;
                Ok(node(X::Repeat(count.max(0) as u32, parts), width, false))
            }
            ExprKind::Paren(inner) => self.expr(inner),
            ExprKind::System(name, args) => self.system(name, args.as_deref().unwrap_or(&[]), span),
            ExprKind::Call(target, args) => match &target.kind {
                ExprKind::Name(name) => match self.lookup(name) {
                    Some(Sym::Function(index)) => self.function(index, args, span),
                    _ => problem(span, format!("there is no function `{name}`")),
                },
                _ => problem(span, "a function is called by its name"),
            },
            ExprKind::MinTypMax(_, typ, _) => self.expr(typ),
            ExprKind::Cast(..)
            | ExprKind::Pattern(_)
            | ExprKind::Keyword(_)
            | ExprKind::Sized(..)
            | ExprKind::Attributed(..) => problem(span, "this is not taken in a testbench"),
        }
    }

    fn function(&mut self, index: usize, args: &[Option<ast::Expr>], span: Span) -> Made<Node> {
        let sub = self.program.subs[index].clone();
        let Some(result) = sub.result else {
            return problem(span, format!("`{}` is a task, not a function", sub.name));
        };
        if args.len() != sub.ports.len() {
            return problem(
                span,
                format!(
                    "`{}` takes {} arguments, not {}",
                    sub.name,
                    sub.ports.len(),
                    args.len()
                ),
            );
        }
        let mut given = Vec::new();
        for arg in args {
            match arg {
                Some(arg) => given.push(self.expr(arg)?),
                None => return problem(span, format!("an argument of `{}` is missing", sub.name)),
            }
        }
        let var = &self.program.vars[result];
        Ok(Node {
            x: X::Call(index, given),
            width: var.width,
            signed: var.signed,
        })
    }

    fn system(&mut self, name: &str, args: &[Option<ast::Expr>], span: Span) -> Made<Node> {
        let node = |x: X, width: u32, signed: bool| Node { x, width, signed };
        let arg = |compiler: &mut Self, at: usize| -> Made<Node> {
            match args.get(at) {
                Some(Some(expr)) => compiler.expr(expr),
                _ => problem(span, format!("`{name}` needs an argument")),
            }
        };
        match name {
            "$time" | "$stime" | "$realtime" => {
                Ok(node(X::Time, if name == "$stime" { 32 } else { 64 }, false))
            }
            "$random" | "$urandom" => {
                let seed = match args.first() {
                    Some(Some(expr)) => Some(Box::new(self.lval(expr)?)),
                    _ => None,
                };
                if name == "$random" {
                    Ok(node(X::Random(seed), 32, true))
                } else {
                    Ok(node(X::Urandom(seed), 32, false))
                }
            }
            "$signed" => {
                let inner = arg(self, 0)?;
                let width = inner.width;
                Ok(node(X::Signed(Box::new(inner)), width, true))
            }
            "$unsigned" => {
                let inner = arg(self, 0)?;
                let width = inner.width;
                Ok(node(X::Unsigned(Box::new(inner)), width, false))
            }
            "$clog2" => {
                let inner = arg(self, 0)?;
                let Some(value) = fold(&inner).and_then(|v| bits::to_i64(&v, false)) else {
                    return problem(span, "`$clog2` of a constant");
                };
                let mut log = 0;
                while (1i64 << log) < value {
                    log += 1;
                }
                Ok(node(X::Const(Value::from_u64(32, log)), 32, true))
            }
            "$bits" => {
                let inner = arg(self, 0)?;
                Ok(node(
                    X::Const(Value::from_u64(32, u64::from(inner.width))),
                    32,
                    true,
                ))
            }
            "$test$plusargs" | "$value$plusargs" => {
                let Some(Some(ast::Expr {
                    kind: ExprKind::Str(text),
                    ..
                })) = args.first()
                else {
                    return problem(span, format!("`{name}` takes a string first"));
                };
                let place = if name == "$value$plusargs" {
                    match args.get(1) {
                        Some(Some(expr)) => Some(Box::new(self.lval(expr)?)),
                        _ => {
                            return problem(
                                span,
                                "`$value$plusargs` needs a variable to give the value to",
                            );
                        }
                    }
                } else {
                    None
                };
                Ok(node(X::Plusargs(unquote(text), place), 32, false))
            }
            other => problem(span, format!("`{other}` is not taken in a testbench")),
        }
    }
}

/// A constant expression's value, if it is one: numbers, parameters
/// already given, and the operators on them.
pub fn fold(node: &Node) -> Option<Value> {
    struct Constants;
    impl super::eval::Leaves for Constants {
        fn leaf(&mut self, _: &Node) -> Result<Value, String> {
            Err("not a constant".into())
        }
    }
    super::eval::eval(node, node.width, node.signed, &mut Constants).ok()
}

/// How many assignments to each name there are in a statement.
fn count_assigned(stmt: &ast::Stmt, counts: &mut HashMap<String, usize>) {
    let mut note = |target: &ast::Expr| {
        let mut base = target;
        while let ExprKind::Index(inner, _) | ExprKind::Range(inner, _, _, _) = &base.kind {
            base = inner;
        }
        if let ExprKind::Name(name) = &base.kind {
            *counts.entry(name.clone()).or_default() += 1;
        }
    };
    let each = |inner: &Option<Box<ast::Stmt>>, counts: &mut HashMap<String, usize>| {
        if let Some(inner) = inner {
            count_assigned(inner, counts);
        }
    };
    match &stmt.kind {
        StmtKind::Assign { lhs, .. } => note(lhs),
        StmtKind::Step { target, .. } => note(target),
        StmtKind::Block { stmts, .. } => {
            stmts.iter().for_each(|inner| count_assigned(inner, counts))
        }
        StmtKind::If {
            then, otherwise, ..
        } => {
            each(then, counts);
            if let Some(otherwise) = otherwise {
                each(otherwise, counts);
            }
        }
        StmtKind::Case { items, .. } => items
            .iter()
            .filter_map(|item| item.stmt.as_ref())
            .for_each(|inner| count_assigned(inner, counts)),
        StmtKind::For {
            init, step, body, ..
        } => {
            init.iter()
                .chain(step)
                .for_each(|inner| count_assigned(inner, counts));
            each(body, counts);
        }
        StmtKind::While { body, .. }
        | StmtKind::DoWhile { body, .. }
        | StmtKind::Repeat { body, .. }
        | StmtKind::Forever(body) => each(body, counts),
        StmtKind::Timed { stmt, .. } | StmtKind::Wait { stmt, .. } => each(stmt, counts),
        _ => {}
    }
}
