//! A module elaborated for the values of its parameters, and made into
//! cells: its declarations, `generate` expanded, its `assign`s, gates and
//! instances, each expression by Verilog's rules of width and sign.

use std::collections::HashMap;
use std::rc::Rc;

use creda_core::ir::{self, BitRef, Dir};
use creda_core::ops;
use creda_core::value::{Bit, Value};
use creda_verilog::Span;
use creda_verilog::ast::{
    self, DeclKind, Dim, Expr, ExprKind, GenBlock, GenBody, Item, ItemKind, Ports, Stmt, StmtKind,
};

mod memory;
mod process;

use crate::File;
use crate::cells::{Builder, Sig, constant, fit, value_of};

type Made<T> = Result<T, String>;

/// The names of the modules a module places, in `generate` too.
pub fn placed_names(module: &ast::Module) -> Vec<String> {
    let mut names = Vec::new();
    fn walk(items: &[Item], names: &mut Vec<String>) {
        for item in items {
            match &item.kind {
                ItemKind::Instance(instance) => names.push(instance.module.clone()),
                ItemKind::Generate(inner) => walk(inner, names),
                ItemKind::GenBlock(block) => walk(&block.items, names),
                ItemKind::GenFor { body, .. } => body_walk(body, names),
                ItemKind::GenIf {
                    then, otherwise, ..
                } => {
                    body_walk(then, names);
                    if let Some(otherwise) = otherwise {
                        body_walk(otherwise, names);
                    }
                }
                ItemKind::GenCase { items, .. } => {
                    for (_, body) in items {
                        body_walk(body, names);
                    }
                }
                _ => {}
            }
        }
    }
    fn body_walk(body: &GenBody, names: &mut Vec<String>) {
        match body {
            GenBody::Block(block) => walk(&block.items, names),
            GenBody::Item(item) => walk(std::slice::from_ref(item), names),
        }
    }
    walk(&module.items, &mut names);
    names
}

/// A port of a module made: its name, direction and width.
#[derive(Clone)]
pub struct PortShape {
    pub name: String,
    pub dir: Dir,
    pub width: u32,
}

pub struct Synth<'r> {
    modules: HashMap<String, (Rc<File>, Rc<ast::Module>)>,
    /// A file a design reads (`$readmemh`), by the name it gives.
    read: &'r dyn Fn(&str) -> Option<String>,
    /// What each module made is called, by its name and its parameters'
    /// values.
    done: HashMap<String, String>,
    out: Vec<ir::Module>,
    ports: HashMap<String, Vec<PortShape>>,
    stack: Vec<String>,
}

/// A parameter given by an instance: by name or in order, its value.
pub type Given = (Option<String>, Value, bool);

impl<'r> Synth<'r> {
    pub fn new(
        modules: HashMap<String, (Rc<File>, Rc<ast::Module>)>,
        read: &'r dyn Fn(&str) -> Option<String>,
    ) -> Self {
        Synth {
            modules,
            read,
            done: HashMap::new(),
            out: Vec::new(),
            ports: HashMap::new(),
            stack: Vec::new(),
        }
    }

    pub fn finish(self) -> Vec<ir::Module> {
        self.out
    }

    /// The module `name` made for the parameters given: its name in the
    /// netlist.
    pub fn specialize(&mut self, name: &str, given: &[Given]) -> Made<String> {
        let (file, module) = self
            .modules
            .get(name)
            .cloned()
            .ok_or_else(|| format!("there is no module `{name}`"))?;
        let mut ctx = Ctx {
            synth: self,
            file: file.clone(),
            b: Builder::new(name),
            scopes: vec![HashMap::new()],
            prefix: String::new(),
            blocks: 0,
            steps: 0,
            ports: Vec::new(),
            params: Vec::new(),
            functions: Vec::new(),
            block: None,
            flops: Vec::new(),
            memories: Vec::new(),
            registers: std::collections::HashSet::new(),
        };
        ctx.header(&module, given)?;
        // Made once for each set of values.
        let key = format!(
            "{name}#{}",
            ctx.params
                .iter()
                .map(|(name, value)| format!("{name}={value:?}"))
                .collect::<Vec<_>>()
                .join(",")
        );
        if let Some(done) = ctx.synth.done.get(&key) {
            return Ok(done.clone());
        }
        if ctx.synth.stack.contains(&key) {
            return Err(format!("`{name}` places itself"));
        }
        let made = if given.is_empty() {
            name.to_owned()
        } else {
            let values: Vec<String> = ctx
                .params
                .iter()
                .map(|(name, value)| match value.to_u64() {
                    Some(number) => format!("{name}={number}"),
                    None => format!("{name}={value}"),
                })
                .collect();
            format!("{name}#({})", values.join(","))
        };
        ctx.b.module.name = made.clone();
        ctx.synth.stack.push(key.clone());
        let result = ctx.body(&module);
        ctx.synth.stack.pop();
        result?;
        let ports = ctx.ports.clone();
        let mut built = ctx.b.module;
        setundef(&mut built);
        self.ports.insert(made.clone(), ports);
        self.done.insert(key, made.clone());
        self.out.push(built);
        Ok(made)
    }
}

/// A constant X given to a cell is a 0, as `setundef -zero` has it.
fn setundef(module: &mut ir::Module) {
    for instance in &mut module.instances {
        for conn in &mut instance.conns {
            if conn.dir == Some(Dir::Out) {
                continue;
            }
            for bit in &mut conn.bits {
                if matches!(*bit, BitRef::Const(Bit::X | Bit::Z)) {
                    *bit = BitRef::Const(Bit::Zero);
                }
            }
        }
    }
}

#[derive(Clone)]
struct Signal {
    bits: Sig,
    msb: i64,
    lsb: i64,
    signed: bool,
}

#[derive(Clone)]
enum Entry {
    Signal(Signal),
    /// A parameter, a genvar, a constant function's variable: a value,
    /// whether signed, and the range it was declared with.
    Const(Value, bool, i64, i64),
    Function(Rc<ast::Subroutine>),
    Task(Rc<ast::Subroutine>),
    /// A memory: its place among the module's.
    Memory(usize),
}

struct Ctx<'s, 'r> {
    synth: &'s mut Synth<'r>,
    file: Rc<File>,
    b: Builder,
    scopes: Vec<HashMap<String, Entry>>,
    /// The names of the generate blocks around, as `blk[2].`.
    prefix: String,
    /// Unnamed generate blocks so far.
    blocks: usize,
    /// Steps of constant functions, against one that never ends.
    steps: u64,
    ports: Vec<PortShape>,
    /// The parameters' values, in order.
    params: Vec<(String, Value)>,
    /// The constant functions running, innermost last.
    functions: Vec<String>,
    /// The block of statements being run, if one is.
    block: Option<process::Block>,
    /// The flops the module's blocks make.
    flops: Vec<process::Flop>,
    memories: Vec<memory::Memory>,
    /// Memories to be made registers, by name: see
    /// [`memory::written_where_cells_are_not`].
    registers: std::collections::HashSet<String>,
}

/// How a constant function's statements end.
enum Flow {
    Next,
    Return,
}

impl Ctx<'_, '_> {
    fn fail<T>(&self, span: Span, message: impl Into<String>) -> Made<T> {
        Err(self.file.at(span, message))
    }

    fn lookup(&self, name: &str) -> Option<Entry> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).cloned())
    }

    fn declare(&mut self, name: &str, entry: Entry) {
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name.to_owned(), entry);
    }

    fn set(&mut self, name: &str, entry: Entry) {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(slot) = scope.get_mut(name) {
                *slot = entry;
                return;
            }
        }
    }

    // ---- the module's parameters and ports ----

    /// The parameters, given or their defaults, in order.
    fn header(&mut self, module: &ast::Module, given: &[Given]) -> Made<()> {
        let mut ordered = given.iter().filter(|(name, _, _)| name.is_none());
        let mut params: Vec<&ast::Decl> = module.params.iter().flatten().collect();
        // Parameters declared in the body are given values too, and in
        // order after the header's if it has none.
        for item in &module.items {
            if let ItemKind::Decl(
                decl @ ast::Decl {
                    kind:
                        DeclKind::Param {
                            keyword: Some(keyword),
                            ..
                        },
                    ..
                },
            ) = &item.kind
                && keyword == "parameter"
            {
                params.push(decl);
            }
        }
        for decl in params {
            let DeclKind::Param { ty, names, keyword } = &decl.kind else {
                continue;
            };
            let local = keyword.as_deref() == Some("localparam");
            for one in names {
                let by_name = given
                    .iter()
                    .find(|(name, _, _)| name.as_deref() == Some(one.name.as_str()));
                let chosen = if local {
                    None
                } else {
                    by_name.or_else(|| ordered.next())
                };
                let (value, signed) = match chosen {
                    Some((_, value, signed)) => (value.clone(), *signed),
                    None => {
                        let init = one.init.as_ref().unwrap();
                        self.constant(init)?
                    }
                };
                let (value, signed) = self.typed(ty, value, signed, decl.span)?;
                self.params.push((one.name.clone(), value.clone()));
                let width = value.width();
                self.declare(
                    &one.name,
                    Entry::Const(value, signed, i64::from(width) - 1, 0),
                );
            }
        }
        if let Some((name, _, _)) = given.iter().find(|(name, _, _)| {
            name.as_ref()
                .is_some_and(|name| !self.params.iter().any(|(each, _)| each == name))
        }) {
            return Err(format!(
                "`{}` has no parameter `{}`",
                module.name,
                name.as_deref().unwrap_or("")
            ));
        }
        Ok(())
    }

    /// A parameter's value as its type has it: its range and sign, if it
    /// was given them.
    fn typed(
        &mut self,
        ty: &ast::DataType,
        value: Value,
        signed: bool,
        span: Span,
    ) -> Made<(Value, bool)> {
        if ty.keyword.is_none() && ty.packed.is_empty() && ty.signing.is_none() {
            return Ok((value, signed));
        }
        let (width, typed_signed, _, _) = self.shape_of(ty, span)?;
        Ok((ops::resize(&value, width, signed), typed_signed))
    }

    /// A type's width, sign, and range.
    fn shape_of(&mut self, ty: &ast::DataType, span: Span) -> Made<(u32, bool, i64, i64)> {
        let (base, base_signed) = match ty.keyword.as_deref() {
            None | Some("reg" | "logic" | "bit" | "wire") => (None, false),
            Some("integer" | "int") => (Some(32), true),
            Some("time") => (Some(64), false),
            Some("byte") => (Some(8), true),
            Some("shortint") => (Some(16), true),
            Some("longint") => (Some(64), true),
            Some(other) => return self.fail(span, format!("`{other}` is not taken")),
        };
        let signed = match ty.signing.as_deref() {
            Some("signed") => true,
            Some("unsigned") => false,
            _ => base_signed,
        };
        if let Some(width) = base {
            return Ok((width, signed, i64::from(width) - 1, 0));
        }
        let (msb, lsb) = self.range(&ty.packed, span)?;
        Ok(((msb - lsb).unsigned_abs() as u32 + 1, signed, msb, lsb))
    }

    fn range(&mut self, dims: &[Dim], span: Span) -> Made<(i64, i64)> {
        match dims {
            [] => Ok((0, 0)),
            [Dim::Range(msb, lsb)] => Ok((self.integer(msb)?, self.integer(lsb)?)),
            [Dim::Size(size)] => Ok((self.integer(size)? - 1, 0)),
            _ => self.fail(span, "more than one packed range is not taken"),
        }
    }

    fn new_signal(&mut self, name: &str, width: u32, msb: i64, lsb: i64, signed: bool) -> Signal {
        let bits = self.b.fresh(width);
        self.b.module.nets.push(ir::Net {
            name: format!("{}{name}", self.prefix),
            bits: bits.clone(),
            public: true,
            init: None,
            src: None,
        });
        Signal {
            bits,
            msb,
            lsb,
            signed,
        }
    }

    fn body(&mut self, module: &ast::Module) -> Made<()> {
        // Ports with their types in the list.
        let mut order: Vec<String> = Vec::new();
        let mut dirs: HashMap<String, Dir> = HashMap::new();
        match &module.ports {
            Ports::Ansi(ports) => {
                let mut dir = "input".to_owned();
                let mut ty = ast::DataType::default();
                for port in ports {
                    if let Some(given) = &port.dir {
                        dir = given.clone();
                        ty = port.ty.clone();
                    } else if port.ty.keyword.is_some()
                        || !port.ty.packed.is_empty()
                        || port.ty.signing.is_some()
                    {
                        ty = port.ty.clone();
                    }
                    let (width, signed, msb, lsb) = self.shape_of(&ty, port.span)?;
                    let signal = self.new_signal(&port.name, width, msb, lsb, signed);
                    // `output reg q = 1`: its value at power-up.
                    if let Some(init) = &port.default {
                        let (value, given) = self.constant(init)?;
                        self.set_init(&signal.bits, &ops::resize(&value, width, given));
                    }
                    self.declare(&port.name, Entry::Signal(signal));
                    order.push(port.name.clone());
                    dirs.insert(port.name.clone(), direction(&dir));
                }
            }
            Ports::Old(conns) => {
                for conn in conns {
                    match (&conn.name, &conn.expr) {
                        (
                            None,
                            Some(Expr {
                                kind: ExprKind::Name(name),
                                ..
                            }),
                        ) => order.push(name.clone()),
                        (None, None) => {}
                        _ => {
                            return Err(format!(
                                "`{}`: a port that is an expression is not taken",
                                module.name
                            ));
                        }
                    }
                }
            }
            Ports::None | Ports::Dots => {}
        }
        self.registers = memory::written_where_cells_are_not(&module.items);
        self.items(&module.items, &mut dirs)?;
        for name in order {
            let Some(Entry::Signal(signal)) = self.lookup(&name) else {
                return Err(format!(
                    "`{}`: the port `{name}` is not declared",
                    module.name
                ));
            };
            let dir = dirs
                .get(&name)
                .copied()
                .ok_or_else(|| format!("`{}`: the port `{name}` has no direction", module.name))?;
            self.ports.push(PortShape {
                name: name.clone(),
                dir,
                width: signal.bits.len() as u32,
            });
            self.b.module.ports.push(ir::Port {
                name,
                dir,
                bits: signal.bits,
            });
        }
        self.emit_memories();
        self.flops();
        self.constants_kept();
        self.b.sweep();
        Ok(())
    }

    /// The items of a scope: its declarations first, then what they make.
    fn items(&mut self, items: &[Item], dirs: &mut HashMap<String, Dir>) -> Made<()> {
        for item in items {
            self.declaration(item, dirs)?;
        }
        for item in items {
            self.logic(item)?;
        }
        Ok(())
    }

    fn declaration(&mut self, item: &Item, dirs: &mut HashMap<String, Dir>) -> Made<()> {
        let span = item.span;
        let ItemKind::Decl(decl) = &item.kind else {
            if let ItemKind::Function(sub) = &item.kind {
                self.declare(&sub.name, Entry::Function(Rc::new(sub.clone())));
            }
            if let ItemKind::Task(sub) = &item.kind {
                self.declare(&sub.name, Entry::Task(Rc::new(sub.clone())));
            }
            return Ok(());
        };
        match &decl.kind {
            DeclKind::Param { keyword, ty, names } => {
                // A module's parameters are given in its header; a
                // localparam is worked out here.
                if keyword.as_deref() == Some("parameter") && self.scopes.len() == 1 {
                    return Ok(());
                }
                for one in names {
                    let (value, signed) = self.constant(one.init.as_ref().unwrap())?;
                    let (value, signed) = self.typed(ty, value, signed, span)?;
                    let width = value.width();
                    self.declare(
                        &one.name,
                        Entry::Const(value, signed, i64::from(width) - 1, 0),
                    );
                }
            }
            DeclKind::Port { dir, ty, names, .. } => {
                let (width, signed, msb, lsb) = self.shape_of(ty, span)?;
                for one in names {
                    dirs.insert(one.name.clone(), direction(dir));
                    if let Some(Entry::Signal(_)) = self.lookup(&one.name) {
                        continue;
                    }
                    let signal = self.new_signal(&one.name, width, msb, lsb, signed);
                    self.declare(&one.name, Entry::Signal(signal));
                }
            }
            DeclKind::Net { ty, names, .. } | DeclKind::Var { ty, names, .. } => {
                let (width, signed, msb, lsb) = self.shape_of(ty, span)?;
                for one in names {
                    if !one.dims.is_empty() {
                        self.declare_memory(&one.name, (width, signed, msb, lsb), &one.dims, span)?;
                        continue;
                    }
                    match self.lookup(&one.name) {
                        // A port declared again as a wire or reg, its
                        // range and sign from here if the port had none.
                        Some(Entry::Signal(signal))
                            if self.scopes.len() == 1 && dirs.contains_key(&one.name) =>
                        {
                            if signal.bits.len() as u32 != width && width != 1 {
                                return self.fail(
                                    span,
                                    format!(
                                        "`{}` is declared {} bits wide and {width}",
                                        one.name,
                                        signal.bits.len()
                                    ),
                                );
                            }
                            if signed && !signal.signed {
                                let mut signal = signal.clone();
                                signal.signed = true;
                                self.set(&one.name, Entry::Signal(signal));
                            }
                        }
                        _ => {
                            let signal = self.new_signal(&one.name, width, msb, lsb, signed);
                            self.declare(&one.name, Entry::Signal(signal));
                        }
                    }
                }
            }
            DeclKind::Genvar(_) | DeclKind::Event(_) => {}
        }
        Ok(())
    }

    fn logic(&mut self, item: &Item) -> Made<()> {
        let span = item.span;
        match &item.kind {
            ItemKind::Decl(decl) => {
                let names = match &decl.kind {
                    DeclKind::Net { names, keyword, .. } => {
                        // supply0 and supply1 are driven.
                        if keyword == "supply0" || keyword == "supply1" {
                            for one in names {
                                let target = self
                                    .lvalue(&Expr::new(ExprKind::Name(one.name.clone()), span))?;
                                let bit = if keyword == "supply1" {
                                    Bit::One
                                } else {
                                    Bit::Zero
                                };
                                self.b.drive(vec![BitRef::Const(bit); target.len()], target);
                            }
                        }
                        names
                    }
                    DeclKind::Var { names, .. } => names,
                    _ => return Ok(()),
                };
                for one in names {
                    if let Some(init) = &one.init {
                        // A variable's, its value at power-up.
                        if matches!(decl.kind, DeclKind::Var { .. }) {
                            let Some(Entry::Signal(signal)) = self.lookup(&one.name) else {
                                continue;
                            };
                            let width = signal.bits.len() as u32;
                            let (value, signed) = self.constant(init)?;
                            self.set_init(&signal.bits, &ops::resize(&value, width, signed));
                            continue;
                        }
                        let lhs = Expr::new(ExprKind::Name(one.name.clone()), span);
                        self.assign(&lhs, init)?;
                    }
                }
                Ok(())
            }
            ItemKind::Assign { assigns, .. } => {
                for (lhs, rhs) in assigns {
                    self.assign(lhs, rhs)?;
                }
                Ok(())
            }
            ItemKind::Instance(instance) => self.instance(instance, span),
            ItemKind::Gate(gate) => self.gate(gate, span),
            ItemKind::Generate(items) => self.items(items, &mut HashMap::new()),
            ItemKind::GenBlock(block) => self.block(block, None),
            ItemKind::GenIf {
                cond,
                then,
                otherwise,
            } => {
                let (value, _) = self.constant(cond)?;
                if ops::truth(&value) == Some(true) {
                    self.gen_body(then)
                } else if let Some(otherwise) = otherwise {
                    self.gen_body(otherwise)
                } else {
                    Ok(())
                }
            }
            ItemKind::GenCase { expr, items, .. } => {
                let (subject, signed) = self.constant(expr)?;
                for (values, body) in items {
                    for value in values {
                        let (value, other_signed) = self.constant(value)?;
                        let width = subject.width().max(value.width());
                        let both = signed && other_signed;
                        if ops::same(
                            &ops::resize(&subject, width, both),
                            &ops::resize(&value, width, both),
                        ) {
                            return self.gen_body(body);
                        }
                    }
                }
                match items.iter().find(|(values, _)| values.is_empty()) {
                    Some((_, body)) => self.gen_body(body),
                    None => Ok(()),
                }
            }
            ItemKind::GenFor {
                var,
                init,
                cond,
                step,
                body,
                ..
            } => {
                let (mut value, _) = self.constant(init)?;
                let mut count = 0;
                loop {
                    let current = ops::to_i64(&ops::resize(&value, 32, true), true).unwrap_or(0);
                    self.scopes.push(HashMap::new());
                    self.declare(var, Entry::Const(ops::from_i64(32, current), true, 31, 0));
                    let (go, _) = self.constant(cond)?;
                    if ops::truth(&go) != Some(true) {
                        self.scopes.pop();
                        break;
                    }
                    let done = self.gen_body_at(body, Some(current));
                    let next = match &step.kind {
                        StmtKind::Assign { rhs, .. } => self.constant(rhs).map(|(value, _)| value),
                        StmtKind::Step { op, .. } => Ok(ops::from_i64(
                            32,
                            if op == "++" { current + 1 } else { current - 1 },
                        )),
                        _ => self.fail(step.span, "a generate loop steps by an assignment"),
                    };
                    self.scopes.pop();
                    done?;
                    value = next?;
                    count += 1;
                    if count > 100_000 {
                        return self.fail(span, "a generate loop that does not end");
                    }
                }
                Ok(())
            }
            ItemKind::Process { keyword, stmt } => self.process(keyword, stmt, span),
            ItemKind::Task(_)
            | ItemKind::Function(_)
            | ItemKind::Directive(_)
            | ItemKind::Specify(_)
            | ItemKind::Empty => Ok(()),
            ItemKind::Defparam(_) => self.fail(span, "`defparam` is not taken"),
            ItemKind::Typedef { .. } => self.fail(span, "`typedef` is not taken yet"),
            ItemKind::Call(_) => Ok(()),
            ItemKind::Module(_) => self.fail(span, "a module inside a module is not Verilog"),
        }
    }

    fn gen_body(&mut self, body: &GenBody) -> Made<()> {
        self.gen_body_at(body, None)
    }

    /// A generate body; in a loop, at its index.
    fn gen_body_at(&mut self, body: &GenBody, index: Option<i64>) -> Made<()> {
        match body {
            GenBody::Block(block) => self.block(block, index),
            GenBody::Item(item) => {
                self.scopes.push(HashMap::new());
                let result = self.items(std::slice::from_ref(item.as_ref()), &mut HashMap::new());
                self.scopes.pop();
                result
            }
        }
    }

    /// A generate block: its own scope, its names under its own.
    fn block(&mut self, block: &GenBlock, index: Option<i64>) -> Made<()> {
        let label = block
            .label
            .clone()
            .or_else(|| block.prefix.clone())
            .unwrap_or_else(|| {
                self.blocks += 1;
                format!("genblk{}", self.blocks)
            });
        let name = match index {
            Some(index) => format!("{label}[{index}]."),
            None => format!("{label}."),
        };
        let inner = format!("{}{name}", self.prefix);
        let outer = std::mem::replace(&mut self.prefix, inner);
        self.scopes.push(HashMap::new());
        let result = self.items(&block.items, &mut HashMap::new());
        self.scopes.pop();
        self.prefix = outer;
        result
    }

    // ---- what drives what ----

    /// The bits an expression to the left of `=` stands for. A name not
    /// declared is a wire of one bit, as Verilog has it.
    fn lvalue(&mut self, expr: &Expr) -> Made<Sig> {
        match &expr.kind {
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Signal(signal)) => Ok(signal.bits),
                Some(_) => self.fail(expr.span, format!("`{name}` cannot be driven")),
                None => {
                    let signal = self.new_signal(name, 1, 0, 0, false);
                    self.declare(name, Entry::Signal(signal.clone()));
                    Ok(signal.bits)
                }
            },
            ExprKind::Index(base, index) => {
                let signal = self.signal(base)?;
                let at = self.integer(index)?;
                let place = place(at, signal.msb, signal.lsb);
                match usize::try_from(place)
                    .ok()
                    .filter(|place| *place < signal.bits.len())
                {
                    Some(place) => Ok(vec![signal.bits[place]]),
                    None => self.fail(expr.span, "a bit past the end of what it is of"),
                }
            }
            ExprKind::Range(base, op, first, second) => {
                let signal = self.signal(base)?;
                let (a, b) = (self.integer(first)?, self.integer(second)?);
                let (low, width) = self.bounds(op, a, b, &signal);
                if low < 0 || low + i64::from(width) > signal.bits.len() as i64 {
                    return self.fail(expr.span, "bits past the end of what they are of");
                }
                Ok(signal.bits[low as usize..low as usize + width as usize].to_vec())
            }
            ExprKind::Concat(parts) => {
                let mut bits = Vec::new();
                for part in parts.iter().rev() {
                    bits.extend(self.lvalue(part)?);
                }
                Ok(bits)
            }
            ExprKind::Paren(inner) => self.lvalue(inner),
            _ => self.fail(expr.span, "this cannot be driven"),
        }
    }

    fn signal(&self, expr: &Expr) -> Made<Signal> {
        match &expr.kind {
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Signal(signal)) => Ok(signal),
                _ => self.fail(expr.span, format!("there is no wire `{name}`")),
            },
            _ => self.fail(
                expr.span,
                "a select of something other than a name is not taken",
            ),
        }
    }

    /// The lowest place and the width of `[a:b]`, `[a+:b]`, `[a-:b]` in
    /// something declared `[msb:lsb]`.
    fn bounds(&self, op: &str, a: i64, b: i64, signal: &Signal) -> (i64, u32) {
        let (msb, lsb) = (signal.msb, signal.lsb);
        let (top, bottom) = match op {
            ":" => (a, b),
            "+:" => {
                if msb >= lsb {
                    (a + b - 1, a)
                } else {
                    (a, a + b - 1)
                }
            }
            _ => {
                if msb >= lsb {
                    (a, a - b + 1)
                } else {
                    (a - b + 1, a)
                }
            }
        };
        let (high, low) = (place(top, msb, lsb), place(bottom, msb, lsb));
        (high.min(low), (high - low).unsigned_abs() as u32 + 1)
    }

    /// `lhs = rhs`, onto the bits of `lhs`: a choice of Z a tristate
    /// buffer, as Yosys's `tribuf` makes it.
    fn assign(&mut self, lhs: &Expr, rhs: &Expr) -> Made<()> {
        let target = self.lvalue(lhs)?;
        let width = target.len() as u32;
        if let Some((enable, value)) = self.tristate(rhs)? {
            let value = self.sized(value, width)?;
            self.b.tribuf(value, enable, target);
            return Ok(());
        }
        let sig = self.sized(rhs, width)?;
        // All of it Z: nothing drives it.
        if sig.iter().all(|bit| *bit == BitRef::Const(Bit::Z)) {
            return Ok(());
        }
        self.b.drive(sig, target);
        Ok(())
    }

    /// `c ? a : 'bz` or `c ? 'bz : a`: the enable, and what is driven.
    fn tristate<'e>(&mut self, expr: &'e Expr) -> Made<Option<(Sig, &'e Expr)>> {
        let ExprKind::Ternary(cond, yes, no) = &unparen(expr).kind else {
            return Ok(None);
        };
        let all_z = |this: &mut Self, arm: &Expr| -> Made<bool> {
            Ok(match &unparen(arm).kind {
                ExprKind::Number(text) => ops::number(text)
                    .is_some_and(|(value, _)| value.bits().all(|bit| bit == Bit::Z)),
                ExprKind::Repeat(..) | ExprKind::Concat(_) => {
                    let (width, signed) = this.shape(arm)?;
                    let bits = this.make(arm, width, signed)?;
                    bits.iter().all(|bit| *bit == BitRef::Const(Bit::Z))
                }
                _ => false,
            })
        };
        let (enable_when, value) = if all_z(self, no)? {
            (true, yes.as_ref())
        } else if all_z(self, yes)? {
            (false, no.as_ref())
        } else {
            return Ok(None);
        };
        let condition = self.condition(cond)?;
        let enable = if enable_when {
            condition
        } else {
            self.b.unary("$not", condition, false, 1)
        };
        Ok(Some((enable, value)))
    }

    /// An expression at `width` bits, as an assignment takes it: worked out
    /// at the wider of its own width and that, then cut.
    fn sized(&mut self, expr: &Expr, width: u32) -> Made<Sig> {
        let (own, signed) = self.shape(expr)?;
        let sig = self.make(expr, own.max(width), signed)?;
        Ok(fit(&sig, width, signed))
    }

    /// One bit: whether an expression is true.
    fn condition(&mut self, expr: &Expr) -> Made<Sig> {
        let (width, signed) = self.shape(expr)?;
        let sig = self.make(expr, width, signed)?;
        Ok(if sig.len() == 1 {
            sig
        } else {
            self.b.unary("$reduce_bool", sig, false, 1)
        })
    }

    fn instance(&mut self, instance: &ast::Instance, span: Span) -> Made<()> {
        if !self.synth.modules.contains_key(&instance.module) {
            return self.fail(span, format!("there is no module `{}`", instance.module));
        }
        let mut given = Vec::new();
        for conn in instance.params.iter().flatten() {
            let Some(expr) = &conn.expr else { continue };
            let (value, signed) = self.constant(expr)?;
            given.push((conn.name.clone(), value, signed));
        }
        let made = self
            .synth
            .specialize(&instance.module, &given)
            .map_err(|error| {
                if error.contains(": ") {
                    error
                } else {
                    self.file.at(span, error)
                }
            })?;
        let ports = self.synth.ports[&made].clone();
        for item in &instance.items {
            if !item.dims.is_empty() {
                return self.fail(item.span, "an array of instances is not taken");
            }
            let named = item.conns.iter().any(|conn| conn.name.is_some());
            let mut conns = Vec::new();
            for (number, port) in ports.iter().enumerate() {
                let expr = if named {
                    item.conns
                        .iter()
                        .find(|conn| conn.name.as_deref() == Some(port.name.as_str()))
                        .and_then(|conn| conn.expr.as_ref())
                } else {
                    item.conns.get(number).and_then(|conn| conn.expr.as_ref())
                };
                let bits = match (expr, port.dir) {
                    (None, _) => self.b.wires(port.width),
                    (Some(expr), Dir::In) => self.sized(expr, port.width)?,
                    (Some(expr), _) => {
                        let target = self.lvalue(expr)?;
                        let mut bits: Sig = target.into_iter().take(port.width as usize).collect();
                        let more = port.width as usize - bits.len();
                        bits.extend(self.b.wires(more as u32));
                        bits
                    }
                };
                conns.push((port.name.clone(), bits));
            }
            if named
                && let Some(unknown) = item
                    .conns
                    .iter()
                    .filter_map(|conn| conn.name.as_ref())
                    .find(|name| !ports.iter().any(|port| &port.name == *name))
            {
                return self.fail(
                    item.span,
                    format!("`{}` has no port `{unknown}`", instance.module),
                );
            }
            let name = format!("{}{}", self.prefix, item.name);
            self.b.instance(&name, &made, conns);
        }
        Ok(())
    }

    fn gate(&mut self, gate: &ast::Gate, span: Span) -> Made<()> {
        for one in &gate.items {
            let terms = &one.terms;
            if terms.len() < 2 {
                return self.fail(span, "a gate has an output and an input at least");
            }
            match gate.keyword.as_str() {
                "and" | "nand" | "or" | "nor" | "xor" | "xnor" => {
                    let target = self.lvalue(&terms[0])?;
                    let width = target.len() as u32;
                    let kind = match gate.keyword.trim_start_matches('n').trim_start_matches('x') {
                        _ if gate.keyword.contains("and") => "$and",
                        _ if gate.keyword.contains("xor") || gate.keyword == "xnor" => "$xor",
                        _ => "$or",
                    };
                    let mut value = self.sized(&terms[1], width)?;
                    for term in &terms[2..] {
                        let next = self.sized(term, width)?;
                        value = self.b.binary(kind, value, next, (false, false), width);
                    }
                    if matches!(gate.keyword.as_str(), "nand" | "nor" | "xnor") {
                        value = self.b.unary("$not", value, false, width);
                    }
                    self.b.drive(value, target);
                }
                "buf" | "not" => {
                    let input = terms.last().unwrap();
                    for output in &terms[..terms.len() - 1] {
                        let target = self.lvalue(output)?;
                        let width = target.len() as u32;
                        let mut value = self.sized(input, width)?;
                        if gate.keyword == "not" {
                            value = self.b.unary("$not", value, false, width);
                        }
                        self.b.drive(value, target);
                    }
                }
                "bufif0" | "bufif1" | "notif0" | "notif1" => {
                    if terms.len() != 3 {
                        return self.fail(
                            span,
                            format!("`{}` has an output, an input and a control", gate.keyword),
                        );
                    }
                    let target = self.lvalue(&terms[0])?;
                    let width = target.len() as u32;
                    let mut value = self.sized(&terms[1], width)?;
                    if gate.keyword.starts_with("not") {
                        value = self.b.unary("$not", value, false, width);
                    }
                    let mut enable = self.condition(&terms[2])?;
                    if gate.keyword.ends_with('0') {
                        enable = self.b.unary("$not", enable, false, 1);
                    }
                    self.b.tribuf(value, enable, target);
                }
                other => return self.fail(span, format!("the gate `{other}` is not taken")),
            }
        }
        Ok(())
    }

    // ---- expressions ----

    /// An expression's own width and whether it is signed.
    fn shape(&mut self, expr: &Expr) -> Made<(u32, bool)> {
        let span = expr.span;
        Ok(match &expr.kind {
            ExprKind::Number(text) => match ops::number(text) {
                Some((value, signed)) => (value.width(), signed),
                None => return self.fail(span, format!("`{text}` is not a number")),
            },
            ExprKind::Str(text) => ((text.len().saturating_sub(2).max(1) * 8) as u32, false),
            ExprKind::Real(_) => return self.fail(span, "a real number is not taken"),
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Signal(signal)) => (signal.bits.len() as u32, signal.signed),
                Some(Entry::Const(value, signed, _, _)) => (value.width(), signed),
                Some(Entry::Function(sub)) => self.function_shape(&sub, span)?,
                Some(Entry::Task(_)) => {
                    return self.fail(span, format!("`{name}` is a task: it has no value"));
                }
                Some(Entry::Memory(_)) => {
                    return self.fail(
                        span,
                        format!("`{name}` is a memory: it is read a word at a time"),
                    );
                }
                None => return self.fail(span, format!("there is no `{name}`")),
            },
            ExprKind::Index(base, _) => match self.memory_of(base) {
                Some(memory) => self.word_shape(memory),
                None => (1, false),
            },
            ExprKind::Range(base, op, first, second) => {
                if op == ":" {
                    let (a, b) = (self.integer(first)?, self.integer(second)?);
                    let _ = base;
                    ((a - b).unsigned_abs() as u32 + 1, false)
                } else {
                    (self.integer(second)? as u32, false)
                }
            }
            ExprKind::Unary(op, inner) => match op.as_str() {
                "+" | "-" | "~" => self.shape(inner)?,
                _ => (1, false),
            },
            ExprKind::Binary(left, op, right) => {
                let (lw, ls) = self.shape(left)?;
                let (rw, rs) = self.shape(right)?;
                match op.as_str() {
                    "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "~^" | "^~" => {
                        (lw.max(rw), ls && rs)
                    }
                    "**" | "<<" | ">>" | "<<<" | ">>>" => (lw, ls),
                    _ => (1, false),
                }
            }
            ExprKind::Ternary(_, yes, no) => {
                let (yw, ys) = self.shape(yes)?;
                let (nw, ns) = self.shape(no)?;
                (yw.max(nw), ys && ns)
            }
            ExprKind::Concat(parts) => {
                let mut width = 0;
                for part in parts {
                    width += self.shape(part)?.0;
                }
                (width, false)
            }
            ExprKind::Repeat(count, parts) => {
                let count = self.integer(count)?.max(0) as u32;
                let mut width = 0;
                for part in parts {
                    width += self.shape(part)?.0;
                }
                (width * count, false)
            }
            ExprKind::Paren(inner) => self.shape(inner)?,
            ExprKind::System(name, args) => {
                let first = args
                    .as_ref()
                    .and_then(|args| args.first())
                    .and_then(|arg| arg.as_ref());
                match (name.as_str(), first) {
                    ("$signed", Some(inner)) => (self.shape(inner)?.0, true),
                    ("$unsigned", Some(inner)) => (self.shape(inner)?.0, false),
                    ("$clog2" | "$bits", _) => (32, true),
                    _ => return self.fail(span, format!("`{name}` is not taken in a design")),
                }
            }
            ExprKind::Call(target, _) => match &target.kind {
                ExprKind::Name(name) => match self.lookup(name) {
                    Some(Entry::Function(sub)) => self.function_shape(&sub, span)?,
                    _ => return self.fail(span, format!("there is no function `{name}`")),
                },
                _ => return self.fail(span, "a function is called by its name"),
            },
            ExprKind::MinTypMax(_, typ, _) => self.shape(typ)?,
            _ => return self.fail(span, "this is not taken in a design"),
        })
    }

    fn function_shape(&mut self, sub: &ast::Subroutine, span: Span) -> Made<(u32, bool)> {
        if sub.ty.keyword.is_none() && sub.ty.packed.is_empty() && sub.ty.signing.is_none() {
            return Ok((1, false));
        }
        let (width, signed, _, _) = self.shape_of(&sub.ty, span)?;
        Ok((width, signed))
    }

    /// A constant's value: an error if it is not one.
    fn constant(&mut self, expr: &Expr) -> Made<(Value, bool)> {
        let (width, signed) = self.shape(expr)?;
        let sig = self.make(expr, width, signed)?;
        match value_of(&sig) {
            Some(value) => Ok((value, signed)),
            None => self.fail(expr.span, "expected a constant"),
        }
    }

    fn integer(&mut self, expr: &Expr) -> Made<i64> {
        let (value, signed) = self.constant(expr)?;
        match ops::to_i64(&value, signed) {
            Some(number) => Ok(number),
            None => self.fail(expr.span, "expected a known whole number"),
        }
    }

    /// An expression at `width` bits, extended as signed if `signed` (the
    /// context is, and every operand in it).
    fn make(&mut self, expr: &Expr, width: u32, signed: bool) -> Made<Sig> {
        let span = expr.span;
        let own = |this: &mut Self, inner: &Expr| -> Made<Sig> {
            let (width, signed) = this.shape(inner)?;
            this.make(inner, width, signed)
        };
        Ok(match &expr.kind {
            ExprKind::Number(text) => {
                let (value, _) =
                    ops::number(text).ok_or_else(|| self.file.at(span, "not a number"))?;
                fit(&constant(&value), width, signed)
            }
            ExprKind::Str(text) => {
                let value = ops::from_string(text.trim_matches('"').as_bytes());
                fit(&constant(&value), width, false)
            }
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Signal(signal)) => fit(&self.read(&signal), width, signed),
                Some(Entry::Const(value, _, _, _)) => fit(&constant(&value), width, signed),
                Some(Entry::Function(sub)) => {
                    let value = self.call(&sub, &[], span)?;
                    fit(&value, width, signed)
                }
                Some(Entry::Task(_)) => {
                    return self.fail(span, format!("`{name}` is a task: it has no value"));
                }
                Some(Entry::Memory(_)) => {
                    return self.fail(
                        span,
                        format!("`{name}` is a memory: it is read a word at a time"),
                    );
                }
                None => return self.fail(span, format!("there is no `{name}`")),
            },
            ExprKind::Index(base, index) => match self.memory_of(base) {
                Some(memory) => {
                    let word = self.read_memory(memory, index)?;
                    fit(&word, width, signed)
                }
                None => {
                    let bit = self.select(base, ":", index, index, span)?;
                    fit(&bit, width, false)
                }
            },
            ExprKind::Range(base, op, first, second) => {
                let bits = self.select(base, op, first, second, span)?;
                fit(&bits, width, false)
            }
            ExprKind::Paren(inner) => self.make(inner, width, signed)?,
            ExprKind::MinTypMax(_, typ, _) => self.make(typ, width, signed)?,
            ExprKind::Unary(op, inner) => match op.as_str() {
                "+" => self.make(inner, width, signed)?,
                "-" => {
                    let a = self.make(inner, width, signed)?;
                    self.b.unary("$neg", a, signed, width)
                }
                "~" => {
                    let a = self.make(inner, width, signed)?;
                    self.b.unary("$not", a, signed, width)
                }
                "!" => {
                    let a = own(self, inner)?;
                    let bit = self.b.unary("$logic_not", a, false, 1);
                    fit(&bit, width, false)
                }
                reduce => {
                    let a = own(self, inner)?;
                    let (kind, invert) = match reduce {
                        "&" => ("$reduce_and", false),
                        "|" => ("$reduce_or", false),
                        "^" => ("$reduce_xor", false),
                        "~&" => ("$reduce_and", true),
                        "~|" => ("$reduce_or", true),
                        _ => ("$reduce_xnor", false),
                    };
                    let mut bit = self.b.unary(kind, a, false, 1);
                    if invert {
                        bit = self.b.unary("$not", bit, false, 1);
                    }
                    fit(&bit, width, false)
                }
            },
            ExprKind::Binary(left, op, right) => self.binary(left, op, right, width, signed)?,
            ExprKind::Ternary(cond, yes, no) => {
                let select = self.condition(cond)?;
                let b = self.make(yes, width, signed)?;
                let a = self.make(no, width, signed)?;
                self.b.mux(a, b, select)
            }
            ExprKind::Concat(parts) => {
                let mut bits = Vec::new();
                for part in parts.iter().rev() {
                    bits.extend(own(self, part)?);
                }
                fit(&bits, width, false)
            }
            ExprKind::Repeat(count, parts) => {
                let count = self.integer(count)?.max(0);
                let mut one = Vec::new();
                for part in parts.iter().rev() {
                    one.extend(own(self, part)?);
                }
                let mut bits = Vec::new();
                for _ in 0..count {
                    bits.extend(one.iter().copied());
                }
                fit(&bits, width, false)
            }
            ExprKind::System(name, args) => {
                let first = args
                    .as_ref()
                    .and_then(|args| args.first())
                    .and_then(|arg| arg.as_ref());
                match (name.as_str(), first) {
                    ("$signed" | "$unsigned", Some(inner)) => {
                        let bits = own(self, inner)?;
                        fit(&bits, width, signed)
                    }
                    ("$clog2", Some(inner)) => {
                        let value = self.integer(inner)?;
                        let mut log = 0u64;
                        while (1i64 << log) < value {
                            log += 1;
                        }
                        fit(&constant(&Value::from_u64(32, log)), width, signed)
                    }
                    ("$bits", Some(inner)) => {
                        let bits = self.shape(inner)?.0;
                        fit(
                            &constant(&Value::from_u64(32, u64::from(bits))),
                            width,
                            signed,
                        )
                    }
                    _ => return self.fail(span, format!("`{name}` is not taken in a design")),
                }
            }
            ExprKind::Call(target, args) => {
                let ExprKind::Name(name) = &target.kind else {
                    return self.fail(span, "a function is called by its name");
                };
                let Some(Entry::Function(sub)) = self.lookup(name) else {
                    return self.fail(span, format!("there is no function `{name}`"));
                };
                let value = self.call(&sub, args, span)?;
                fit(&value, width, signed)
            }
            _ => return self.fail(span, "this is not taken in a design"),
        })
    }

    fn binary(
        &mut self,
        left: &Expr,
        op: &str,
        right: &Expr,
        width: u32,
        signed: bool,
    ) -> Made<Sig> {
        let kind = match op {
            "+" => "$add",
            "-" => "$sub",
            "*" => "$mul",
            "/" => "$div",
            "%" => "$mod",
            "&" => "$and",
            "|" => "$or",
            "^" => "$xor",
            "~^" | "^~" => "$xnor",
            "**" => "$pow",
            "<<" | "<<<" => "$shl",
            ">>" => "$shr",
            ">>>" => {
                if signed {
                    "$sshr"
                } else {
                    "$shr"
                }
            }
            "==" => "$eq",
            "!=" => "$ne",
            "===" => "$eqx",
            "!==" => "$nex",
            "<" => "$lt",
            "<=" => "$le",
            ">" => "$gt",
            ">=" => "$ge",
            "&&" => "$logic_and",
            "||" => "$logic_or",
            other => return self.fail(left.span.to(right.span), format!("`{other}` is not taken")),
        };
        match op {
            "**" | "<<" | "<<<" | ">>" | ">>>" => {
                let a = self.make(left, width, signed)?;
                let (rw, rs) = self.shape(right)?;
                let b = self.make(right, rw, rs)?;
                if op == "**" {
                    // As Yosys makes them: a power of two raised, a shift;
                    // raised to a small constant, multiplications.
                    if let Some(exponent) = value_of(&b)
                        .and_then(|value| ops::to_i64(&value, rs))
                        .filter(|n| (0..=16).contains(n))
                    {
                        let mut product = constant(&Value::from_u64(width, 1));
                        for _ in 0..exponent {
                            product =
                                self.b
                                    .binary("$mul", product, a.clone(), (signed, signed), width);
                        }
                        return Ok(product);
                    }
                    if let Some(base) = value_of(&a)
                        .and_then(|value| value.to_u64())
                        .filter(|base| base.is_power_of_two() && *base > 1)
                    {
                        let step = base.trailing_zeros();
                        let one = constant(&Value::from_u64(width, 1));
                        let amount = if step == 1 {
                            b.clone()
                        } else {
                            let bits = rw + 6;
                            let b = fit(&b, bits, false);
                            self.b.binary(
                                "$mul",
                                b,
                                constant(&Value::from_u64(bits, u64::from(step))),
                                (false, false),
                                bits,
                            )
                        };
                        if !rs {
                            return Ok(self.b.binary("$shl", one, amount, (false, false), width));
                        }
                    }
                }
                let b_signed = op == "**" && rs;
                Ok(self.b.binary(kind, a, b, (signed, b_signed), width))
            }
            "==" | "!=" | "===" | "!==" | "<" | "<=" | ">" | ">=" => {
                let (lw, ls) = self.shape(left)?;
                let (rw, rs) = self.shape(right)?;
                let (wide, both) = (lw.max(rw), ls && rs);
                let a = self.make(left, wide, both)?;
                let b = self.make(right, wide, both)?;
                let bit = self.b.binary(kind, a, b, (both, both), 1);
                Ok(fit(&bit, width, false))
            }
            "&&" | "||" => {
                let (lw, ls) = self.shape(left)?;
                let (rw, rs) = self.shape(right)?;
                let a = self.make(left, lw, ls)?;
                let b = self.make(right, rw, rs)?;
                let bit = self.b.binary(kind, a, b, (false, false), 1);
                Ok(fit(&bit, width, false))
            }
            _ => {
                let a = self.make(left, width, signed)?;
                let b = self.make(right, width, signed)?;
                Ok(self.b.binary(kind, a, b, (signed, signed), width))
            }
        }
    }

    /// `base[a:b]` and the like (`[i]` as `[i:i]`), of a signal or a
    /// constant; where it is is worked out by a cell if it is not known.
    fn select(
        &mut self,
        base: &Expr,
        op: &str,
        first: &Expr,
        second: &Expr,
        span: Span,
    ) -> Made<Sig> {
        let (bits, msb, lsb) = match &base.kind {
            ExprKind::Name(name) => match self.lookup(name) {
                Some(Entry::Signal(signal)) => (self.read(&signal), signal.msb, signal.lsb),
                Some(Entry::Const(value, _, msb, lsb)) => (constant(&value), msb, lsb),
                _ => return self.fail(base.span, format!("there is no `{name}` to select from")),
            },
            ExprKind::Member(..) => {
                return self.fail(base.span, "a name inside another module is not taken");
            }
            // Part of a word read from a memory: by the word's own range.
            ExprKind::Index(memory, index) if self.memory_of(memory).is_some() => {
                let memory = self.memory_of(memory).unwrap();
                let word = self.read_memory(memory, index)?;
                let (msb, lsb) = self.word_range(memory);
                (word, msb, lsb)
            }
            _ => {
                let (width, signed) = self.shape(base)?;
                (self.make(base, width, signed)?, i64::from(width) - 1, 0)
            }
        };
        let signal = Signal {
            bits: bits.clone(),
            msb,
            lsb,
            signed: false,
        };
        let index = op == ":" && std::ptr::eq(first, second);
        let width = if index {
            1
        } else if op == ":" {
            let (a, b) = (self.integer(first)?, self.integer(second)?);
            (a - b).unsigned_abs() as u32 + 1
        } else {
            self.integer(second)? as u32
        };
        // Where it starts, if that is known.
        let (fw, fs) = self.shape(first)?;
        let start = self.make(first, fw, fs)?;
        if let Some(value) = value_of(&start) {
            let Some(a) = ops::to_i64(&value, fs) else {
                return Ok(vec![BitRef::Const(Bit::X); width as usize]);
            };
            let b = if index {
                a
            } else if op == ":" {
                self.integer(second)?
            } else {
                i64::from(width)
            };
            let (low, width) = self.bounds(op, a, b, &signal);
            return Ok((0..i64::from(width))
                .map(|offset| {
                    let at = low + offset;
                    if at >= 0 && (at as usize) < bits.len() {
                        bits[at as usize]
                    } else {
                        BitRef::Const(Bit::X)
                    }
                })
                .collect());
        }
        if op == ":" && !index {
            return self.fail(span, "a part select's bounds are constants");
        }
        // Not known: the lowest place it takes, from the start, as a
        // signed number wide enough for any of it.
        let wide = fw.max(32) + 2;
        let start = fit(&start, wide, fs);
        let descending = msb >= lsb;
        let less = |value: i64| constant(&ops::from_i64(wide, value));
        let low = match (op, descending) {
            (":", true) | ("+:", true) => {
                self.b.binary("$sub", start, less(lsb), (true, true), wide)
            }
            ("-:", true) => self.b.binary(
                "$sub",
                start,
                less(lsb + i64::from(width) - 1),
                (true, true),
                wide,
            ),
            (":", false) | ("-:", false) => {
                self.b.binary("$sub", less(lsb), start, (true, true), wide)
            }
            _ => self.b.binary(
                "$sub",
                less(lsb - i64::from(width) + 1),
                start,
                (true, true),
                wide,
            ),
        };
        Ok(self.b.shiftx(bits, low, true, width))
    }

    // ---- constant functions ----

    /// A function called with constant arguments: run, its result.
    fn call(&mut self, sub: &Rc<ast::Subroutine>, args: &[Option<Expr>], span: Span) -> Made<Sig> {
        let mut given = Vec::new();
        for arg in args {
            match arg {
                Some(arg) => {
                    let (width, signed) = self.shape(arg)?;
                    given.push((self.make(arg, width, signed)?, signed));
                }
                None => return self.fail(span, "an argument is missing"),
            }
        }
        // Run on values not known: made into cells.
        let Some(values) = given
            .iter()
            .map(|(sig, signed)| value_of(sig).map(|value| (value, *signed)))
            .collect::<Option<Vec<_>>>()
        else {
            return self.inline(sub, given, span);
        };
        self.scopes.push(HashMap::new());
        self.functions.push(sub.name.clone());
        let result = self.run(sub, values, span).map(|value| constant(&value));
        self.functions.pop();
        self.scopes.pop();
        result
    }

    fn run(
        &mut self,
        sub: &Rc<ast::Subroutine>,
        values: Vec<(Value, bool)>,
        span: Span,
    ) -> Made<Value> {
        let (width, signed) = self.function_shape(sub, span)?;
        self.declare(
            &sub.name,
            Entry::Const(
                Value::filled(width, Bit::X),
                signed,
                i64::from(width) - 1,
                0,
            ),
        );
        let mut ports = Vec::new();
        if let Some(list) = &sub.ports {
            let mut ty = ast::DataType::default();
            for port in list {
                if port.dir.is_some() || port.ty.keyword.is_some() || !port.ty.packed.is_empty() {
                    ty = port.ty.clone();
                }
                let shape = self.shape_of(&ty, port.span)?;
                ports.push((port.name.clone(), shape));
            }
        }
        for decl in &sub.decls {
            let ItemKind::Decl(decl) = &decl.kind else {
                continue;
            };
            match &decl.kind {
                DeclKind::Port { ty, names, .. } => {
                    let shape = self.shape_of(ty, decl.span)?;
                    for one in names {
                        ports.push((one.name.clone(), shape));
                    }
                }
                DeclKind::Var { ty, names, .. } => {
                    let (width, signed, msb, lsb) = self.shape_of(ty, decl.span)?;
                    for one in names {
                        self.declare(
                            &one.name,
                            Entry::Const(Value::filled(width, Bit::X), signed, msb, lsb),
                        );
                    }
                }
                DeclKind::Param { names, .. } => {
                    for one in names {
                        let (value, signed) = self.constant(one.init.as_ref().unwrap())?;
                        let width = value.width();
                        self.declare(
                            &one.name,
                            Entry::Const(value, signed, i64::from(width) - 1, 0),
                        );
                    }
                }
                _ => {}
            }
        }
        if ports.len() != values.len() {
            return self.fail(
                span,
                format!(
                    "`{}` takes {} arguments, not {}",
                    sub.name,
                    ports.len(),
                    values.len()
                ),
            );
        }
        for ((name, (width, signed, msb, lsb)), (value, given_signed)) in
            ports.into_iter().zip(values)
        {
            self.declare(
                &name,
                Entry::Const(ops::resize(&value, width, given_signed), signed, msb, lsb),
            );
        }
        for stmt in &sub.body {
            if let Flow::Return = self.exec(stmt)? {
                break;
            }
        }
        match self.lookup(&sub.name) {
            Some(Entry::Const(value, ..)) => Ok(value),
            _ => self.fail(span, "a function with no result"),
        }
    }

    /// A statement of a constant function, run.
    fn exec(&mut self, stmt: &Stmt) -> Made<Flow> {
        self.steps += 1;
        if self.steps > 10_000_000 {
            return self.fail(stmt.span, "a constant function that does not end");
        }
        match &stmt.kind {
            StmtKind::Block { decls, stmts, .. } => {
                for decl in decls {
                    if let ItemKind::Decl(ast::Decl {
                        kind: DeclKind::Var { ty, names, .. },
                        span,
                    }) = &decl.kind
                    {
                        let (width, signed, msb, lsb) = self.shape_of(ty, *span)?;
                        for one in names {
                            self.declare(
                                &one.name,
                                Entry::Const(Value::filled(width, Bit::X), signed, msb, lsb),
                            );
                        }
                    }
                }
                for inner in stmts {
                    if let Flow::Return = self.exec(inner)? {
                        return Ok(Flow::Return);
                    }
                }
                Ok(Flow::Next)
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
                self.store(lhs, &value)?;
                Ok(Flow::Next)
            }
            StmtKind::Step { target, op, .. } => {
                let one = Expr::new(ExprKind::Number("1".into()), target.span);
                let value = Expr::new(
                    ExprKind::Binary(Box::new(target.clone()), op[..1].to_owned(), Box::new(one)),
                    target.span,
                );
                self.store(target, &value)?;
                Ok(Flow::Next)
            }
            StmtKind::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                let (value, _) = self.constant(cond)?;
                let taken = if ops::truth(&value) == Some(true) {
                    then.as_deref()
                } else {
                    otherwise.as_ref().and_then(|other| other.as_deref())
                };
                match taken {
                    Some(inner) => self.exec(inner),
                    None => Ok(Flow::Next),
                }
            }
            StmtKind::Case {
                keyword,
                expr,
                items,
                ..
            } => {
                let (subject, signed) = self.constant(expr)?;
                for item in items.iter().filter(|item| !item.exprs.is_empty()) {
                    for value in &item.exprs {
                        let (value, other) = self.constant(value)?;
                        let width = subject.width().max(value.width());
                        let both = signed && other;
                        let (a, b) = (
                            ops::resize(&subject, width, both),
                            ops::resize(&value, width, both),
                        );
                        let matched = match keyword.as_str() {
                            "case" => ops::same(&a, &b),
                            kind => a.bits().zip(b.bits()).all(|(x, y)| {
                                let wild =
                                    |bit: Bit| bit == Bit::Z || (kind == "casex" && bit == Bit::X);
                                wild(x) || wild(y) || x == y
                            }),
                        };
                        if matched {
                            return match &item.stmt {
                                Some(inner) => self.exec(inner),
                                None => Ok(Flow::Next),
                            };
                        }
                    }
                }
                match items
                    .iter()
                    .find(|item| item.exprs.is_empty())
                    .and_then(|item| item.stmt.as_ref())
                {
                    Some(inner) => self.exec(inner),
                    None => Ok(Flow::Next),
                }
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                for part in init {
                    self.exec(part)?;
                }
                loop {
                    if let Some(cond) = cond {
                        let (value, _) = self.constant(cond)?;
                        if ops::truth(&value) != Some(true) {
                            break;
                        }
                    }
                    if let Some(body) = body
                        && let Flow::Return = self.exec(body)?
                    {
                        return Ok(Flow::Return);
                    }
                    for part in step {
                        self.exec(part)?;
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::While { cond, body } => {
                loop {
                    let (value, _) = self.constant(cond)?;
                    if ops::truth(&value) != Some(true) {
                        break;
                    }
                    if let Some(body) = body
                        && let Flow::Return = self.exec(body)?
                    {
                        return Ok(Flow::Return);
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::Repeat { count, body } => {
                let count = self.integer(count)?;
                for _ in 0..count.max(0) {
                    if let Some(body) = body
                        && let Flow::Return = self.exec(body)?
                    {
                        return Ok(Flow::Return);
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    let Some(name) = self.functions.last().cloned() else {
                        return self.fail(value.span, "`return` outside a function");
                    };
                    let target = Expr::new(ExprKind::Name(name), value.span);
                    self.store(&target, value)?;
                }
                Ok(Flow::Return)
            }
            StmtKind::Decl(decl) => {
                if let DeclKind::Var { ty, names, .. } = &decl.kind {
                    let (width, signed, msb, lsb) = self.shape_of(ty, decl.span)?;
                    for one in names {
                        let start = match &one.init {
                            Some(init) => {
                                let (value, given) = self.constant(init)?;
                                ops::resize(&value, width, given)
                            }
                            None => Value::filled(width, Bit::X),
                        };
                        self.declare(&one.name, Entry::Const(start, signed, msb, lsb));
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::Empty | StmtKind::Directive(_) => Ok(Flow::Next),
            StmtKind::Call(ast::Expr {
                kind: ExprKind::System(..),
                ..
            }) => Ok(Flow::Next),
            _ => self.fail(stmt.span, "this is not taken in a constant function"),
        }
    }

    /// A constant function's variable given a value, whole or in part.
    fn store(&mut self, lhs: &Expr, value: &Expr) -> Made<()> {
        let (name, select) = match &lhs.kind {
            ExprKind::Name(name) => (name.clone(), None),
            ExprKind::Index(base, index) => match &base.kind {
                ExprKind::Name(name) => (name.clone(), Some((":", index.as_ref(), index.as_ref()))),
                _ => return self.fail(lhs.span, "this cannot be given a value"),
            },
            ExprKind::Range(base, op, first, second) => match &base.kind {
                ExprKind::Name(name) => (
                    name.clone(),
                    Some((op.as_str(), first.as_ref(), second.as_ref())),
                ),
                _ => return self.fail(lhs.span, "this cannot be given a value"),
            },
            _ => {
                return self.fail(
                    lhs.span,
                    "this cannot be given a value in a constant function",
                );
            }
        };
        let Some(Entry::Const(current, signed, msb, lsb)) = self.lookup(&name) else {
            return self.fail(
                lhs.span,
                format!("`{name}` is not a variable of the function"),
            );
        };
        let (low, width) = match select {
            None => (0, current.width()),
            Some((op, first, second)) => {
                let a = self.integer(first)?;
                let b = if std::ptr::eq(first, second) {
                    a
                } else {
                    self.integer(second)?
                };
                let signal = Signal {
                    bits: Vec::new(),
                    msb,
                    lsb,
                    signed,
                };
                self.bounds(op, a, b, &signal)
            }
        };
        let (own, given) = self.shape(value)?;
        let sig = self.make(value, own.max(width), given)?;
        let Some(new) = value_of(&fit(&sig, width, given)) else {
            return self.fail(value.span, "expected a constant");
        };
        let mut updated = current.clone();
        for offset in 0..width {
            let at = low + i64::from(offset);
            if at >= 0 && at < i64::from(updated.width()) {
                updated.set_bit(at as u32, new.bit(offset));
            }
        }
        self.set(&name, Entry::Const(updated, signed, msb, lsb));
        Ok(())
    }
}

fn direction(dir: &str) -> Dir {
    match dir {
        "output" => Dir::Out,
        "inout" => Dir::InOut,
        _ => Dir::In,
    }
}

fn unparen(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Paren(inner) => unparen(inner),
        _ => expr,
    }
}

/// Where index `at` of a range declared `[msb:lsb]` is, from bit 0.
fn place(at: i64, msb: i64, lsb: i64) -> i64 {
    if msb >= lsb { at - lsb } else { lsb - at }
}
