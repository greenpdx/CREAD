//! The syntax tree: what was written, as it was written. Keywords that
//! can be spelt more than one way, numbers, parentheses, labels and
//! directives are all kept, so a tree written out reads as the same
//! tokens it was read from.

use crate::lex::Span;

/// `(* name = value, ... *)`
#[derive(Clone, Debug, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub value: Option<Expr>,
}

pub type Attributes = Vec<Vec<Attribute>>;

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub attrs: Attributes,
    pub kind: ItemKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    Module(Module),
    /// A directive kept as written: `` `timescale 1ns/1ps ``.
    Directive(String),
    Decl(Decl),
    /// `assign #d a = b, c = d;`
    Assign {
        strength: Option<Vec<String>>,
        delay: Option<Delay>,
        assigns: Vec<(Expr, Expr)>,
    },
    Instance(Instance),
    Gate(Gate),
    /// `initial`, `always`, `always_ff`, `always_comb`, `always_latch`,
    /// `final`
    Process {
        keyword: String,
        stmt: Stmt,
    },
    Task(Subroutine),
    Function(Subroutine),
    /// `generate ... endgenerate`
    Generate(Vec<Item>),
    GenFor {
        genvar: bool,
        var: String,
        init: Expr,
        cond: Expr,
        step: Box<Stmt>,
        body: Box<GenBody>,
    },
    GenIf {
        cond: Expr,
        then: Box<GenBody>,
        otherwise: Option<Box<GenBody>>,
    },
    GenCase {
        /// `case`, `casez` or `casex`
        keyword: String,
        expr: Expr,
        items: Vec<(Vec<Expr>, GenBody)>,
    },
    /// A block in a generate region: `begin : name ... end`
    GenBlock(GenBlock),
    Defparam(Vec<(Expr, Expr)>),
    /// `specify ... endspecify`, its inside as written.
    Specify(String),
    Typedef {
        ty: DataType,
        name: String,
        dims: Vec<Dim>,
    },
    /// A system task as an item: `$error("...")` in a generate block,
    /// `$attribute(...)` as Icarus once took it.
    Call(Expr),
    /// `;` on its own.
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GenBody {
    Block(GenBlock),
    Item(Box<Item>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenBlock {
    pub label: Option<String>,
    /// `name : begin`, the SystemVerilog way.
    pub prefix: Option<String>,
    pub items: Vec<Item>,
    pub end_label: Option<String>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// `module` or `macromodule`
    pub keyword: String,
    pub name: String,
    /// `#( ... )`, if written.
    pub params: Option<Vec<Decl>>,
    pub ports: Ports,
    /// A comma after the last port, as Yosys takes.
    pub trailing_comma: bool,
    pub items: Vec<Item>,
    pub end_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ports {
    /// No parentheses.
    None,
    /// `(a, b, .c(d), {e, f})`, declared in the body: each in order,
    /// named or not, or nothing between commas.
    Old(Vec<Conn>),
    /// `(input clk, output reg [3:0] q)`
    Ansi(Vec<AnsiPort>),
    /// `(...)`: a black box's, as Yosys's cell libraries write it.
    Dots,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnsiPort {
    pub attrs: Attributes,
    /// `input`, `output`, `inout`; none if it is the last one's.
    pub dir: Option<String>,
    /// `wire`, `reg`, `var` and the like, if written.
    pub net: Option<String>,
    pub ty: DataType,
    pub name: String,
    pub dims: Vec<Dim>,
    pub default: Option<Expr>,
    pub span: Span,
}

/// A type as written: a keyword or a type's name, signedness, and the
/// packed ranges. Each part may be missing.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DataType {
    pub keyword: Option<String>,
    /// A `typedef enum` written in place.
    pub enumeration: Option<Box<Enum>>,
    pub signing: Option<String>,
    pub packed: Vec<Dim>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Enum {
    pub base: DataType,
    pub members: Vec<(String, Option<Dim>, Option<Expr>)>,
}

/// `[msb:lsb]`, or `[size]` in SystemVerilog.
#[derive(Clone, Debug, PartialEq)]
pub enum Dim {
    Range(Expr, Expr),
    Size(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decl {
    pub kind: DeclKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DeclKind {
    /// `input wire [3:0] a, b;` in a body (or a task's).
    Port {
        dir: String,
        net: Option<String>,
        ty: DataType,
        names: Vec<Declarator>,
    },
    /// `wire`, `tri`, `supply0` and the other nets.
    Net {
        keyword: String,
        strength: Option<Vec<String>>,
        /// `vectored` or `scalared`
        spread: Option<String>,
        ty: DataType,
        delay: Option<Delay>,
        names: Vec<Declarator>,
    },
    /// `reg`, `integer`, `logic` and the like, or `var`.
    Var {
        var: bool,
        ty: DataType,
        names: Vec<Declarator>,
    },
    /// `parameter`, `localparam`, `specparam`; in a module's `#( )` a
    /// parameter after the first may have no keyword.
    Param {
        keyword: Option<String>,
        ty: DataType,
        names: Vec<Declarator>,
    },
    Genvar(Vec<String>),
    Event(Vec<Declarator>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declarator {
    pub name: String,
    pub dims: Vec<Dim>,
    pub init: Option<Expr>,
}

/// `#5`, `#(1, 2)`, `#(1:2:3)`
#[derive(Clone, Debug, PartialEq)]
pub struct Delay {
    pub values: Vec<Expr>,
    pub parens: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub module: String,
    pub params: Option<Vec<Conn>>,
    pub items: Vec<InstanceItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstanceItem {
    pub name: String,
    pub dims: Vec<Dim>,
    pub conns: Vec<Conn>,
    pub span: Span,
}

/// A connection: `.name(expr)`, `.name()`, `.name` (SystemVerilog),
/// `expr` in order, nothing between commas, or `.*`.
#[derive(Clone, Debug, PartialEq)]
pub struct Conn {
    pub attrs: Attributes,
    pub name: Option<String>,
    pub expr: Option<Expr>,
    /// `.name` written without parentheses.
    pub bare: bool,
    pub star: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub keyword: String,
    pub strength: Option<Vec<String>>,
    pub delay: Option<Delay>,
    pub items: Vec<GateItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GateItem {
    pub name: Option<String>,
    pub dims: Vec<Dim>,
    pub terms: Vec<Expr>,
}

/// A task or a function.
#[derive(Clone, Debug, PartialEq)]
pub struct Subroutine {
    /// `automatic` or `static`, if written.
    pub lifetime: Option<String>,
    /// A function's type; a task has none.
    pub ty: DataType,
    pub name: String,
    /// Ports in parentheses after the name, if written so.
    pub ports: Option<Vec<AnsiPort>>,
    /// Declarations before the statements: ports the old way, and
    /// variables.
    pub decls: Vec<Item>,
    pub body: Vec<Stmt>,
    pub end_label: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub attrs: Attributes,
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    /// `begin` / `fork`, its label, declarations and statements, and the
    /// word that ends it (`end`, `join`, `join_any`, `join_none`).
    Block {
        keyword: String,
        label: Option<String>,
        prefix: Option<String>,
        decls: Vec<Item>,
        stmts: Vec<Stmt>,
        end: String,
        end_label: Option<String>,
    },
    /// `a = b`, `a <= #2 b`, `a += b`
    Assign {
        lhs: Expr,
        op: String,
        timing: Option<Timing>,
        rhs: Expr,
    },
    /// `i++`, `--i`
    Step {
        target: Expr,
        op: String,
        prefix: bool,
    },
    If {
        check: Option<String>,
        cond: Expr,
        then: Option<Box<Stmt>>,
        otherwise: Option<Option<Box<Stmt>>>,
    },
    Case {
        check: Option<String>,
        keyword: String,
        expr: Expr,
        items: Vec<CaseItem>,
    },
    For {
        init: Vec<Stmt>,
        cond: Option<Expr>,
        step: Vec<Stmt>,
        body: Option<Box<Stmt>>,
    },
    While {
        cond: Expr,
        body: Option<Box<Stmt>>,
    },
    DoWhile {
        body: Option<Box<Stmt>>,
        cond: Expr,
    },
    Repeat {
        count: Expr,
        body: Option<Box<Stmt>>,
    },
    Forever(Option<Box<Stmt>>),
    /// `#5 stmt`, `@(posedge clk) stmt`, either with `;` alone.
    Timed {
        timing: Timing,
        stmt: Option<Box<Stmt>>,
    },
    Wait {
        cond: Expr,
        stmt: Option<Box<Stmt>>,
    },
    /// A task called: `show("x");`, `$display(a);`, `$finish;`: a
    /// name, a call or a system task.
    Call(Expr),
    Disable(Expr),
    /// `-> e`
    Trigger(Expr),
    /// `assign`, `deassign`, `force`, `release` in a procedure.
    Procedural {
        keyword: String,
        lhs: Expr,
        rhs: Option<Expr>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    /// A declaration among statements (SystemVerilog `int i = 0;` in a
    /// `for`, or in a block after statements).
    Decl(Decl),
    Directive(String),
    Empty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CaseItem {
    /// Empty for `default`.
    pub exprs: Vec<Expr>,
    /// `default:` rather than `default`.
    pub colon: bool,
    pub stmt: Option<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Timing {
    Delay(Delay),
    Event(Event),
    /// `repeat (n) @(e)` before a right-hand side.
    Repeat(Expr, Event),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// `@*` or `@(*)`
    Star { parens: bool },
    /// `@name`
    Name(Expr),
    /// `@(posedge a or b, c)`: each with its edge and the word before it.
    List(Vec<EventItem>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventItem {
    /// `or` or `,` before it; none for the first.
    pub before: Option<String>,
    pub edge: Option<String>,
    pub expr: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// As written, spaces out: `8'hff`, `12`, `'0`.
    Number(String),
    Real(String),
    /// With its quotes, as written.
    Str(String),
    /// A name, escaped or not.
    Name(String),
    /// `$time`, `$random(seed)`: arguments in parentheses, if written.
    System(String, Option<Vec<Option<Expr>>>),
    /// `f(a, b)`
    Call(Box<Expr>, Vec<Option<Expr>>),
    /// `a.b`
    Member(Box<Expr>, String),
    /// `a[i]`
    Index(Box<Expr>, Box<Expr>),
    /// `a[m:l]`, `a[b+:w]`, `a[b-:w]`: the operator between.
    Range(Box<Expr>, String, Box<Expr>, Box<Expr>),
    Unary(String, Box<Expr>),
    Binary(Box<Expr>, String, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `{a, b}`
    Concat(Vec<Expr>),
    /// `{n{a, b}}`
    Repeat(Box<Expr>, Vec<Expr>),
    /// `(e)`, kept.
    Paren(Box<Expr>),
    /// `a:b:c`
    MinTypMax(Box<Expr>, Box<Expr>, Box<Expr>),
    /// `T'(e)`: the type as an expression, or `signed`.
    Cast(Box<Expr>, Box<Expr>),
    /// `'{a, default: b}`
    Pattern(Vec<(Option<Expr>, Expr)>),
    /// A type keyword used as an expression, in a cast: `signed'(x)`.
    Keyword(String),
    /// `(* name *) e`: attributes on an operand, as on an operator.
    Attributed(Attributes, Box<Expr>),
    /// `(n)'b0`: a based number sized by an expression, as Yosys takes.
    Sized(Box<Expr>, String),
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Expr { kind, span }
    }
}
