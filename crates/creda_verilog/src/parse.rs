//! The parser: tokens to the syntax tree. On an error it says where,
//! skips to the end of what it was reading, and goes on.

use crate::Problem;
use crate::ast::*;
use crate::lex::{Kind, Span, Token};

/// The end of something read wrongly.
struct Fail;

type Parsed<T> = Result<T, Fail>;

pub struct Parser<'a> {
    tokens: &'a [Token],
    texts: &'a [String],
    at: usize,
    problems: Vec<Problem>,
}

const STRENGTHS: &[&str] = &[
    "supply0", "strong0", "pull0", "weak0", "highz0", "supply1", "strong1", "pull1", "weak1",
    "highz1", "small", "medium", "large",
];

const NETS: &[&str] = &[
    "wire", "tri", "tri0", "tri1", "wand", "wor", "triand", "trior", "trireg", "supply0",
    "supply1", "uwire",
];

/// Types written as a keyword.
const TYPES: &[&str] = &[
    "reg",
    "logic",
    "bit",
    "byte",
    "shortint",
    "int",
    "longint",
    "integer",
    "time",
    "real",
    "realtime",
    "shortreal",
    "string",
];

const GATES: &[&str] = &[
    "and", "nand", "or", "nor", "xor", "xnor", "buf", "not", "bufif0", "bufif1", "notif0",
    "notif1", "pullup", "pulldown", "nmos", "pmos", "rnmos", "rpmos", "cmos", "rcmos", "tran",
    "rtran", "tranif0", "tranif1", "rtranif0", "rtranif1",
];

/// SystemVerilog said not to be taken, and the word that ends each.
const NOT_TAKEN: &[(&str, &str)] = &[
    ("class", "endclass"),
    ("interface", "endinterface"),
    ("package", "endpackage"),
    ("program", "endprogram"),
    ("property", "endproperty"),
    ("sequence", "endsequence"),
    ("covergroup", "endgroup"),
    ("clocking", "endclocking"),
    ("primitive", "endprimitive"),
    ("config", "endconfig"),
];

const ASSIGN_OPS: &[&str] = &[
    "=", "<=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "<<<=", ">>>=",
];

/// How tightly a binary operator binds: more, tighter.
pub fn binding(op: &str) -> Option<u8> {
    Some(match op {
        "||" => 2,
        "&&" => 3,
        "|" => 4,
        "^" | "~^" | "^~" => 5,
        "&" => 6,
        "==" | "!=" | "===" | "!==" | "==?" | "!=?" => 7,
        "<" | "<=" | ">" | ">=" => 8,
        "<<" | ">>" | "<<<" | ">>>" => 9,
        "+" | "-" => 10,
        "*" | "/" | "%" => 11,
        "**" => 12,
        _ => return None,
    })
}

const UNARY: &[&str] = &["+", "-", "!", "~", "&", "~&", "|", "~|", "^", "~^", "^~"];

impl<'a> Parser<'a> {
    pub fn new(tokens: &'a [Token], texts: &'a [String]) -> Self {
        Parser {
            tokens,
            texts,
            at: 0,
            problems: Vec::new(),
        }
    }

    pub fn problems(self) -> Vec<Problem> {
        self.problems
    }

    // ---- tokens ----

    fn peek(&self) -> &'a Token {
        &self.tokens[self.at.min(self.tokens.len() - 1)]
    }

    fn ahead(&self, n: usize) -> &'a Token {
        &self.tokens[(self.at + n).min(self.tokens.len() - 1)]
    }

    fn is(&self, text: &str) -> bool {
        self.peek().is(text)
    }

    fn at_end(&self) -> bool {
        self.peek().kind == Kind::End
    }

    fn next(&mut self) -> &'a Token {
        let token = self.peek();
        if self.at < self.tokens.len() - 1 {
            self.at += 1;
        }
        token
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.is(text) {
            self.next();
            true
        } else {
            false
        }
    }

    /// The span of the last token taken.
    fn last(&self) -> Span {
        self.tokens[self.at.saturating_sub(1)].span
    }

    fn from(&self, start: Span) -> Span {
        start.to(self.last())
    }

    fn fail<T>(&mut self, message: String) -> Parsed<T> {
        let span = self.peek().span;
        self.problems.push(Problem { span, message });
        Err(Fail)
    }

    fn said(&self) -> String {
        let token = self.peek();
        match token.kind {
            Kind::End => "the end of the file".into(),
            _ => format!("`{}`", token.text),
        }
    }

    fn expect(&mut self, text: &str) -> Parsed<()> {
        if self.eat(text) {
            Ok(())
        } else {
            let said = self.said();
            self.fail(format!("expected `{text}`, not {said}"))
        }
    }

    fn name(&mut self) -> Parsed<String> {
        if self.is_name() {
            return Ok(self.next().text.clone());
        }
        let said = self.said();
        self.fail(format!("expected a name, not {said}"))
    }

    /// A name: plain or escaped, a SystemVerilog keyword older Verilog
    /// may use as one, or a `$` name as Yosys's libraries have.
    fn is_name(&self) -> bool {
        Self::names(self.peek())
    }

    fn names(token: &Token) -> bool {
        match token.kind {
            Kind::Ident | Kind::Escaped | Kind::System => true,
            Kind::Keyword => {
                crate::lex::is_newer_keyword(&token.text)
                    && !matches!(
                        token.text.as_str(),
                        "always_comb"
                            | "always_ff"
                            | "always_latch"
                            | "typedef"
                            | "enum"
                            | "unique"
                            | "unique0"
                            | "priority"
                            | "return"
                            | "break"
                            | "continue"
                            | "final"
                            | "var"
                            | "assert"
                            | "assume"
                            | "cover"
                            | "import"
                            | "export"
                    )
            }
            _ => false,
        }
    }

    fn label(&mut self) -> Parsed<Option<String>> {
        if self.eat(":") {
            Ok(Some(self.name()?))
        } else {
            Ok(None)
        }
    }

    /// Past the rest of what was being read: to a `;` (taken), or to a
    /// word that ends or starts something larger (left).
    fn recover(&mut self) {
        let mut depth = 0usize;
        loop {
            let token = self.peek();
            if token.kind == Kind::End {
                return;
            }
            if token.kind == Kind::Keyword {
                match token.text.as_str() {
                    "begin" | "fork" | "case" | "casez" | "casex" => depth += 1,
                    "end" | "join" | "join_any" | "join_none" | "endcase" if depth > 0 => {
                        depth -= 1;
                    }
                    "end" | "join" | "join_any" | "join_none" | "endcase" | "endmodule"
                    | "endgenerate" | "endtask" | "endfunction" | "module" | "endspecify"
                    | "macromodule" => return,
                    // The start of the next item.
                    "always" | "always_comb" | "always_ff" | "always_latch" | "initial"
                    | "final" | "assign" | "function" | "task" | "generate" | "genvar"
                    | "localparam" | "parameter" | "input" | "output" | "inout" | "wire"
                    | "reg"
                        if depth == 0 && self.started_line() =>
                    {
                        return;
                    }
                    _ => {}
                }
            }
            self.next();
            if token.is(";") && depth == 0 {
                return;
            }
        }
    }

    /// Whether the next token is the first on its line.
    fn started_line(&self) -> bool {
        let token = self.peek();
        if token.expanded || self.at == 0 {
            return false;
        }
        let before = &self.tokens[self.at - 1];
        if before.span.file != token.span.file {
            return true;
        }
        let text = &self.texts[token.span.file as usize];
        let (end, start) = (before.span.end as usize, token.span.start as usize);
        end <= start && start <= text.len() && text[end..start].contains('\n')
    }

    // ---- the source ----

    pub fn source(&mut self) -> Source {
        let mut items = Vec::new();
        while !self.at_end() {
            let before = self.at;
            match self.item() {
                Ok(item) => items.push(item),
                Err(Fail) => self.recover(),
            }
            if self.at == before {
                self.next();
            }
        }
        Source { items }
    }

    fn attributes(&mut self) -> Parsed<Attributes> {
        let mut all = Vec::new();
        while self.eat("(*") {
            let mut one = Vec::new();
            loop {
                let name = self.name().or_else(|_| {
                    if self.peek().kind == Kind::Keyword {
                        Ok(self.next().text.clone())
                    } else {
                        Err(Fail)
                    }
                })?;
                let value = if self.eat("=") {
                    Some(self.expr()?)
                } else {
                    None
                };
                one.push(Attribute { name, value });
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("*)")?;
            all.push(one);
        }
        Ok(all)
    }

    fn directive_text(token: &Token) -> String {
        if token.rest.is_empty() {
            token.text.clone()
        } else {
            // A `define over lines: each line but the last ends with `\`.
            format!("{} {}", token.text, token.rest.replace('\n', "\\\n"))
        }
    }

    /// An item of a module, or of the source outside one.
    fn item(&mut self) -> Parsed<Item> {
        let start = self.peek().span;
        let attrs = self.attributes()?;
        let kind = self.item_kind()?;
        Ok(Item {
            attrs,
            kind,
            span: self.from(start),
        })
    }

    fn item_kind(&mut self) -> Parsed<ItemKind> {
        let token = self.peek();
        if token.kind == Kind::Directive {
            self.next();
            return Ok(ItemKind::Directive(Self::directive_text(token)));
        }
        if self.eat(";") {
            return Ok(ItemKind::Empty);
        }
        if token.kind == Kind::Keyword {
            let word = token.text.as_str();
            if let Some((_, end)) = NOT_TAKEN.iter().find(|(start, _)| *start == word) {
                let said = format!("`{word}` is not taken");
                let span = token.span;
                self.problems.push(Problem {
                    span,
                    message: said,
                });
                while !self.at_end() && !self.is(end) {
                    self.next();
                }
                self.next();
                return Err(Fail);
            }
            if matches!(word, "assert" | "assume" | "cover" | "import" | "export") {
                let said = format!("`{word}` is not taken");
                let span = token.span;
                self.problems.push(Problem {
                    span,
                    message: said,
                });
                return Err(Fail);
            }
            match word {
                "module" | "macromodule" => return self.module(),
                "input" | "output" | "inout" | "ref" => {
                    return Ok(ItemKind::Decl(self.port_decl()?));
                }
                "parameter" | "localparam" | "specparam" => {
                    let decl = self.param_decl(true)?;
                    self.expect(";")?;
                    return Ok(ItemKind::Decl(decl));
                }
                "genvar" => {
                    let start = self.next().span;
                    let mut names = vec![self.name()?];
                    while self.eat(",") {
                        names.push(self.name()?);
                    }
                    self.expect(";")?;
                    return Ok(ItemKind::Decl(Decl {
                        kind: DeclKind::Genvar(names),
                        span: self.from(start),
                    }));
                }
                "event" => {
                    let start = self.next().span;
                    let names = self.declarators()?;
                    self.expect(";")?;
                    return Ok(ItemKind::Decl(Decl {
                        kind: DeclKind::Event(names),
                        span: self.from(start),
                    }));
                }
                "assign" => return self.assign(),
                "initial" | "always" | "always_comb" | "always_ff" | "always_latch" | "final" => {
                    let keyword = self.next().text.clone();
                    let stmt = self.stmt()?;
                    return Ok(ItemKind::Process { keyword, stmt });
                }
                "task" => return Ok(ItemKind::Task(self.subroutine(false)?)),
                "function" => return Ok(ItemKind::Function(self.subroutine(true)?)),
                "generate" => {
                    self.next();
                    let mut items = Vec::new();
                    while !self.is("endgenerate") && !self.at_end() {
                        let before = self.at;
                        match self.item() {
                            Ok(item) => items.push(item),
                            Err(Fail) => self.recover(),
                        }
                        if self.at == before {
                            self.next();
                        }
                    }
                    self.expect("endgenerate")?;
                    return Ok(ItemKind::Generate(items));
                }
                "for" => return self.gen_for(),
                "if" => return self.gen_if(),
                "case" | "casez" | "casex" => return self.gen_case(),
                "begin" => return Ok(ItemKind::GenBlock(self.gen_block(None)?)),
                "defparam" => {
                    self.next();
                    let mut assigns = Vec::new();
                    loop {
                        let lhs = self.lvalue()?;
                        self.expect("=")?;
                        assigns.push((lhs, self.expr()?));
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect(";")?;
                    return Ok(ItemKind::Defparam(assigns));
                }
                "specify" => {
                    let open = self.next().span;
                    while !self.is("endspecify") && !self.at_end() {
                        self.next();
                    }
                    let close = self.peek().span;
                    self.expect("endspecify")?;
                    let text = if open.file == close.file {
                        self.texts[open.file as usize][open.end as usize..close.start as usize]
                            .to_owned()
                    } else {
                        String::new()
                    };
                    return Ok(ItemKind::Specify(text));
                }
                "typedef" => return self.typedef(),
                "var" => return Ok(ItemKind::Decl(self.var_decl()?)),
                _ => {}
            }
            if NETS.contains(&word) {
                return Ok(ItemKind::Decl(self.net_decl()?));
            }
            if TYPES.contains(&word) || matches!(word, "signed" | "unsigned" | "enum") {
                return Ok(ItemKind::Decl(self.var_decl()?));
            }
            if GATES.contains(&word) {
                return self.gate();
            }
            let said = self.said();
            return self.fail(format!("{said} cannot start an item here"));
        }
        if token.kind == Kind::System {
            let second = self.ahead(1);
            if !(second.is("#") || Self::names(second)) {
                let call = self.postfix()?;
                self.expect(";")?;
                return Ok(ItemKind::Call(call));
            }
        }
        if Self::names(token) {
            // `T x;` with `T` a type's name, or an instance.
            let second = self.ahead(1);
            let instance = second.is("#")
                || (Self::names(second)
                    && (self.ahead(2).is("(")
                        || self.ahead(2).is(".") && Self::names(self.ahead(3))
                        || self.ahead(2).is("[") && self.instance_after_dims()));
            if instance {
                return self.instance();
            }
            if Self::names(second) || second.is("[") {
                return Ok(ItemKind::Decl(self.var_decl()?));
            }
        }
        let said = self.said();
        self.fail(format!("{said} cannot start an item here"))
    }

    /// After `name name`, whether the `[` that follows is an array of
    /// instances (its brackets then `(`) and not a declaration.
    fn instance_after_dims(&self) -> bool {
        let mut at = self.at + 2;
        let mut depth = 0;
        while at < self.tokens.len() {
            let token = &self.tokens[at];
            if token.is("[") {
                depth += 1;
            } else if token.is("]") {
                depth -= 1;
                if depth == 0 {
                    return self
                        .tokens
                        .get(at + 1)
                        .is_some_and(|next| next.is("(") || next.is("["));
                }
            } else if token.kind == Kind::End {
                return false;
            }
            at += 1;
        }
        false
    }

    fn module(&mut self) -> Parsed<ItemKind> {
        let keyword = self.next().text.clone();
        let name = self.name()?;
        let params = if self.is("#") {
            self.next();
            self.expect("(")?;
            let mut decls = Vec::new();
            if !self.is(")") {
                loop {
                    decls.push(self.param_decl(false)?);
                    if !self.eat(",") {
                        break;
                    }
                }
            }
            self.expect(")")?;
            Some(decls)
        } else {
            None
        };
        let mut trailing_comma = false;
        let dots = self.is("(")
            && self.ahead(1).is(".")
            && self.ahead(2).is(".")
            && self.ahead(3).is(".")
            && self.ahead(4).is(")");
        let ports = if dots {
            for _ in 0..5 {
                self.next();
            }
            Ports::Dots
        } else if self.eat("(") {
            let ansi = self.is("(*")
                || self.peek().kind == Kind::Keyword
                    && matches!(
                        self.peek().text.as_str(),
                        "input" | "output" | "inout" | "ref"
                    );
            if ansi {
                let (ports, trailing) = self.ansi_ports()?;
                trailing_comma = trailing;
                self.expect(")")?;
                Ports::Ansi(ports)
            } else {
                let mut conns = Vec::new();
                if !self.is(")") {
                    loop {
                        if self.is(",") || self.is(")") {
                            conns.push(Conn {
                                attrs: Vec::new(),
                                name: None,
                                expr: None,
                                bare: false,
                                star: false,
                            });
                        } else {
                            conns.push(self.conn()?);
                        }
                        if !self.eat(",") {
                            break;
                        }
                    }
                }
                self.expect(")")?;
                Ports::Old(conns)
            }
        } else {
            Ports::None
        };
        self.expect(";")?;
        let mut items = Vec::new();
        while !self.is("endmodule") && !self.at_end() {
            let before = self.at;
            match self.item() {
                Ok(item) => items.push(item),
                Err(Fail) => self.recover(),
            }
            if self.is("module") || self.is("macromodule") {
                let said = format!("`{name}` has no `endmodule` before the next module");
                let span = self.peek().span;
                self.problems.push(Problem {
                    span,
                    message: said,
                });
                break;
            }
            if self.at == before {
                self.next();
            }
        }
        self.expect("endmodule")?;
        let end_label = self.label()?;
        Ok(ItemKind::Module(Module {
            keyword,
            name,
            params,
            ports,
            trailing_comma,
            items,
            end_label,
        }))
    }

    /// A type: a keyword or a type's name, signedness, packed ranges.
    fn data_type(&mut self, named: bool) -> Parsed<DataType> {
        let mut ty = DataType::default();
        let token = self.peek();
        if token.kind == Kind::Keyword && TYPES.contains(&token.text.as_str()) {
            ty.keyword = Some(self.next().text.clone());
        } else if token.is("enum") {
            ty.enumeration = Some(Box::new(self.enumeration()?));
        } else if named && self.is_name() && (Self::names(self.ahead(1)) || self.ahead(1).is("[")) {
            ty.keyword = Some(self.next().text.clone());
        }
        if self.is("signed") || self.is("unsigned") {
            ty.signing = Some(self.next().text.clone());
        }
        ty.packed = self.dims()?;
        Ok(ty)
    }

    fn enumeration(&mut self) -> Parsed<Enum> {
        self.expect("enum")?;
        let base = if self.is("{") {
            DataType::default()
        } else {
            self.data_type(true)?
        };
        self.expect("{")?;
        let mut members = Vec::new();
        loop {
            let name = self.name()?;
            let dim = if self.is("[") {
                self.dims()?.into_iter().next()
            } else {
                None
            };
            let value = if self.eat("=") {
                Some(self.expr()?)
            } else {
                None
            };
            members.push((name, dim, value));
            if !self.eat(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(Enum { base, members })
    }

    fn dims(&mut self) -> Parsed<Vec<Dim>> {
        let mut dims = Vec::new();
        while self.eat("[") {
            let first = self.expr()?;
            if self.eat(":") {
                let second = self.expr()?;
                dims.push(Dim::Range(first, second));
            } else {
                dims.push(Dim::Size(first));
            }
            self.expect("]")?;
        }
        Ok(dims)
    }

    fn declarators(&mut self) -> Parsed<Vec<Declarator>> {
        let mut names = Vec::new();
        loop {
            let name = self.name()?;
            let dims = self.dims()?;
            let init = if self.eat("=") {
                Some(self.expr()?)
            } else {
                None
            };
            names.push(Declarator { name, dims, init });
            if !self.eat(",") {
                break;
            }
        }
        Ok(names)
    }

    /// Ports in parentheses, and whether a comma came after the last.
    fn ansi_ports(&mut self) -> Parsed<(Vec<AnsiPort>, bool)> {
        let mut ports = Vec::new();
        if self.is(")") {
            return Ok((ports, false));
        }
        loop {
            ports.push(self.ansi_port()?);
            if !self.eat(",") {
                break;
            }
            if self.is(")") {
                return Ok((ports, true));
            }
        }
        Ok((ports, false))
    }

    fn ansi_port(&mut self) -> Parsed<AnsiPort> {
        let start = self.peek().span;
        let attrs = self.attributes()?;
        let dir = if self.peek().kind == Kind::Keyword
            && matches!(
                self.peek().text.as_str(),
                "input" | "output" | "inout" | "ref"
            ) {
            Some(self.next().text.clone())
        } else {
            None
        };
        let net = if self.peek().kind == Kind::Keyword
            && (NETS.contains(&self.peek().text.as_str()) || self.is("var"))
        {
            Some(self.next().text.clone())
        } else {
            None
        };
        let ty = self.data_type(true)?;
        let name = self.name()?;
        let dims = self.dims()?;
        let default = if self.eat("=") {
            Some(self.expr()?)
        } else {
            None
        };
        Ok(AnsiPort {
            attrs,
            dir,
            net,
            ty,
            name,
            dims,
            default,
            span: self.from(start),
        })
    }

    fn port_decl(&mut self) -> Parsed<Decl> {
        let start = self.peek().span;
        let dir = self.next().text.clone();
        let net = if self.peek().kind == Kind::Keyword
            && (NETS.contains(&self.peek().text.as_str()) || self.is("var"))
        {
            Some(self.next().text.clone())
        } else {
            None
        };
        let ty = self.data_type(true)?;
        let names = self.declarators()?;
        self.expect(";")?;
        Ok(Decl {
            kind: DeclKind::Port {
                dir,
                net,
                ty,
                names,
            },
            span: self.from(start),
        })
    }

    /// `parameter [type] a = 1, b = 2`; in a module's `#( )` (`list`
    /// false) one name at a time, the keyword maybe left out.
    fn param_decl(&mut self, list: bool) -> Parsed<Decl> {
        let start = self.peek().span;
        let keyword = if self.is("parameter") || self.is("localparam") || self.is("specparam") {
            Some(self.next().text.clone())
        } else {
            None
        };
        if self.is("type") || (self.peek().kind == Kind::Ident && self.peek().text == "type") {
            return self.fail("type parameters are not taken".into());
        }
        let ty = self.data_type(true)?;
        let mut names = Vec::new();
        loop {
            let name = self.name()?;
            let dims = self.dims()?;
            self.expect("=")?;
            let init = Some(self.expr()?);
            names.push(Declarator { name, dims, init });
            // In a module's `#( )`, a comma may start another with its
            // own keyword or type: one declaration each.
            if !list || !self.is(",") {
                break;
            }
            self.next();
        }
        Ok(Decl {
            kind: DeclKind::Param { keyword, ty, names },
            span: self.from(start),
        })
    }

    fn strength(&mut self) -> Parsed<Option<Vec<String>>> {
        if !(self.is("(")
            && self.ahead(1).kind == Kind::Keyword
            && STRENGTHS.contains(&self.ahead(1).text.as_str()))
        {
            return Ok(None);
        }
        self.next();
        let mut words = vec![self.next().text.clone()];
        while self.eat(",") {
            words.push(self.next().text.clone());
        }
        self.expect(")")?;
        Ok(Some(words))
    }

    fn delay(&mut self) -> Parsed<Delay> {
        self.expect("#")?;
        if self.eat("(") {
            let mut values = Vec::new();
            loop {
                values.push(self.mintypmax()?);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
            return Ok(Delay {
                values,
                parens: true,
            });
        }
        let token = self.peek();
        let span = token.span;
        let kind = match token.kind {
            Kind::Number => ExprKind::Number(token.text.clone()),
            Kind::Real => ExprKind::Real(token.text.clone()),
            Kind::Ident | Kind::Escaped => ExprKind::Name(token.text.clone()),
            _ => {
                let said = self.said();
                return self.fail(format!("expected a delay, not {said}"));
            }
        };
        self.next();
        Ok(Delay {
            values: vec![Expr::new(kind, span)],
            parens: false,
        })
    }

    fn net_decl(&mut self) -> Parsed<Decl> {
        let start = self.peek().span;
        let keyword = self.next().text.clone();
        let strength = self.strength()?;
        let spread = if self.is("vectored") || self.is("scalared") {
            Some(self.next().text.clone())
        } else {
            None
        };
        let ty = self.data_type(false)?;
        let delay = if self.is("#") {
            Some(self.delay()?)
        } else {
            None
        };
        let names = self.declarators()?;
        self.expect(";")?;
        Ok(Decl {
            kind: DeclKind::Net {
                keyword,
                strength,
                spread,
                ty,
                delay,
                names,
            },
            span: self.from(start),
        })
    }

    fn var_decl(&mut self) -> Parsed<Decl> {
        let start = self.peek().span;
        let var = self.eat("var");
        let ty = self.data_type(true)?;
        let names = self.declarators()?;
        self.expect(";")?;
        Ok(Decl {
            kind: DeclKind::Var { var, ty, names },
            span: self.from(start),
        })
    }

    fn typedef(&mut self) -> Parsed<ItemKind> {
        self.expect("typedef")?;
        let ty = self.data_type(true)?;
        let name = self.name()?;
        let dims = self.dims()?;
        self.expect(";")?;
        Ok(ItemKind::Typedef { ty, name, dims })
    }

    fn assign(&mut self) -> Parsed<ItemKind> {
        self.expect("assign")?;
        let strength = self.strength()?;
        let delay = if self.is("#") {
            Some(self.delay()?)
        } else {
            None
        };
        let mut assigns = Vec::new();
        loop {
            let lhs = self.lvalue()?;
            self.expect("=")?;
            assigns.push((lhs, self.expr()?));
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(ItemKind::Assign {
            strength,
            delay,
            assigns,
        })
    }

    fn conn(&mut self) -> Parsed<Conn> {
        let attrs = self.attributes()?;
        if self.eat(".*") {
            return Ok(Conn {
                attrs,
                name: None,
                expr: None,
                bare: false,
                star: true,
            });
        }
        if self.eat(".") {
            let name = self.name()?;
            if self.eat("(") {
                let expr = if self.is(")") {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.expect(")")?;
                return Ok(Conn {
                    attrs,
                    name: Some(name),
                    expr,
                    bare: false,
                    star: false,
                });
            }
            return Ok(Conn {
                attrs,
                name: Some(name),
                expr: None,
                bare: true,
                star: false,
            });
        }
        let expr = if self.is(",") || self.is(")") {
            None
        } else {
            Some(self.expr()?)
        };
        Ok(Conn {
            attrs,
            name: None,
            expr,
            bare: false,
            star: false,
        })
    }

    fn conns(&mut self) -> Parsed<Vec<Conn>> {
        self.expect("(")?;
        let mut conns = Vec::new();
        if !self.is(")") {
            loop {
                conns.push(self.conn()?);
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        Ok(conns)
    }

    fn instance(&mut self) -> Parsed<ItemKind> {
        let module = self.name()?;
        let params = if self.is("#") {
            if self.ahead(1).is("(") {
                self.next();
                Some(self.conns()?)
            } else {
                let delay = self.delay()?;
                Some(
                    delay
                        .values
                        .into_iter()
                        .map(|expr| Conn {
                            attrs: Vec::new(),
                            name: None,
                            expr: Some(expr),
                            bare: false,
                            star: false,
                        })
                        .collect(),
                )
            }
        } else {
            None
        };
        let mut items = Vec::new();
        loop {
            let start = self.peek().span;
            let mut name = self.name()?;
            // `a.b` as an instance's name, as Yosys's maps write.
            while self.is(".") && Self::names(self.ahead(1)) {
                self.next();
                name.push('.');
                name.push_str(&self.name()?);
            }
            let dims = self.dims()?;
            let conns = self.conns()?;
            items.push(InstanceItem {
                name,
                dims,
                conns,
                span: self.from(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(ItemKind::Instance(Instance {
            module,
            params,
            items,
        }))
    }

    fn gate(&mut self) -> Parsed<ItemKind> {
        let keyword = self.next().text.clone();
        let strength = self.strength()?;
        let delay = if self.is("#") {
            Some(self.delay()?)
        } else {
            None
        };
        let mut items = Vec::new();
        loop {
            let name = if self.is_name() {
                Some(self.name()?)
            } else {
                None
            };
            let dims = self.dims()?;
            self.expect("(")?;
            let mut terms = Vec::new();
            loop {
                terms.push(self.expr()?);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
            items.push(GateItem { name, dims, terms });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(ItemKind::Gate(Gate {
            keyword,
            strength,
            delay,
            items,
        }))
    }

    // ---- generate ----

    fn gen_block(&mut self, prefix: Option<String>) -> Parsed<GenBlock> {
        let start = self.peek().span;
        self.expect("begin")?;
        let label = self.label()?;
        let mut items = Vec::new();
        while !self.is("end") && !self.at_end() {
            let before = self.at;
            match self.item() {
                Ok(item) => items.push(item),
                Err(Fail) => self.recover(),
            }
            if self.at == before {
                self.next();
            }
        }
        self.expect("end")?;
        let end_label = self.label()?;
        Ok(GenBlock {
            label,
            prefix,
            items,
            end_label,
            span: self.from(start),
        })
    }

    fn gen_body(&mut self) -> Parsed<GenBody> {
        if self.is("begin") {
            return Ok(GenBody::Block(self.gen_block(None)?));
        }
        if self.is_name() && self.ahead(1).is(":") && self.ahead(2).is("begin") {
            let prefix = self.name()?;
            self.next();
            return Ok(GenBody::Block(self.gen_block(Some(prefix))?));
        }
        Ok(GenBody::Item(Box::new(self.item()?)))
    }

    fn gen_for(&mut self) -> Parsed<ItemKind> {
        self.expect("for")?;
        self.expect("(")?;
        let genvar = self.eat("genvar");
        let var = self.name()?;
        self.expect("=")?;
        let init = self.expr()?;
        self.expect(";")?;
        let cond = self.expr()?;
        self.expect(";")?;
        let step = self.simple_assign()?;
        self.expect(")")?;
        let body = self.gen_body()?;
        Ok(ItemKind::GenFor {
            genvar,
            var,
            init,
            cond,
            step: Box::new(step),
            body: Box::new(body),
        })
    }

    fn gen_if(&mut self) -> Parsed<ItemKind> {
        self.expect("if")?;
        self.expect("(")?;
        let cond = self.expr()?;
        self.expect(")")?;
        let then = Box::new(self.gen_body()?);
        let otherwise = if self.eat("else") {
            Some(Box::new(self.gen_body()?))
        } else {
            None
        };
        Ok(ItemKind::GenIf {
            cond,
            then,
            otherwise,
        })
    }

    fn gen_case(&mut self) -> Parsed<ItemKind> {
        let keyword = self.next().text.clone();
        self.expect("(")?;
        let expr = self.expr()?;
        self.expect(")")?;
        let mut items = Vec::new();
        while !self.is("endcase") && !self.at_end() {
            let exprs = if self.eat("default") {
                self.eat(":");
                Vec::new()
            } else {
                let mut exprs = vec![self.expr()?];
                while self.eat(",") {
                    exprs.push(self.expr()?);
                }
                self.expect(":")?;
                exprs
            };
            items.push((exprs, self.gen_body()?));
        }
        self.expect("endcase")?;
        Ok(ItemKind::GenCase {
            keyword,
            expr,
            items,
        })
    }

    // ---- tasks and functions ----

    fn subroutine(&mut self, function: bool) -> Parsed<Subroutine> {
        self.next();
        let lifetime = if self.is("automatic") || self.is("static") {
            Some(self.next().text.clone())
        } else {
            None
        };
        let ty = if function {
            if self.is("void") {
                self.next();
                DataType {
                    keyword: Some("void".into()),
                    ..DataType::default()
                }
            } else {
                // A type's name only if a name follows it.
                self.data_type(true)?
            }
        } else {
            DataType::default()
        };
        let name = self.name()?;
        let ports = if self.eat("(") {
            let (ports, _) = self.ansi_ports()?;
            self.expect(")")?;
            Some(ports)
        } else {
            None
        };
        self.expect(";")?;
        let end = if function { "endfunction" } else { "endtask" };
        let mut decls = Vec::new();
        while self.is_block_decl() {
            let start = self.peek().span;
            let attrs = self.attributes()?;
            let kind = self.block_decl()?;
            decls.push(Item {
                attrs,
                kind,
                span: self.from(start),
            });
        }
        let mut body = Vec::new();
        while !self.is(end) && !self.at_end() {
            let before = self.at;
            match self.stmt() {
                Ok(stmt) => body.push(stmt),
                Err(Fail) => self.recover(),
            }
            if self.at == before {
                self.next();
            }
        }
        self.expect(end)?;
        let end_label = self.label()?;
        Ok(Subroutine {
            lifetime,
            ty,
            name,
            ports,
            decls,
            body,
            end_label,
        })
    }

    /// Whether a declaration of a block (or a task's) starts here.
    fn is_block_decl(&self) -> bool {
        let token = self.peek();
        if token.kind == Kind::Directive {
            return false;
        }
        if token.kind == Kind::Keyword {
            let word = token.text.as_str();
            return TYPES.contains(&word)
                || matches!(
                    word,
                    "input"
                        | "output"
                        | "inout"
                        | "ref"
                        | "parameter"
                        | "localparam"
                        | "event"
                        | "var"
                        | "typedef"
                        | "enum"
                );
        }
        // `T x;` with `T` a type's name.
        self.is_name()
            && self.peek().kind != Kind::System
            && Self::names(self.ahead(1))
            && (self.ahead(2).is(";")
                || self.ahead(2).is("=")
                || self.ahead(2).is(",")
                || self.ahead(2).is("["))
    }

    fn block_decl(&mut self) -> Parsed<ItemKind> {
        let token = self.peek();
        match token.text.as_str() {
            "input" | "output" | "inout" | "ref" if token.kind == Kind::Keyword => {
                Ok(ItemKind::Decl(self.port_decl()?))
            }
            "parameter" | "localparam" if token.kind == Kind::Keyword => {
                let decl = self.param_decl(true)?;
                self.expect(";")?;
                Ok(ItemKind::Decl(decl))
            }
            "event" if token.kind == Kind::Keyword => {
                let start = self.next().span;
                let names = self.declarators()?;
                self.expect(";")?;
                Ok(ItemKind::Decl(Decl {
                    kind: DeclKind::Event(names),
                    span: self.from(start),
                }))
            }
            "typedef" if token.kind == Kind::Keyword => self.typedef(),
            _ => Ok(ItemKind::Decl(self.var_decl()?)),
        }
    }

    // ---- statements ----

    fn stmt_or_none(&mut self) -> Parsed<Option<Box<Stmt>>> {
        if self.eat(";") {
            Ok(None)
        } else {
            Ok(Some(Box::new(self.stmt()?)))
        }
    }

    fn stmt(&mut self) -> Parsed<Stmt> {
        let start = self.peek().span;
        let attrs = self.attributes()?;
        let kind = self.stmt_kind()?;
        Ok(Stmt {
            attrs,
            kind,
            span: self.from(start),
        })
    }

    fn block(&mut self, prefix: Option<String>) -> Parsed<StmtKind> {
        let keyword = self.next().text.clone();
        let label = self.label()?;
        let mut decls = Vec::new();
        while self.is_block_decl() {
            let start = self.peek().span;
            let attrs = self.attributes()?;
            let kind = self.block_decl()?;
            decls.push(Item {
                attrs,
                kind,
                span: self.from(start),
            });
        }
        let ends: &[&str] = if keyword == "begin" {
            &["end"]
        } else {
            &["join", "join_any", "join_none"]
        };
        let mut stmts = Vec::new();
        while !ends.iter().any(|end| self.is(end)) && !self.at_end() {
            let before = self.at;
            match self.stmt() {
                Ok(stmt) => stmts.push(stmt),
                Err(Fail) => self.recover(),
            }
            if self.at == before {
                if ends.iter().any(|end| self.is(end)) {
                    break;
                }
                if matches!(
                    self.peek().text.as_str(),
                    "endmodule" | "endfunction" | "endtask"
                ) {
                    break;
                }
                self.next();
            }
        }
        if !ends.iter().any(|end| self.is(end)) {
            return self.fail(format!("expected `{}`, not {}", ends[0], self.said()));
        }
        let end = self.next().text.clone();
        let end_label = self.label()?;
        Ok(StmtKind::Block {
            keyword,
            label,
            prefix,
            decls,
            stmts,
            end,
            end_label,
        })
    }

    fn paren_expr(&mut self) -> Parsed<Expr> {
        self.expect("(")?;
        let expr = self.expr()?;
        self.expect(")")?;
        Ok(expr)
    }

    fn timing(&mut self) -> Parsed<Timing> {
        if self.is("#") {
            return Ok(Timing::Delay(self.delay()?));
        }
        if self.eat("repeat") {
            let count = self.paren_expr()?;
            return Ok(Timing::Repeat(count, self.event()?));
        }
        Ok(Timing::Event(self.event()?))
    }

    fn event(&mut self) -> Parsed<Event> {
        self.expect("@")?;
        if self.eat("*") {
            return Ok(Event::Star { parens: false });
        }
        if self.is("(") && self.ahead(1).is("*") && self.ahead(2).is(")") {
            self.next();
            self.next();
            self.next();
            return Ok(Event::Star { parens: true });
        }
        if !self.is("(") {
            return Ok(Event::Name(self.postfix()?));
        }
        self.next();
        let mut items = Vec::new();
        let mut before = None;
        loop {
            let edge = if self.is("posedge") || self.is("negedge") || self.is("edge") {
                Some(self.next().text.clone())
            } else {
                None
            };
            let expr = self.expr()?;
            items.push(EventItem {
                before: before.take(),
                edge,
                expr,
            });
            if self.is("or") || self.is(",") {
                before = Some(self.next().text.clone());
            } else {
                break;
            }
        }
        self.expect(")")?;
        Ok(Event::List(items))
    }

    /// An assignment or a step, with no `;`: a `for`'s parts.
    fn simple_assign(&mut self) -> Parsed<Stmt> {
        let start = self.peek().span;
        if self.is("++") || self.is("--") {
            let op = self.next().text.clone();
            let target = self.lvalue()?;
            return Ok(Stmt {
                attrs: Vec::new(),
                kind: StmtKind::Step {
                    target,
                    op,
                    prefix: true,
                },
                span: self.from(start),
            });
        }
        let lhs = self.lvalue()?;
        if self.is("++") || self.is("--") {
            let op = self.next().text.clone();
            return Ok(Stmt {
                attrs: Vec::new(),
                kind: StmtKind::Step {
                    target: lhs,
                    op,
                    prefix: false,
                },
                span: self.from(start),
            });
        }
        let op = self.peek();
        if op.kind != Kind::Op || !ASSIGN_OPS.contains(&op.text.as_str()) {
            let said = self.said();
            return self.fail(format!("expected an assignment, not {said}"));
        }
        let op = self.next().text.clone();
        let rhs = self.expr()?;
        Ok(Stmt {
            attrs: Vec::new(),
            kind: StmtKind::Assign {
                lhs,
                op,
                timing: None,
                rhs,
            },
            span: self.from(start),
        })
    }

    fn for_part(&mut self) -> Parsed<Stmt> {
        let start = self.peek().span;
        let typed = self.peek().kind == Kind::Keyword && TYPES.contains(&self.peek().text.as_str())
            || self.is("var");
        if typed {
            let var = self.eat("var");
            let ty = self.data_type(true)?;
            let name = self.name()?;
            self.expect("=")?;
            let init = Some(self.expr()?);
            let span = self.from(start);
            return Ok(Stmt {
                attrs: Vec::new(),
                kind: StmtKind::Decl(Decl {
                    kind: DeclKind::Var {
                        var,
                        ty,
                        names: vec![Declarator {
                            name,
                            dims: Vec::new(),
                            init,
                        }],
                    },
                    span,
                }),
                span,
            });
        }
        self.simple_assign()
    }

    fn stmt_kind(&mut self) -> Parsed<StmtKind> {
        let token = self.peek();
        if token.kind == Kind::Directive {
            self.next();
            return Ok(StmtKind::Directive(Self::directive_text(token)));
        }
        if self.eat(";") {
            return Ok(StmtKind::Empty);
        }
        if self.is("#") || self.is("@") {
            let timing = self.timing()?;
            let stmt = self.stmt_or_none()?;
            return Ok(StmtKind::Timed { timing, stmt });
        }
        if self.is("++") || self.is("--") {
            let op = self.next().text.clone();
            let target = self.lvalue()?;
            self.expect(";")?;
            return Ok(StmtKind::Step {
                target,
                op,
                prefix: true,
            });
        }
        if self.is("->") {
            self.next();
            let target = self.postfix()?;
            self.expect(";")?;
            return Ok(StmtKind::Trigger(target));
        }
        if token.kind == Kind::Keyword {
            let word = token.text.as_str();
            let check = if matches!(word, "unique" | "unique0" | "priority") {
                Some(self.next().text.clone())
            } else {
                None
            };
            let word = self.peek().text.as_str();
            match word {
                "begin" | "fork" => return self.block(None),
                "if" => {
                    self.next();
                    let cond = self.paren_expr()?;
                    let then = self.stmt_or_none()?;
                    let otherwise = if self.eat("else") {
                        Some(self.stmt_or_none()?)
                    } else {
                        None
                    };
                    return Ok(StmtKind::If {
                        check,
                        cond,
                        then,
                        otherwise,
                    });
                }
                "case" | "casez" | "casex" => {
                    let keyword = self.next().text.clone();
                    let expr = self.paren_expr()?;
                    let mut items = Vec::new();
                    while !self.is("endcase") && !self.at_end() {
                        let before = self.at;
                        match self.case_item() {
                            Ok(item) => items.push(item),
                            Err(Fail) => self.recover(),
                        }
                        if self.at == before {
                            self.next();
                        }
                    }
                    self.expect("endcase")?;
                    return Ok(StmtKind::Case {
                        check,
                        keyword,
                        expr,
                        items,
                    });
                }
                _ if check.is_some() => {
                    return self.fail(format!(
                        "expected `if` or `case` after `{}`",
                        check.unwrap()
                    ));
                }
                "for" => {
                    self.next();
                    self.expect("(")?;
                    let mut init = Vec::new();
                    if !self.is(";") {
                        loop {
                            init.push(self.for_part()?);
                            if !self.eat(",") {
                                break;
                            }
                        }
                    }
                    self.expect(";")?;
                    let cond = if self.is(";") {
                        None
                    } else {
                        Some(self.expr()?)
                    };
                    self.expect(";")?;
                    let mut step = Vec::new();
                    if !self.is(")") {
                        loop {
                            step.push(self.simple_assign()?);
                            if !self.eat(",") {
                                break;
                            }
                        }
                    }
                    self.expect(")")?;
                    let body = self.stmt_or_none()?;
                    return Ok(StmtKind::For {
                        init,
                        cond,
                        step,
                        body,
                    });
                }
                "while" => {
                    self.next();
                    let cond = self.paren_expr()?;
                    let body = self.stmt_or_none()?;
                    return Ok(StmtKind::While { cond, body });
                }
                "do" => {
                    self.next();
                    let body = self.stmt_or_none()?;
                    self.expect("while")?;
                    let cond = self.paren_expr()?;
                    self.expect(";")?;
                    return Ok(StmtKind::DoWhile { body, cond });
                }
                "repeat" => {
                    self.next();
                    let count = self.paren_expr()?;
                    let body = self.stmt_or_none()?;
                    return Ok(StmtKind::Repeat { count, body });
                }
                "forever" => {
                    self.next();
                    return Ok(StmtKind::Forever(self.stmt_or_none()?));
                }
                "wait" => {
                    self.next();
                    let cond = self.paren_expr()?;
                    let stmt = self.stmt_or_none()?;
                    return Ok(StmtKind::Wait { cond, stmt });
                }
                "disable" => {
                    self.next();
                    let target = self.postfix()?;
                    self.expect(";")?;
                    return Ok(StmtKind::Disable(target));
                }
                "assign" | "force" => {
                    let keyword = self.next().text.clone();
                    let lhs = self.lvalue()?;
                    self.expect("=")?;
                    let rhs = Some(self.expr()?);
                    self.expect(";")?;
                    return Ok(StmtKind::Procedural { keyword, lhs, rhs });
                }
                "deassign" | "release" => {
                    let keyword = self.next().text.clone();
                    let lhs = self.lvalue()?;
                    self.expect(";")?;
                    return Ok(StmtKind::Procedural {
                        keyword,
                        lhs,
                        rhs: None,
                    });
                }
                "return" => {
                    self.next();
                    let value = if self.is(";") {
                        None
                    } else {
                        Some(self.expr()?)
                    };
                    self.expect(";")?;
                    return Ok(StmtKind::Return(value));
                }
                "break" => {
                    self.next();
                    self.expect(";")?;
                    return Ok(StmtKind::Break);
                }
                "continue" => {
                    self.next();
                    self.expect(";")?;
                    return Ok(StmtKind::Continue);
                }
                _ if self.is_block_decl() => {
                    return match self.block_decl()? {
                        ItemKind::Decl(decl) => Ok(StmtKind::Decl(decl)),
                        _ => self.fail("a type cannot be declared among statements".into()),
                    };
                }
                _ => {}
            }
            if matches!(word, "join_any" | "join_none" | "join") {
                let said = self.said();
                return self.fail(format!("{said} with no `fork` before it"));
            }
            let said = self.said();
            return self.fail(format!("{said} cannot start a statement"));
        }
        let assertion = |token: &Token| {
            token.kind == Kind::Keyword
                && matches!(token.text.as_str(), "assert" | "assume" | "cover")
        };
        if assertion(token) || (self.is_name() && self.ahead(1).is(":") && assertion(self.ahead(2)))
        {
            let word = if assertion(token) {
                token.text.clone()
            } else {
                self.ahead(2).text.clone()
            };
            return self.fail(format!("`{word}` is not taken"));
        }
        // `name: begin`, a label the SystemVerilog way.
        if self.is_name()
            && self.ahead(1).is(":")
            && (self.ahead(2).is("begin") || self.ahead(2).is("fork"))
        {
            let prefix = self.name()?;
            self.next();
            return self.block(Some(prefix));
        }
        if self.is_block_decl() {
            return match self.block_decl()? {
                ItemKind::Decl(decl) => Ok(StmtKind::Decl(decl)),
                _ => self.fail("a type cannot be declared among statements".into()),
            };
        }
        let lhs = self.lvalue()?;
        if self.is(";")
            && matches!(
                lhs.kind,
                ExprKind::Name(_)
                    | ExprKind::Member(..)
                    | ExprKind::Call(..)
                    | ExprKind::System(..)
            )
        {
            self.next();
            return Ok(StmtKind::Call(lhs));
        }
        if self.is("++") || self.is("--") {
            let op = self.next().text.clone();
            self.expect(";")?;
            return Ok(StmtKind::Step {
                target: lhs,
                op,
                prefix: false,
            });
        }
        let op = self.peek();
        if op.kind != Kind::Op || !ASSIGN_OPS.contains(&op.text.as_str()) {
            let said = self.said();
            return self.fail(format!("expected `=` or `<=` or `;`, not {said}"));
        }
        let op = self.next().text.clone();
        let timing = if self.is("#") || self.is("@") || self.is("repeat") {
            Some(self.timing()?)
        } else {
            None
        };
        let rhs = self.expr()?;
        self.expect(";")?;
        Ok(StmtKind::Assign {
            lhs,
            op,
            timing,
            rhs,
        })
    }

    fn case_item(&mut self) -> Parsed<CaseItem> {
        if self.eat("default") {
            let colon = self.eat(":");
            let stmt = self.stmt_or_none()?.map(|stmt| *stmt);
            return Ok(CaseItem {
                exprs: Vec::new(),
                colon,
                stmt,
            });
        }
        let mut exprs = vec![self.expr()?];
        while self.eat(",") {
            exprs.push(self.expr()?);
        }
        self.expect(":")?;
        let stmt = self.stmt_or_none()?.map(|stmt| *stmt);
        Ok(CaseItem {
            exprs,
            colon: true,
            stmt,
        })
    }

    // ---- expressions ----

    /// What can be assigned to: a name with selects, or `{...}`.
    fn lvalue(&mut self) -> Parsed<Expr> {
        if self.is("{") {
            return self.primary();
        }
        self.postfix()
    }

    fn expr(&mut self) -> Parsed<Expr> {
        let cond = self.binary(0)?;
        if self.is("?") {
            self.next();
            let yes = self.expr()?;
            self.expect(":")?;
            let no = self.expr()?;
            let span = cond.span.to(no.span);
            return Ok(Expr::new(
                ExprKind::Ternary(Box::new(cond), Box::new(yes), Box::new(no)),
                span,
            ));
        }
        Ok(cond)
    }

    /// `a`, or `a:b:c`.
    fn mintypmax(&mut self) -> Parsed<Expr> {
        let first = self.expr()?;
        if self.is(":") {
            self.next();
            let typ = self.expr()?;
            self.expect(":")?;
            let max = self.expr()?;
            let span = first.span.to(max.span);
            return Ok(Expr::new(
                ExprKind::MinTypMax(Box::new(first), Box::new(typ), Box::new(max)),
                span,
            ));
        }
        Ok(first)
    }

    fn binary(&mut self, floor: u8) -> Parsed<Expr> {
        let mut left = self.unary()?;
        loop {
            let token = self.peek();
            if token.kind != Kind::Op {
                break;
            }
            let Some(power) = binding(&token.text) else {
                break;
            };
            if power <= floor {
                break;
            }
            let op = self.next().text.clone();
            let right = self.binary(power)?;
            let span = left.span.to(right.span);
            left = Expr::new(ExprKind::Binary(Box::new(left), op, Box::new(right)), span);
        }
        Ok(left)
    }

    fn unary(&mut self) -> Parsed<Expr> {
        if self.is("(*") {
            let start = self.peek().span;
            let attrs = self.attributes()?;
            let inner = self.unary()?;
            let span = start.to(inner.span);
            return Ok(Expr::new(
                ExprKind::Attributed(attrs, Box::new(inner)),
                span,
            ));
        }
        let token = self.peek();
        if token.kind == Kind::Op && UNARY.contains(&token.text.as_str()) {
            let start = self.next().span;
            let op = token.text.clone();
            let inner = self.unary()?;
            let span = start.to(inner.span);
            return Ok(Expr::new(ExprKind::Unary(op, Box::new(inner)), span));
        }
        self.postfix()
    }

    fn args(&mut self) -> Parsed<Vec<Option<Expr>>> {
        self.expect("(")?;
        let mut args = Vec::new();
        if self.eat(")") {
            return Ok(args);
        }
        loop {
            if self.is(",") || self.is(")") {
                args.push(None);
            } else {
                args.push(Some(self.expr()?));
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(args)
    }

    /// A primary and its selects, members and calls.
    fn postfix(&mut self) -> Parsed<Expr> {
        let mut expr = self.primary()?;
        loop {
            let start = expr.span;
            if self.is("[")
                && matches!(
                    expr.kind,
                    ExprKind::Name(_)
                        | ExprKind::Member(..)
                        | ExprKind::Index(..)
                        | ExprKind::Range(..)
                )
            {
                self.next();
                let first = self.expr()?;
                if self.is(":") || self.is("+:") || self.is("-:") {
                    let op = self.next().text.clone();
                    let second = self.expr()?;
                    self.expect("]")?;
                    expr = Expr::new(
                        ExprKind::Range(Box::new(expr), op, Box::new(first), Box::new(second)),
                        self.from(start),
                    );
                } else {
                    self.expect("]")?;
                    expr = Expr::new(
                        ExprKind::Index(Box::new(expr), Box::new(first)),
                        self.from(start),
                    );
                }
                continue;
            }
            if self.is(".")
                && matches!(
                    expr.kind,
                    ExprKind::Name(_) | ExprKind::Member(..) | ExprKind::Index(..)
                )
            {
                self.next();
                let name = self.name()?;
                expr = Expr::new(ExprKind::Member(Box::new(expr), name), self.from(start));
                continue;
            }
            if self.is("(") && matches!(expr.kind, ExprKind::Name(_) | ExprKind::Member(..)) {
                let args = self.args()?;
                expr = Expr::new(ExprKind::Call(Box::new(expr), args), self.from(start));
                continue;
            }
            // `width'b0`, as Yosys takes.
            if matches!(expr.kind, ExprKind::Name(_))
                && self.peek().kind == Kind::Number
                && self.peek().text.starts_with('\'')
            {
                let number = self.next().text.clone();
                expr = Expr::new(ExprKind::Sized(Box::new(expr), number), self.from(start));
                continue;
            }
            if self.is("'") && self.ahead(1).is("(") {
                self.next();
                let inner = self.paren_expr()?;
                expr = Expr::new(
                    ExprKind::Cast(Box::new(expr), Box::new(inner)),
                    self.from(start),
                );
                continue;
            }
            break;
        }
        Ok(expr)
    }

    fn primary(&mut self) -> Parsed<Expr> {
        let token = self.peek();
        let start = token.span;
        match token.kind {
            Kind::Number => {
                self.next();
                return Ok(Expr::new(ExprKind::Number(token.text.clone()), start));
            }
            Kind::Real => {
                self.next();
                return Ok(Expr::new(ExprKind::Real(token.text.clone()), start));
            }
            Kind::Str => {
                self.next();
                return Ok(Expr::new(ExprKind::Str(token.text.clone()), start));
            }
            Kind::Ident | Kind::Escaped => {
                self.next();
                return Ok(Expr::new(ExprKind::Name(token.text.clone()), start));
            }
            Kind::Keyword if Self::names(token) && !self.ahead(1).is("'") => {
                self.next();
                return Ok(Expr::new(ExprKind::Name(token.text.clone()), start));
            }
            Kind::System => {
                self.next();
                let args = if self.is("(") {
                    Some(self.args()?)
                } else {
                    None
                };
                return Ok(Expr::new(
                    ExprKind::System(token.text.clone(), args),
                    self.from(start),
                ));
            }
            Kind::Keyword
                if (TYPES.contains(&token.text.as_str())
                    || matches!(token.text.as_str(), "signed" | "unsigned"))
                    && self.ahead(1).is("'") =>
            {
                self.next();
                return Ok(Expr::new(ExprKind::Keyword(token.text.clone()), start));
            }
            _ => {}
        }
        if self.eat("(") {
            let first = self.expr()?;
            if self.is(":") {
                self.next();
                let typ = self.expr()?;
                self.expect(":")?;
                let max = self.expr()?;
                self.expect(")")?;
                let inner = Expr::new(
                    ExprKind::MinTypMax(Box::new(first), Box::new(typ), Box::new(max)),
                    self.from(start),
                );
                return Ok(Expr::new(
                    ExprKind::Paren(Box::new(inner)),
                    self.from(start),
                ));
            }
            self.expect(")")?;
            let paren = Expr::new(ExprKind::Paren(Box::new(first)), self.from(start));
            // `(n)'b0`
            if self.peek().kind == Kind::Number && self.peek().text.starts_with('\'') {
                let number = self.next().text.clone();
                return Ok(Expr::new(
                    ExprKind::Sized(Box::new(paren), number),
                    self.from(start),
                ));
            }
            return Ok(paren);
        }
        if self.eat("{") {
            let first = self.expr()?;
            if self.is("{") {
                self.next();
                let mut items = vec![self.expr()?];
                while self.eat(",") {
                    items.push(self.expr()?);
                }
                self.expect("}")?;
                self.expect("}")?;
                return Ok(Expr::new(
                    ExprKind::Repeat(Box::new(first), items),
                    self.from(start),
                ));
            }
            let mut items = vec![first];
            while self.eat(",") {
                items.push(self.expr()?);
            }
            self.expect("}")?;
            return Ok(Expr::new(ExprKind::Concat(items), self.from(start)));
        }
        if self.eat("'{") {
            let mut items = Vec::new();
            loop {
                let first = if self.is("default") {
                    let span = self.next().span;
                    Expr::new(ExprKind::Keyword("default".into()), span)
                } else {
                    self.expr()?
                };
                if self.eat(":") {
                    items.push((Some(first), self.expr()?));
                } else {
                    items.push((None, first));
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
            return Ok(Expr::new(ExprKind::Pattern(items), self.from(start)));
        }
        let said = self.said();
        self.fail(format!("expected a value, not {said}"))
    }
}
