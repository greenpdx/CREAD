//! Verilog's tokens: identifiers, keywords, numbers, strings, operators
//! and directives, each with where it is; comments kept apart.

use crate::Problem;

/// Where something is: a file (by number) and a byte range in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Span {
    pub file: u32,
    pub start: u32,
    pub end: u32,
}

impl Span {
    /// From the start of one to the end of another, in the same file.
    pub fn to(self, other: Span) -> Span {
        if other.file != self.file || other.end < self.start {
            return self;
        }
        Span {
            end: other.end,
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Ident,
    /// `\name `: written back with a space after it.
    Escaped,
    /// `$display`
    System,
    Keyword,
    /// An integer as written, spaces taken out: `8'hff`, `12`, `'0`.
    Number,
    Real,
    /// With its quotes, as written.
    Str,
    Op,
    /// `` `name ``: a directive, or a macro used.
    Directive,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    pub span: Span,
    /// A directive's argument as written: a `define`'s whole line (its
    /// name, parameters and body), a `timescale`'s, an `include`'s file.
    pub rest: String,
    /// Came out of a macro: not where it is written.
    pub expanded: bool,
}

impl Token {
    pub fn is(&self, text: &str) -> bool {
        matches!(self.kind, Kind::Op | Kind::Keyword) && self.text == text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub span: Span,
    /// As written, `//` or `/*` and all.
    pub text: String,
}

/// The keywords: Verilog-2005's, and the SystemVerilog ones taken.
pub const KEYWORDS: &[&str] = &[
    // Verilog-2005
    "always",
    "and",
    "assign",
    "automatic",
    "begin",
    "buf",
    "bufif0",
    "bufif1",
    "case",
    "casex",
    "casez",
    "cell",
    "cmos",
    "config",
    "deassign",
    "default",
    "defparam",
    "design",
    "disable",
    "edge",
    "else",
    "end",
    "endcase",
    "endconfig",
    "endfunction",
    "endgenerate",
    "endmodule",
    "endprimitive",
    "endspecify",
    "endtable",
    "endtask",
    "event",
    "for",
    "force",
    "forever",
    "fork",
    "function",
    "generate",
    "genvar",
    "highz0",
    "highz1",
    "if",
    "ifnone",
    "incdir",
    "include",
    "initial",
    "inout",
    "input",
    "instance",
    "integer",
    "join",
    "large",
    "liblist",
    "library",
    "localparam",
    "macromodule",
    "medium",
    "module",
    "nand",
    "negedge",
    "nmos",
    "nor",
    "noshowcancelled",
    "not",
    "notif0",
    "notif1",
    "or",
    "output",
    "parameter",
    "pmos",
    "posedge",
    "primitive",
    "pull0",
    "pull1",
    "pulldown",
    "pullup",
    "pulsestyle_onevent",
    "pulsestyle_ondetect",
    "rcmos",
    "real",
    "realtime",
    "reg",
    "release",
    "repeat",
    "rnmos",
    "rpmos",
    "rtran",
    "rtranif0",
    "rtranif1",
    "scalared",
    "showcancelled",
    "signed",
    "small",
    "specify",
    "specparam",
    "strong0",
    "strong1",
    "supply0",
    "supply1",
    "table",
    "task",
    "time",
    "tran",
    "tranif0",
    "tranif1",
    "tri",
    "tri0",
    "tri1",
    "triand",
    "trior",
    "trireg",
    "unsigned",
    "use",
    "uwire",
    "vectored",
    "wait",
    "wand",
    "weak0",
    "weak1",
    "while",
    "wire",
    "wor",
    "xnor",
    "xor",
    // SystemVerilog, those taken and those said not to be
    "always_comb",
    "always_ff",
    "always_latch",
    "logic",
    "bit",
    "byte",
    "shortint",
    "int",
    "longint",
    "typedef",
    "enum",
    "unique",
    "priority",
    "return",
    "break",
    "continue",
    "do",
    "final",
    "var",
    "class",
    "endclass",
    "interface",
    "endinterface",
    "package",
    "endpackage",
    "import",
    "export",
    "struct",
    "union",
    "packed",
    "assert",
    "assume",
    "cover",
    "property",
    "endproperty",
    "sequence",
    "endsequence",
    "constraint",
    "virtual",
    "join_any",
    "join_none",
    "string",
    "void",
    "unique0",
    "modport",
    "program",
    "endprogram",
    "clocking",
    "endclocking",
    "covergroup",
    "endgroup",
    "rand",
    "randc",
];

pub fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

/// Where SystemVerilog's keywords start in [`KEYWORDS`]: older Verilog
/// may use them as names.
pub fn is_newer_keyword(word: &str) -> bool {
    let first = KEYWORDS
        .iter()
        .position(|each| *each == "always_comb")
        .unwrap();
    KEYWORDS[first..].contains(&word)
}

const OPS: &[&str] = &[
    "<<<=", ">>>=", "<<<", ">>>", "===", "!==", "==?", "!=?", "<<=", ">>=", "->>", "**", "<=",
    ">=", "==", "!=", "&&", "||", "<<", ">>", "->", "~&", "~|", "~^", "^~", "+=", "-=", "*=", "/=",
    "%=", "&=", "|=", "^=", "++", "--", "::", "+:", "-:", ".*", "'{", "+", "-", "*", "/", "%", "<",
    ">", "=", "!", "~", "&", "|", "^", "?", ":", ";", ",", ".", "(", ")", "[", "]", "{", "}", "#",
    "@", "'", "$",
];

/// Directives whose argument is the rest of their line.
const LINE_DIRECTIVES: &[&str] = &[
    "define",
    "include",
    "timescale",
    "line",
    "pragma",
    "unconnected_drive",
    "begin_keywords",
];
/// Directives followed by a name.
const NAMED_DIRECTIVES: &[&str] = &["ifdef", "ifndef", "elsif", "undef", "default_nettype"];

struct Lexer<'a> {
    file: u32,
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    tokens: Vec<Token>,
    comments: Vec<Comment>,
    problems: Vec<Problem>,
    /// Inside `(* ... *)`.
    attribute: bool,
}

/// Cuts a source into tokens and comments.
pub fn lex(file: u32, text: &str) -> (Vec<Token>, Vec<Comment>, Vec<Problem>) {
    let mut lexer = Lexer {
        file,
        text,
        bytes: text.as_bytes(),
        at: 0,
        tokens: Vec::new(),
        comments: Vec::new(),
        problems: Vec::new(),
        attribute: false,
    };
    lexer.run();
    (lexer.tokens, lexer.comments, lexer.problems)
}

fn word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn span(&self, start: usize) -> Span {
        Span {
            file: self.file,
            start: start as u32,
            end: self.at as u32,
        }
    }

    fn push(&mut self, kind: Kind, start: usize, text: String) {
        let span = self.span(start);
        self.tokens.push(Token {
            kind,
            text,
            span,
            rest: String::new(),
            expanded: false,
        });
    }

    fn problem(&mut self, start: usize, message: String) {
        let span = Span {
            file: self.file,
            start: start as u32,
            end: (start + 1).min(self.text.len()) as u32,
        };
        self.problems.push(Problem { span, message });
    }

    fn skip_blanks(&mut self) {
        while matches!(self.peek(0), b' ' | b'\t' | b'\r') {
            self.at += 1;
        }
    }

    fn run(&mut self) {
        while self.at < self.bytes.len() {
            let start = self.at;
            let byte = self.peek(0);
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' | 0x0c => self.at += 1,
                b'/' if self.peek(1) == b'/' => {
                    while self.at < self.bytes.len() && self.peek(0) != b'\n' {
                        self.at += 1;
                    }
                    let text = self.text[start..self.at].trim_end().to_owned();
                    self.comments.push(Comment {
                        span: self.span(start),
                        text,
                    });
                }
                b'/' if self.peek(1) == b'*' => {
                    match self.text[start + 2..].find("*/") {
                        Some(end) => self.at = start + 2 + end + 2,
                        None => {
                            self.problem(start, "a comment `/*` is not closed".into());
                            self.at = self.bytes.len();
                        }
                    }
                    let text = self.text[start..self.at].to_owned();
                    self.comments.push(Comment {
                        span: self.span(start),
                        text,
                    });
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    while word_byte(self.peek(0)) {
                        self.at += 1;
                    }
                    let word = &self.text[start..self.at];
                    let kind = if is_keyword(word) {
                        Kind::Keyword
                    } else {
                        Kind::Ident
                    };
                    self.push(kind, start, word.to_owned());
                }
                b'\\' => {
                    self.at += 1;
                    while self.at < self.bytes.len() && !self.peek(0).is_ascii_whitespace() {
                        self.at += 1;
                    }
                    let text = self.text[start..self.at].to_owned();
                    self.push(Kind::Escaped, start, text);
                }
                b'$' if word_byte(self.peek(1)) => {
                    self.at += 1;
                    while word_byte(self.peek(0)) {
                        self.at += 1;
                    }
                    let text = self.text[start..self.at].to_owned();
                    self.push(Kind::System, start, text);
                }
                b'`' => self.directive(start),
                b'"' => self.string(start),
                b'0'..=b'9' => self.number(start),
                b'\'' if self.based_follows(1) => self.based(start, String::new()),
                b'\''
                    if matches!(self.peek(1), b'0' | b'1' | b'x' | b'X' | b'z' | b'Z')
                        && !word_byte(self.peek(2)) =>
                {
                    self.at += 2;
                    let text = self.text[start..self.at].to_owned();
                    self.push(Kind::Number, start, text);
                }
                _ => self.op(start),
            }
        }
        let end = self.bytes.len();
        self.at = end;
        self.push(Kind::End, end, String::new());
    }

    /// `'b`, `'sh` and the like at `ahead`.
    fn based_follows(&self, ahead: usize) -> bool {
        let mut at = ahead;
        if matches!(self.peek(at), b's' | b'S') {
            at += 1;
        }
        matches!(
            self.peek(at),
            b'b' | b'B' | b'o' | b'O' | b'd' | b'D' | b'h' | b'H'
        ) && {
            // The digits may follow after blanks.
            let mut next = at + 1;
            while matches!(self.peek(next), b' ' | b'\t') {
                next += 1;
            }
            self.peek(next).is_ascii_hexdigit()
                || matches!(self.peek(next), b'x' | b'X' | b'z' | b'Z' | b'?' | b'_')
        }
    }

    /// From the `'` of a based number: `size` is what came before it.
    fn based(&mut self, start: usize, size: String) {
        let mut text = size;
        text.push('\'');
        self.at += 1;
        if matches!(self.peek(0), b's' | b'S') {
            text.push(self.peek(0) as char);
            self.at += 1;
        }
        text.push(self.peek(0) as char);
        self.at += 1;
        self.skip_blanks();
        while self.peek(0).is_ascii_hexdigit()
            || matches!(self.peek(0), b'x' | b'X' | b'z' | b'Z' | b'?' | b'_')
        {
            text.push(self.peek(0) as char);
            self.at += 1;
        }
        self.push(Kind::Number, start, text);
    }

    fn number(&mut self, start: usize) {
        while self.peek(0).is_ascii_digit() || self.peek(0) == b'_' {
            self.at += 1;
        }
        let digits = self.text[start..self.at].to_owned();
        // A real: a point and digits, or an exponent.
        let point = self.peek(0) == b'.' && self.peek(1).is_ascii_digit();
        let exponent = matches!(self.peek(0), b'e' | b'E')
            && (self.peek(1).is_ascii_digit()
                || (matches!(self.peek(1), b'+' | b'-') && self.peek(2).is_ascii_digit()));
        if point || exponent {
            if point {
                self.at += 1;
                while self.peek(0).is_ascii_digit() || self.peek(0) == b'_' {
                    self.at += 1;
                }
            }
            if matches!(self.peek(0), b'e' | b'E') {
                self.at += 1;
                if matches!(self.peek(0), b'+' | b'-') {
                    self.at += 1;
                }
                while self.peek(0).is_ascii_digit() || self.peek(0) == b'_' {
                    self.at += 1;
                }
            }
            let text = self.text[start..self.at].to_owned();
            self.push(Kind::Real, start, text);
            return;
        }
        // A size, then its base after blanks.
        let before = self.at;
        self.skip_blanks();
        if self.peek(0) == b'\'' && self.based_follows(1) {
            self.based(start, digits);
            return;
        }
        self.at = before;
        self.push(Kind::Number, start, digits);
    }

    fn string(&mut self, start: usize) {
        self.at += 1;
        loop {
            match self.peek(0) {
                0 | b'\n' => {
                    self.problem(start, "a string is not closed on its line".into());
                    break;
                }
                b'\\' => self.at += 2,
                b'"' => {
                    self.at += 1;
                    break;
                }
                _ => self.at += 1,
            }
        }
        let text = self.text[start..self.at.min(self.text.len())].to_owned();
        self.push(Kind::Str, start, text);
    }

    /// The rest of the line, joined over `\` at its end, a `//` comment
    /// taken off.
    fn rest_of_line(&mut self) -> String {
        let mut out = String::new();
        let mut quoted = false;
        while self.at < self.bytes.len() {
            let byte = self.peek(0);
            if byte == b'\\'
                && (self.peek(1) == b'\n' || (self.peek(1) == b'\r' && self.peek(2) == b'\n'))
            {
                out.push('\n');
                self.at += if self.peek(1) == b'\r' { 3 } else { 2 };
                continue;
            }
            if byte == b'\n' {
                break;
            }
            if byte == b'"' {
                quoted = !quoted;
            }
            if !quoted && byte == b'/' && self.peek(1) == b'/' {
                while self.at < self.bytes.len() && self.peek(0) != b'\n' {
                    self.at += 1;
                }
                break;
            }
            if !quoted && byte == b'/' && self.peek(1) == b'*' {
                match self.text[self.at + 2..].find("*/") {
                    Some(end) => {
                        out.push(' ');
                        self.at += 2 + end + 2;
                        continue;
                    }
                    None => {
                        self.at = self.bytes.len();
                        break;
                    }
                }
            }
            let ch = self.text[self.at..].chars().next().unwrap();
            out.push(ch);
            self.at += ch.len_utf8();
        }
        out.trim().to_owned()
    }

    fn directive(&mut self, start: usize) {
        self.at += 1;
        let name_start = self.at;
        while word_byte(self.peek(0)) {
            self.at += 1;
        }
        let name = self.text[name_start..self.at].to_owned();
        if name.is_empty() {
            // `` `" `` and `` `` `` in macro bodies.
            if matches!(self.peek(0), b'"' | b'`') {
                self.at += 1;
            }
            let text = self.text[start..self.at].to_owned();
            self.push(Kind::Directive, start, text);
            return;
        }
        let rest = if LINE_DIRECTIVES.contains(&name.as_str()) {
            self.rest_of_line()
        } else if NAMED_DIRECTIVES.contains(&name.as_str()) {
            self.skip_blanks();
            let word = self.at;
            while word_byte(self.peek(0)) || self.peek(0) == b'\\' {
                self.at += 1;
            }
            self.text[word..self.at].to_owned()
        } else {
            String::new()
        };
        let span = self.span(start);
        self.tokens.push(Token {
            kind: Kind::Directive,
            text: format!("`{name}"),
            span,
            rest,
            expanded: false,
        });
    }

    fn op(&mut self, start: usize) {
        let here = &self.text[self.at..];
        for op in OPS {
            if !here.starts_with(op) {
                continue;
            }
            // `(*` opens an attribute, but `@(*)` is not one; `*)`
            // closes one only inside it.
            if *op == "*" && self.attribute && self.peek(1) == b')' {
                self.attribute = false;
                self.at += 2;
                self.push(Kind::Op, start, "*)".into());
                return;
            }
            if *op == "(" && self.peek(1) == b'*' && self.peek(2) != b')' {
                self.attribute = true;
                self.at += 2;
                self.push(Kind::Op, start, "(*".into());
                return;
            }
            self.at += op.len();
            self.push(Kind::Op, start, (*op).to_owned());
            return;
        }
        let ch = here.chars().next().unwrap();
        self.at += ch.len_utf8();
        self.problem(start, format!("`{ch}` is not Verilog"));
    }
}
