//! Verilog read and written by CReda itself: Verilog-2005 and the parts
//! of SystemVerilog plain designs and testbenches use most.
//!
//! [`read`] preprocesses a file (macros, `` `ifdef ``, `` `include ``)
//! and parses it to a [`Source`], whose tree keeps what was written:
//! numbers as spelt, parentheses, labels, directives. [`write`] gives it
//! back as Verilog in one layout, the file's comments where they were.
//! A file read, written and read again is the same tree; written again,
//! the same text.
//!
//! Nothing here runs Verilog: it is the reading and writing that the
//! testbench, the page's editor and the import of designs are built on.

pub mod ast;
pub mod lex;
pub mod parse;
pub mod preproc;
pub mod write;

pub use ast::Source;
pub use lex::Span;

/// Something wrong with a source, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub span: Span,
    pub message: String,
}

/// The files a source was read from: the first is the one read, the
/// rest those it included.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub names: Vec<String>,
    pub texts: Vec<String>,
}

impl Sources {
    /// The line and column (from 1) where a span starts.
    pub fn line_column(&self, span: Span) -> (usize, usize) {
        let text = &self.texts[span.file as usize];
        let start = (span.start as usize).min(text.len());
        let before = &text[..start];
        let line = before.matches('\n').count() + 1;
        let column = before.len() - before.rfind('\n').map_or(0, |at| at + 1) + 1;
        (line, column)
    }

    /// A problem as `file:line:column: message`.
    pub fn say(&self, problem: &Problem) -> String {
        let (line, column) = self.line_column(problem.span);
        format!(
            "{}:{line}:{column}: {}",
            self.names[problem.span.file as usize], problem.message
        )
    }
}

/// A file read.
pub struct Read {
    pub source: Source,
    pub sources: Sources,
    /// Every file's comments, in order.
    pub comments: Vec<lex::Comment>,
    /// What was wrong, in the order found.
    pub problems: Vec<Problem>,
}

impl Read {
    /// The problems, each as `file:line:column: message`.
    pub fn said(&self) -> Vec<String> {
        self.problems
            .iter()
            .map(|problem| self.sources.say(problem))
            .collect()
    }

    /// Whether macros were used or code left out by `` `ifdef ``: if so,
    /// what is written is what they made, not what was written.
    pub fn preprocessed(&self) -> bool {
        let text = &self.sources.texts[0];
        let (tokens, _, _) = lex::lex(0, text);
        tokens.iter().any(|token| {
            token.kind == lex::Kind::Directive
                && !matches!(
                    token.text.as_str(),
                    "`timescale"
                        | "`default_nettype"
                        | "`resetall"
                        | "`celldefine"
                        | "`endcelldefine"
                        | "`define"
                        | "`undef"
                        | "`include"
                        | "`pragma"
                        | "`line"
                        | "`nounconnected_drive"
                        | "`unconnected_drive"
                )
        })
    }
}

/// Reads a file: `name` and `text` are its; `include` gives the text of a
/// file it includes, by the name it is included by; `defines` are macros
/// defined before it.
pub fn read(
    name: &str,
    text: &str,
    include: &dyn Fn(&str) -> Option<String>,
    defines: &[(&str, &str)],
) -> Read {
    let mut sources = Sources {
        names: vec![name.to_owned()],
        texts: vec![text.to_owned()],
    };
    let mut problems = Vec::new();
    let pre = preproc::preprocess(&mut sources, 0, include, defines, &mut problems);
    let mut parser = parse::Parser::new(&pre.tokens, &sources.texts);
    let source = parser.source();
    problems.extend(parser.problems());
    problems.sort_by_key(|problem| (problem.span.file, problem.span.start));
    Read {
        source,
        sources,
        comments: pre.comments,
        problems,
    }
}

/// Reads Verilog with nothing to include and no macros given.
pub fn read_text(name: &str, text: &str) -> Read {
    read(name, text, &|_| None, &[])
}

/// A file read, written back: its comments kept.
pub fn write(read: &Read) -> String {
    write::Writer::new(0, &read.sources.texts[0], &read.comments).source(&read.source)
}

/// A file in the one layout: its comments kept. Refused, with why, if
/// it does not read, or if it uses macros or `` `ifdef ``: written, it
/// would be what they made.
pub fn format(name: &str, text: &str) -> Result<String, String> {
    let read = read_text(name, text);
    if let Some(first) = read.said().into_iter().next() {
        return Err(first);
    }
    if read.preprocessed() {
        return Err(format!(
            "{name} uses macros or `ifdef: formatted, it would be what they make, so it is left as it is"
        ));
    }
    Ok(write(&read))
}

/// A tree written with no comments: one made, not read.
pub fn write_tree(source: &Source) -> String {
    write::Writer::new(u32::MAX, "", &[]).source(source)
}

/// The tokens of a file as preprocessed, each as its kind and text: two
/// sources that read alike give the same.
pub fn tokens(
    name: &str,
    text: &str,
    include: &dyn Fn(&str) -> Option<String>,
    defines: &[(&str, &str)],
) -> Vec<(lex::Kind, String)> {
    let mut sources = Sources {
        names: vec![name.to_owned()],
        texts: vec![text.to_owned()],
    };
    let mut problems = Vec::new();
    let pre = preproc::preprocess(&mut sources, 0, include, defines, &mut problems);
    pre.tokens
        .into_iter()
        .map(|token| {
            let text = match token.kind {
                lex::Kind::Directive if !token.rest.is_empty() => {
                    format!("{} {}", token.text, normal_space(&token.rest))
                }
                _ => token.text,
            };
            (token.kind, text)
        })
        .collect()
}

/// Runs of blanks as one space.
fn normal_space(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
