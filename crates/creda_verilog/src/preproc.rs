//! The preprocessor: macros defined and used, code in or out by
//! `` `ifdef ``, files included. Directives that stay in the source as
//! written (`` `timescale ``, `` `define ``, `` `include `` and the like)
//! are passed on as tokens for the parser to keep.

use std::collections::HashMap;

use crate::lex::{Comment, Kind, Span, Token, lex};
use crate::{Problem, Sources};

#[derive(Clone, Debug)]
struct Macro {
    /// Its parameters, each with its default if it has one; `None` for
    /// a macro without parentheses.
    params: Option<Vec<(String, Option<Vec<Token>>)>>,
    body: Vec<Token>,
}

pub struct Preprocessed {
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
}

/// Directives passed on to the parser, to be kept.
const KEPT: &[&str] = &[
    "`timescale",
    "`default_nettype",
    "`resetall",
    "`celldefine",
    "`endcelldefine",
    "`nounconnected_drive",
    "`unconnected_drive",
    "`pragma",
    "`line",
    "`begin_keywords",
    "`end_keywords",
    "`define",
    "`undef",
    "`include",
    "`undefineall",
];

struct State<'a> {
    sources: &'a mut Sources,
    include: &'a dyn Fn(&str) -> Option<String>,
    macros: HashMap<String, Macro>,
    out: Vec<Token>,
    comments: Vec<Comment>,
    problems: &'a mut Vec<Problem>,
    expansions: usize,
}

/// Preprocesses the file numbered `file` of `sources`. `include` gives
/// a file's text by the name it is included by; `defines` are as if
/// `` `define ``d first.
pub fn preprocess(
    sources: &mut Sources,
    file: u32,
    include: &dyn Fn(&str) -> Option<String>,
    defines: &[(&str, &str)],
    problems: &mut Vec<Problem>,
) -> Preprocessed {
    let mut state = State {
        sources,
        include,
        macros: HashMap::new(),
        out: Vec::new(),
        comments: Vec::new(),
        problems,
        expansions: 0,
    };
    for (name, body) in defines {
        let (tokens, _, _) = lex(file, body);
        let body = tokens
            .into_iter()
            .filter(|token| token.kind != Kind::End)
            .collect();
        state
            .macros
            .insert((*name).to_owned(), Macro { params: None, body });
    }
    state.file(file, 0);
    let end = state.out.last().map(|token| token.span).unwrap_or_default();
    state.out.push(Token {
        kind: Kind::End,
        text: String::new(),
        span: Span {
            file,
            start: end.end,
            end: end.end,
        },
        rest: String::new(),
        expanded: false,
    });
    Preprocessed {
        tokens: state.out,
        comments: state.comments,
    }
}

/// Where code is in or out: each open `` `ifdef ``.
struct Branch {
    /// Code here is in.
    on: bool,
    /// A branch of this `ifdef` has been in already.
    taken: bool,
    /// The code around it is in.
    outer: bool,
}

impl State<'_> {
    fn problem(&mut self, span: Span, message: String) {
        self.problems.push(Problem { span, message });
    }

    fn file(&mut self, file: u32, depth: usize) {
        let text = self.sources.texts[file as usize].clone();
        let (tokens, comments, problems) = lex(file, &text);
        self.problems.extend(problems);
        self.comments.extend(comments);
        // Taken from the end, so expansions can be put back in front.
        let mut stack: Vec<Token> = tokens
            .into_iter()
            .filter(|token| token.kind != Kind::End)
            .rev()
            .collect();
        let mut branches: Vec<Branch> = Vec::new();
        while let Some(token) = stack.pop() {
            let on = branches.last().is_none_or(|branch| branch.on);
            if token.kind != Kind::Directive {
                if on {
                    self.out.push(token);
                }
                continue;
            }
            match token.text.as_str() {
                "`ifdef" | "`ifndef" => {
                    let defined = self.macros.contains_key(&token.rest);
                    let yes = defined == (token.text == "`ifdef");
                    branches.push(Branch {
                        on: on && yes,
                        taken: yes,
                        outer: on,
                    });
                }
                "`elsif" => match branches.last_mut() {
                    Some(branch) => {
                        let yes = !branch.taken && self.macros.contains_key(&token.rest);
                        branch.on = branch.outer && yes;
                        branch.taken |= yes;
                    }
                    None => self.problem(token.span, "`elsif with no `ifdef before it".into()),
                },
                "`else" => match branches.last_mut() {
                    Some(branch) => {
                        branch.on = branch.outer && !branch.taken;
                        branch.taken = true;
                    }
                    None => self.problem(token.span, "`else with no `ifdef before it".into()),
                },
                "`endif" => {
                    if branches.pop().is_none() {
                        self.problem(token.span, "`endif with no `ifdef before it".into());
                    }
                }
                _ if !on => {}
                "`define" => {
                    self.define(&token);
                    self.out.push(token);
                }
                "`undef" => {
                    self.macros.remove(&token.rest);
                    self.out.push(token);
                }
                "`undefineall" => {
                    self.macros.clear();
                    self.out.push(token);
                }
                "`include" => {
                    let name = token
                        .rest
                        .trim()
                        .trim_matches(|c| c == '"' || c == '<' || c == '>')
                        .to_owned();
                    self.out.push(token.clone());
                    if depth > 20 {
                        self.problem(token.span, format!("`{name}` is included too deeply"));
                        continue;
                    }
                    match (self.include)(&name) {
                        Some(text) => {
                            self.sources.names.push(name);
                            self.sources.texts.push(text);
                            let number = (self.sources.texts.len() - 1) as u32;
                            self.file(number, depth + 1);
                        }
                        None => {
                            self.problem(token.span, format!("cannot find `{name}` to include"))
                        }
                    }
                }
                "`__FILE__" => {
                    let name = self.sources.names[token.span.file as usize].clone();
                    self.out.push(Token {
                        kind: Kind::Str,
                        text: format!("\"{name}\""),
                        expanded: true,
                        ..token
                    });
                }
                "`__LINE__" => {
                    let line = self.sources.line_column(token.span).0;
                    self.out.push(Token {
                        kind: Kind::Number,
                        text: line.to_string(),
                        expanded: true,
                        ..token
                    });
                }
                text if KEPT.contains(&text) => self.out.push(token),
                _ => self.expand(token, &mut stack),
            }
        }
        if !branches.is_empty() {
            let span = Span {
                file,
                start: text.len() as u32,
                end: text.len() as u32,
            };
            self.problem(span, "`ifdef with no `endif".into());
        }
    }

    fn define(&mut self, token: &Token) {
        let rest = token.rest.as_str();
        let name_end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_owned();
        if name.is_empty() {
            self.problem(token.span, "`define with no name".into());
            return;
        }
        let mut body = &rest[name_end..];
        let mut params = None;
        // Parameters only if `(` is right after the name.
        if let Some(inner) = body.strip_prefix('(') {
            let Some(close) = inner.find(')') else {
                self.problem(
                    token.span,
                    format!("the parameters of `{name}` are not closed"),
                );
                return;
            };
            let list = &inner[..close];
            let mut found = Vec::new();
            for param in list.split(',') {
                let (param, default) = match param.split_once('=') {
                    Some((param, default)) => {
                        let (tokens, _, _) = lex(token.span.file, default);
                        let tokens = tokens.into_iter().filter(|t| t.kind != Kind::End).collect();
                        (param, Some(tokens))
                    }
                    None => (param, None),
                };
                let param = param.trim();
                if !param.is_empty() {
                    found.push((param.to_owned(), default));
                }
            }
            params = Some(found);
            body = &inner[close + 1..];
        }
        let (tokens, _, problems) = lex(token.span.file, body);
        self.problems
            .extend(problems.into_iter().map(|problem| Problem {
                span: token.span,
                ..problem
            }));
        let body = tokens
            .into_iter()
            .filter(|t| t.kind != Kind::End)
            .map(|t| Token {
                span: token.span,
                ..t
            })
            .collect();
        self.macros.insert(name, Macro { params, body });
    }

    /// A macro used: its body, arguments put in, put back to be read.
    fn expand(&mut self, token: Token, stack: &mut Vec<Token>) {
        let name = &token.text[1..];
        let Some(found) = self.macros.get(name).cloned() else {
            self.problem(token.span, format!("`{name} is not defined"));
            return;
        };
        self.expansions += 1;
        if self.expansions > 1_000_000 {
            if self.expansions == 1_000_001 {
                self.problem(token.span, format!("`{name} expands without end"));
            }
            return;
        }
        let mut body = found.body.clone();
        if let Some(params) = &found.params {
            if stack.last().is_none_or(|next| !next.is("(")) {
                self.problem(
                    token.span,
                    format!("`{name} needs its arguments in parentheses"),
                );
                return;
            }
            stack.pop();
            // The arguments: split at commas outside brackets.
            let mut args: Vec<Vec<Token>> = vec![Vec::new()];
            let mut depth = 0;
            loop {
                let Some(next) = stack.pop() else {
                    self.problem(
                        token.span,
                        format!("the arguments of `{name} are not closed"),
                    );
                    return;
                };
                if next.kind == Kind::Op {
                    match next.text.as_str() {
                        "(" | "[" | "{" | "'{" => depth += 1,
                        ")" if depth == 0 => break,
                        ")" | "]" | "}" => depth -= 1,
                        "," if depth == 0 => {
                            args.push(Vec::new());
                            continue;
                        }
                        _ => {}
                    }
                }
                args.last_mut().unwrap().push(next);
            }
            if args.len() == 1 && args[0].is_empty() && params.is_empty() {
                args.clear();
            }
            if args.len() > params.len() {
                self.problem(
                    token.span,
                    format!(
                        "`{name} takes {} arguments, not {}",
                        params.len(),
                        args.len()
                    ),
                );
                return;
            }
            let mut values = HashMap::new();
            for (at, (param, default)) in params.iter().enumerate() {
                let given = args.get(at).filter(|arg| !arg.is_empty()).cloned();
                match given.or_else(|| default.clone()) {
                    Some(value) => {
                        values.insert(param.clone(), value);
                    }
                    None => {
                        self.problem(token.span, format!("`{name} has no argument for `{param}`"));
                        return;
                    }
                }
            }
            body = body
                .into_iter()
                .flat_map(|each| match each.kind {
                    Kind::Ident | Kind::Keyword => match values.get(&each.text) {
                        Some(value) => value.clone(),
                        None => vec![each],
                    },
                    _ => vec![each],
                })
                .collect();
        }
        // Tokens pasted by ``.
        let mut pasted: Vec<Token> = Vec::new();
        let mut join = false;
        for each in body {
            if each.kind == Kind::Directive && each.text == "``" {
                join = true;
                continue;
            }
            if join && let Some(last) = pasted.pop() {
                let text = format!("{}{}", last.text, each.text);
                let (tokens, _, _) = lex(token.span.file, &text);
                pasted.extend(tokens.into_iter().filter(|t| t.kind != Kind::End));
                join = false;
                continue;
            }
            pasted.push(each);
        }
        for mut each in pasted.into_iter().rev() {
            each.span = token.span;
            each.expanded = true;
            stack.push(each);
        }
    }
}
