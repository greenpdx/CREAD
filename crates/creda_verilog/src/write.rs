//! The writer: a syntax tree as Verilog, in one layout. Two spaces to a
//! level; a line to each item and statement; `begin` on the line of what
//! it belongs to; long lists of ports and connections one to a line.
//! Comments of the file read go where they were, before the item or
//! statement they were before, or at the end of the line they ended.

use crate::ast::*;
use crate::lex::{Comment, Span};
use crate::parse::binding;

/// A line, at a level: `None` for a line at the margin (a directive).
type Line = (Option<usize>, String);

/// The widest a line is let be before a list is broken.
const WIDE: usize = 100;

pub struct Writer<'a> {
    /// The file written: its number and text.
    file: u32,
    text: &'a str,
    comments: &'a [Comment],
    next: usize,
    /// Where the last item or statement written ended.
    last_end: Option<u32>,
    /// Where the statement being written ends: a comment at the end of a
    /// line inside it stays with what is inside only if it goes on past
    /// that line.
    parent_end: u32,
}

impl<'a> Writer<'a> {
    /// A writer for the file numbered `file`, whose text and comments are
    /// given: what is from other files (included) is left out.
    pub fn new(file: u32, text: &'a str, comments: &'a [Comment]) -> Self {
        Writer {
            file,
            text,
            comments,
            next: 0,
            last_end: None,
            parent_end: 0,
        }
    }

    pub fn source(mut self, source: &Source) -> String {
        let mut lines = Vec::new();
        for item in &source.items {
            self.item_into(item, 0, &mut lines);
        }
        self.comments_before(u32::MAX, 0, &mut lines);
        let mut out = String::new();
        for (level, text) in lines {
            if !text.is_empty() {
                for _ in 0..level.unwrap_or(0) {
                    out.push_str("  ");
                }
                out.push_str(&text);
            }
            out.push('\n');
        }
        out
    }

    // ---- comments and gaps ----

    fn mine(&self, span: Span) -> bool {
        span.file == self.file
    }

    fn comments_before(&mut self, offset: u32, level: usize, lines: &mut Vec<Line>) {
        while let Some(comment) = self.comments.get(self.next) {
            if comment.span.file != self.file {
                self.next += 1;
                continue;
            }
            if comment.span.start >= offset {
                break;
            }
            if self.gap(comment.span.start) && !lines.is_empty() {
                lines.push((Some(0), String::new()));
            }
            lines.push((Some(level), comment.text.clone()));
            self.last_end = Some(comment.span.end);
            self.next += 1;
        }
    }

    /// Whether there was an empty line between what was last written and
    /// `start`.
    fn gap(&self, start: u32) -> bool {
        let Some(end) = self.last_end else {
            return false;
        };
        let (end, start) = (end as usize, start as usize);
        if end >= start || start > self.text.len() {
            return false;
        }
        // A line with nothing on it, between the two.
        let between: Vec<&str> = self.text[end..start].split('\n').collect();
        between.len() > 2
            && between[1..between.len() - 1]
                .iter()
                .any(|line| line.trim().is_empty())
    }

    /// Before something at `span`: an empty line if there was one, and
    /// the comments before it.
    fn before(&mut self, span: Span, level: usize, lines: &mut Vec<Line>) {
        if !self.mine(span) {
            return;
        }
        self.comments_before(span.start, level, lines);
        if self.gap(span.start)
            && !lines.is_empty()
            && lines.last().is_some_and(|line| !line.1.is_empty())
        {
            lines.push((Some(0), String::new()));
        }
        // What is inside it is measured from its start.
        self.last_end = Some(span.start);
    }

    /// After something ending at `span`: a comment on the line it ended,
    /// at the end of the last line written.
    fn after(&mut self, span: Span, lines: &mut [Line]) {
        if !self.mine(span) {
            return;
        }
        self.last_end = Some(self.last_end.unwrap_or(0).max(span.end));
        while let Some(comment) = self.comments.get(self.next) {
            if comment.span.file != self.file {
                self.next += 1;
                continue;
            }
            let (end, start) = (span.end as usize, comment.span.start as usize);
            if start < end || start > self.text.len() || self.text[end..start].contains('\n') {
                break;
            }
            // A comment inside what was written goes before the next.
            if let Some(last) = lines.last_mut() {
                last.1.push(' ');
                last.1.push_str(&comment.text);
            }
            self.last_end = Some(comment.span.end);
            self.next += 1;
            if !comment.text.starts_with("/*") {
                break;
            }
        }
    }

    // ---- items ----

    fn item_into(&mut self, item: &Item, level: usize, lines: &mut Vec<Line>) {
        // What came from another file is its `include`.
        if item.span.file != self.file {
            return;
        }
        self.before(item.span, level, lines);
        let mut mine = self.item(item, level);
        // A specify block's comments are in its text, as written.
        if matches!(item.kind, ItemKind::Specify(_)) {
            while self.comments.get(self.next).is_some_and(|comment| {
                comment.span.file != self.file || comment.span.start < item.span.end
            }) {
                self.next += 1;
            }
        }
        self.after(item.span, &mut mine);
        lines.extend(mine);
    }

    fn attrs(attrs: &Attributes) -> String {
        let mut out = String::new();
        for group in attrs {
            let each: Vec<String> = group
                .iter()
                .map(|attr| match &attr.value {
                    Some(value) => format!("{} = {}", attr.name, expr(value)),
                    None => attr.name.clone(),
                })
                .collect();
            out.push_str(&format!("(* {} *) ", each.join(", ")));
        }
        out
    }

    fn item(&mut self, item: &Item, level: usize) -> Vec<Line> {
        let attrs = Self::attrs(&item.attrs);
        let line = |text: String| vec![(Some(level), format!("{attrs}{text}"))];
        match &item.kind {
            ItemKind::Module(module) => self.module(module, &attrs, level),
            ItemKind::Directive(text) => vec![(None, text.clone())],
            ItemKind::Decl(decl) => line(format!("{};", decl_text(decl))),
            ItemKind::Assign {
                strength,
                delay,
                assigns,
            } => {
                let mut text = String::from("assign ");
                if let Some(strength) = strength {
                    text.push_str(&format!("({}) ", strength.join(", ")));
                }
                if let Some(delay) = delay {
                    text.push_str(&delay_text(delay));
                    text.push(' ');
                }
                let each: Vec<String> = assigns
                    .iter()
                    .map(|(lhs, rhs)| format!("{} = {}", expr(lhs), expr(rhs)))
                    .collect();
                text.push_str(&each.join(", "));
                text.push(';');
                line(text)
            }
            ItemKind::Instance(instance) => self.instance(instance, &attrs, level),
            ItemKind::Gate(gate) => {
                let mut text = gate.keyword.clone();
                if let Some(strength) = &gate.strength {
                    text.push_str(&format!(" ({})", strength.join(", ")));
                }
                if let Some(delay) = &gate.delay {
                    text.push(' ');
                    text.push_str(&delay_text(delay));
                }
                let each: Vec<String> = gate
                    .items
                    .iter()
                    .map(|one| {
                        let mut out = String::new();
                        if let Some(name) = &one.name {
                            out.push_str(&name_text(name));
                            out.push_str(&dims_text(&one.dims));
                            out.push(' ');
                        }
                        let terms: Vec<String> = one.terms.iter().map(expr).collect();
                        out.push_str(&format!("({})", terms.join(", ")));
                        out
                    })
                    .collect();
                text.push(' ');
                text.push_str(&each.join(", "));
                text.push(';');
                line(text)
            }
            ItemKind::Process { keyword, stmt } => {
                // `always @(posedge clk)`: the keyword on the line of what
                // follows it.
                let mut lines = self.stmt(stmt, 0);
                if let Some(first) = lines.first_mut() {
                    first.1 = format!("{attrs}{keyword} {}", first.1);
                }
                indent(&mut lines, level);
                lines
            }
            ItemKind::Task(sub) => self.subroutine("task", sub, &attrs, level),
            ItemKind::Function(sub) => self.subroutine("function", sub, &attrs, level),
            ItemKind::Generate(items) => {
                let mut lines = vec![(Some(level), format!("{attrs}generate"))];
                for inner in items {
                    self.item_into(inner, level + 1, &mut lines);
                }
                self.close(item.span, level + 1, &mut lines);
                lines.push((Some(level), "endgenerate".into()));
                lines
            }
            ItemKind::GenFor {
                genvar,
                var,
                init,
                cond,
                step,
                body,
            } => {
                let step = self.stmt(step, 0);
                let step = step
                    .first()
                    .map(|line| line.1.trim_end_matches(';').to_owned())
                    .unwrap_or_default();
                let head = format!(
                    "{attrs}for ({}{} = {}; {}; {})",
                    if *genvar { "genvar " } else { "" },
                    name_text(var),
                    expr(init),
                    expr(cond),
                    step
                );
                self.gen_body(head, body, level)
            }
            ItemKind::GenIf {
                cond,
                then,
                otherwise,
            } => {
                let head = format!("{attrs}if ({})", expr(cond));
                let mut lines = self.gen_body(head, then, level);
                if let Some(otherwise) = otherwise {
                    let rest = match &**otherwise {
                        GenBody::Item(inner) if matches!(inner.kind, ItemKind::GenIf { .. }) => {
                            let mut rest = self.item(inner, level);
                            if let Some(first) = rest.first_mut() {
                                first.1 = format!("else {}", first.1);
                            }
                            rest
                        }
                        _ => self.gen_body("else".into(), otherwise, level),
                    };
                    attach_else(&mut lines, rest);
                }
                lines
            }
            ItemKind::GenCase {
                keyword,
                expr: subject,
                items,
            } => {
                let mut lines =
                    vec![(Some(level), format!("{attrs}{keyword} ({})", expr(subject)))];
                for (exprs, body) in items {
                    let head = if exprs.is_empty() {
                        "default:".to_owned()
                    } else {
                        format!("{}:", list(exprs))
                    };
                    lines.extend(self.gen_body(head, body, level + 1));
                }
                lines.push((Some(level), "endcase".into()));
                lines
            }
            ItemKind::GenBlock(block) => {
                let mut lines = self.gen_block(String::new(), block, level);
                if let Some(first) = lines.first_mut() {
                    first.1 = format!("{attrs}{}", first.1);
                }
                lines
            }
            ItemKind::Defparam(assigns) => {
                let each: Vec<String> = assigns
                    .iter()
                    .map(|(lhs, rhs)| format!("{} = {}", expr(lhs), expr(rhs)))
                    .collect();
                line(format!("defparam {};", each.join(", ")))
            }
            ItemKind::Specify(text) => {
                let mut lines = vec![(Some(level), format!("{attrs}specify"))];
                let inner = text.trim_matches('\n');
                if !inner.trim().is_empty() {
                    lines.push((None, inner.trim_end().to_owned()));
                }
                lines.push((Some(level), "endspecify".into()));
                lines
            }
            ItemKind::Typedef { ty, name, dims } => line(format!(
                "typedef {} {}{};",
                type_text(ty),
                name_text(name),
                dims_text(dims)
            )),
            ItemKind::Call(call) => line(format!("{};", expr(call))),
            ItemKind::Empty => line(";".into()),
        }
    }

    /// Comments left inside something ending at `span`, before its end.
    fn close(&mut self, span: Span, level: usize, lines: &mut Vec<Line>) {
        if self.mine(span) {
            // The end keyword's own place: comments before it.
            let end = span.end.saturating_sub(1);
            self.comments_before(end, level, lines);
        }
    }

    fn gen_block(&mut self, head: String, block: &GenBlock, level: usize) -> Vec<Line> {
        let mut first = head;
        if let Some(prefix) = &block.prefix {
            first.push_str(&format!("{} : ", name_text(prefix)));
        }
        first.push_str("begin");
        if let Some(label) = &block.label {
            first.push_str(&format!(" : {}", name_text(label)));
        }
        let mut lines = vec![(Some(level), first)];
        self.last_end = None;
        for item in &block.items {
            self.item_into(item, level + 1, &mut lines);
        }
        self.close(block.span, level + 1, &mut lines);
        let mut end = String::from("end");
        if let Some(label) = &block.end_label {
            end.push_str(&format!(" : {}", name_text(label)));
        }
        lines.push((Some(level), end));
        lines
    }

    fn gen_body(&mut self, head: String, body: &GenBody, level: usize) -> Vec<Line> {
        match body {
            GenBody::Block(block) => self.gen_block(format!("{head} "), block, level),
            GenBody::Item(item) => {
                let mut lines = vec![(Some(level), head)];
                self.item_into(item, level + 1, &mut lines);
                lines
            }
        }
    }

    fn module(&mut self, module: &Module, attrs: &str, level: usize) -> Vec<Line> {
        let mut head = format!("{attrs}{} {}", module.keyword, name_text(&module.name));
        let mut lines = Vec::new();
        if let Some(params) = &module.params {
            let each: Vec<String> = params.iter().map(decl_text).collect();
            let inline = format!(" #({})", each.join(", "));
            if head.len() + inline.len() <= WIDE {
                head.push_str(&inline);
            } else {
                lines.push((Some(level), format!("{head} #(")));
                for (at, param) in each.iter().enumerate() {
                    let comma = if at + 1 < each.len() { "," } else { "" };
                    lines.push((Some(level + 1), format!("{param}{comma}")));
                }
                head = ")".into();
            }
        }
        match &module.ports {
            Ports::None => {
                lines.push((Some(level), format!("{head};")));
            }
            Ports::Dots => {
                lines.push((Some(level), format!("{head} (...);")));
            }
            Ports::Old(conns) => {
                let each: Vec<String> = conns.iter().map(conn_text).collect();
                lines.push((Some(level), format!("{head} ({});", each.join(", "))));
            }
            Ports::Ansi(ports) => {
                let mut each: Vec<String> = ports.iter().map(port_text).collect();
                if module.trailing_comma {
                    each.push(String::new());
                }
                let inline = format!("{head} ({});", each.join(", ").trim_end());
                let commented = ports.iter().any(|port| self.comment_within(port.span));
                if inline.len() <= WIDE && !commented && ports.len() <= 4 {
                    lines.push((Some(level), inline));
                } else if ports.is_empty() {
                    lines.push((Some(level), format!("{head} ();")));
                } else {
                    lines.push((Some(level), format!("{head} (")));
                    for (at, (port, text)) in ports.iter().zip(&each).enumerate() {
                        self.before(port.span, level + 1, &mut lines);
                        let comma = if at + 1 < ports.len() || module.trailing_comma {
                            ","
                        } else {
                            ""
                        };
                        let mut mine = vec![(Some(level + 1), format!("{text}{comma}"))];
                        self.after_comma(port.span, &mut mine);
                        lines.extend(mine);
                    }
                    lines.push((Some(level), ");".into()));
                }
            }
        }
        for item in &module.items {
            self.item_into(item, level + 1, &mut lines);
        }
        let mut end = String::from("endmodule");
        if let Some(label) = &module.end_label {
            end.push_str(&format!(" : {}", name_text(label)));
        }
        lines.push((Some(level), end));
        lines
    }

    /// Whether a comment follows `span` on its line, or lies before it
    /// since the last thing written: a list is then broken a line each.
    fn comment_within(&self, span: Span) -> bool {
        if !self.mine(span) {
            return false;
        }
        self.comments[self.next..].iter().any(|comment| {
            comment.span.file == self.file && comment.span.start >= self.last_end.unwrap_or(0) && {
                let end = span.end as usize;
                let start = comment.span.start as usize;
                start < end || (start <= self.text.len() && !self.text[end..start].contains('\n'))
            }
        })
    }

    /// As `after`, past a comma that follows `span`.
    fn after_comma(&mut self, span: Span, lines: &mut [Line]) {
        let mut end = span.end as usize;
        let rest = &self.text[end.min(self.text.len())..];
        let skipped = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        if rest[skipped..].starts_with(',') {
            end += skipped + 1;
        }
        self.after(
            Span {
                end: end as u32,
                ..span
            },
            lines,
        );
    }

    fn instance(&mut self, instance: &Instance, attrs: &str, level: usize) -> Vec<Line> {
        let mut head = format!("{attrs}{}", name_text(&instance.module));
        if let Some(params) = &instance.params {
            let each: Vec<String> = params.iter().map(conn_text).collect();
            head.push_str(&format!(" #({})", each.join(", ")));
        }
        let mut lines = Vec::new();
        let count = instance.items.len();
        for (at, one) in instance.items.iter().enumerate() {
            let each: Vec<String> = one.conns.iter().map(conn_text).collect();
            let end = if at + 1 < count { "," } else { ";" };
            let first = if at == 0 {
                format!("{head} ")
            } else {
                String::new()
            };
            let name = format!("{}{}", name_text(&one.name), dims_text(&one.dims));
            let inline = format!("{first}{name} ({}){end}", each.join(", "));
            let inner = if at == 0 { level } else { level + 1 };
            if inline.len() + 2 * inner <= WIDE || each.is_empty() {
                lines.push((Some(inner), inline));
            } else {
                lines.push((Some(inner), format!("{first}{name} (")));
                for (number, conn) in each.iter().enumerate() {
                    let comma = if number + 1 < each.len() { "," } else { "" };
                    lines.push((Some(inner + 1), format!("{conn}{comma}")));
                }
                lines.push((Some(inner), format!("){end}")));
            }
        }
        lines
    }

    fn subroutine(
        &mut self,
        keyword: &str,
        sub: &Subroutine,
        attrs: &str,
        level: usize,
    ) -> Vec<Line> {
        let mut head = format!("{attrs}{keyword}");
        if let Some(lifetime) = &sub.lifetime {
            head.push_str(&format!(" {lifetime}"));
        }
        let ty = type_text(&sub.ty);
        if !ty.is_empty() {
            head.push_str(&format!(" {ty}"));
        }
        head.push_str(&format!(" {}", name_text(&sub.name)));
        if let Some(ports) = &sub.ports {
            let each: Vec<String> = ports.iter().map(port_text).collect();
            head.push_str(&format!("({})", each.join(", ")));
        }
        head.push(';');
        let mut lines = vec![(Some(level), head)];
        self.last_end = None;
        for decl in &sub.decls {
            self.item_into(decl, level + 1, &mut lines);
        }
        for stmt in &sub.body {
            self.stmt_into(stmt, level + 1, &mut lines);
        }
        let mut end = format!("end{keyword}");
        if let Some(label) = &sub.end_label {
            end.push_str(&format!(" : {}", name_text(label)));
        }
        lines.push((Some(level), end));
        lines
    }

    // ---- statements ----

    fn stmt_into(&mut self, stmt: &Stmt, level: usize, lines: &mut Vec<Line>) {
        if stmt.span.file != self.file && !matches!(stmt.kind, StmtKind::Directive(_)) {
            // From an included file: its `include stands for it.
            if stmt.span.file > self.file {
                return;
            }
        }
        self.before(stmt.span, level, lines);
        let mut mine = self.stmt(stmt, level);
        self.after(stmt.span, &mut mine);
        lines.extend(mine);
    }

    /// A body after a head (`if (c)`, `#5`, `always`): `begin` on the
    /// head's line; a statement of one line there too if `same`, or else
    /// on the next line, a level in.
    fn body(&mut self, head: String, body: Option<&Stmt>, same: bool, level: usize) -> Vec<Line> {
        let Some(body) = body else {
            return vec![(Some(level), format!("{head};"))];
        };
        let mut inner = Vec::new();
        self.stmt_into_body(body, &mut inner);
        let mut lines = joined(head, inner, same);
        indent(&mut lines, level);
        lines
    }

    fn stmt_into_body(&mut self, stmt: &Stmt, lines: &mut Vec<Line>) {
        // Comments before a body stay before its head; only its own
        // follow it.
        let mut mine = self.stmt(stmt, 0);
        self.nested_after(stmt.span, &mut mine);
        lines.extend(mine);
    }

    /// A comment at the end of a statement inside another stays with it
    /// if the other goes on past its line; else it is the other's.
    fn nested_after(&mut self, span: Span, lines: &mut [Line]) {
        let (end, outer) = (span.end as usize, self.parent_end as usize);
        if self.mine(span)
            && end < outer
            && outer <= self.text.len()
            && self.text[end..outer].contains('\n')
        {
            self.after(span, lines);
        }
    }

    fn stmt(&mut self, stmt: &Stmt, level: usize) -> Vec<Line> {
        let outer = self.parent_end;
        if self.mine(stmt.span) {
            self.parent_end = stmt.span.end;
        }
        let lines = self.stmt_lines(stmt, level);
        self.parent_end = outer;
        lines
    }

    fn stmt_lines(&mut self, stmt: &Stmt, level: usize) -> Vec<Line> {
        let attrs = Self::attrs(&stmt.attrs);
        let line = |text: String| vec![(Some(level), format!("{attrs}{text}"))];
        match &stmt.kind {
            StmtKind::Block {
                keyword,
                label,
                prefix,
                decls,
                stmts,
                end,
                end_label,
            } => {
                let mut first = attrs.clone();
                if let Some(prefix) = prefix {
                    first.push_str(&format!("{} : ", name_text(prefix)));
                }
                first.push_str(keyword);
                if let Some(label) = label {
                    first.push_str(&format!(" : {}", name_text(label)));
                }
                let mut lines = vec![(Some(level), first)];
                // No empty line after `begin`.
                self.last_end = None;
                for decl in decls {
                    self.item_into(decl, level + 1, &mut lines);
                }
                for inner in stmts {
                    self.stmt_into(inner, level + 1, &mut lines);
                }
                self.close(stmt.span, level + 1, &mut lines);
                let mut last = end.clone();
                if let Some(label) = end_label {
                    last.push_str(&format!(" : {}", name_text(label)));
                }
                lines.push((Some(level), last));
                lines
            }
            StmtKind::Assign {
                lhs,
                op,
                timing,
                rhs,
            } => {
                let timing = timing
                    .as_ref()
                    .map(|timing| format!("{} ", timing_text(timing)))
                    .unwrap_or_default();
                line(format!("{} {op} {timing}{};", expr(lhs), expr(rhs)))
            }
            StmtKind::Step { target, op, prefix } => {
                if *prefix {
                    line(format!("{op}{};", expr(target)))
                } else {
                    line(format!("{}{op};", expr(target)))
                }
            }
            StmtKind::If {
                check,
                cond,
                then,
                otherwise,
            } => {
                let check = check
                    .as_ref()
                    .map(|word| format!("{word} "))
                    .unwrap_or_default();
                let head = format!("{attrs}{check}if ({})", expr(cond));
                let mut lines = self.body(head, then.as_deref(), false, level);
                if let Some(otherwise) = otherwise {
                    let rest = match otherwise.as_deref() {
                        Some(
                            inner @ Stmt {
                                kind: StmtKind::If { .. },
                                attrs,
                                ..
                            },
                        ) if attrs.is_empty() => {
                            let mut rest = self.stmt(inner, level);
                            self.nested_after(inner.span, &mut rest);
                            if let Some(first) = rest.first_mut() {
                                first.1 = format!("else {}", first.1);
                            }
                            rest
                        }
                        other => self.body("else".into(), other, false, level),
                    };
                    attach_else(&mut lines, rest);
                }
                lines
            }
            StmtKind::Case {
                check,
                keyword,
                expr: subject,
                items,
            } => {
                let check = check
                    .as_ref()
                    .map(|word| format!("{word} "))
                    .unwrap_or_default();
                let mut lines = vec![(
                    Some(level),
                    format!("{attrs}{check}{keyword} ({})", expr(subject)),
                )];
                for item in items {
                    let head = if item.exprs.is_empty() {
                        if item.colon {
                            "default:".to_owned()
                        } else {
                            "default".to_owned()
                        }
                    } else {
                        format!("{}:", list(&item.exprs))
                    };
                    if let Some(stmt) = &item.stmt {
                        self.before(stmt.span, level + 1, &mut lines);
                    }
                    let body = self.body(head, item.stmt.as_ref(), true, level + 1);
                    lines.extend(body);
                }
                self.close(stmt.span, level + 1, &mut lines);
                lines.push((Some(level), "endcase".into()));
                lines
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                let init: Vec<String> = init.iter().map(|part| self.part(part)).collect();
                let step: Vec<String> = step.iter().map(|part| self.part(part)).collect();
                let cond = cond.as_ref().map(expr).unwrap_or_default();
                let head = format!(
                    "{attrs}for ({}; {cond}; {})",
                    init.join(", "),
                    step.join(", ")
                );
                self.body(head, body.as_deref(), false, level)
            }
            StmtKind::While { cond, body } => {
                let head = format!("{attrs}while ({})", expr(cond));
                self.body(head, body.as_deref(), false, level)
            }
            StmtKind::DoWhile { body, cond } => {
                let mut lines = self.body(format!("{attrs}do"), body.as_deref(), false, level);
                let tail = format!("while ({});", expr(cond));
                match lines.last_mut() {
                    Some(last) if last.1.starts_with("end") && last.0 == Some(level) => {
                        last.1.push(' ');
                        last.1.push_str(&tail);
                    }
                    _ => lines.push((Some(level), tail)),
                }
                lines
            }
            StmtKind::Repeat { count, body } => {
                let head = format!("{attrs}repeat ({})", expr(count));
                self.body(head, body.as_deref(), false, level)
            }
            StmtKind::Forever(body) => {
                self.body(format!("{attrs}forever"), body.as_deref(), false, level)
            }
            StmtKind::Timed { timing, stmt: body } => {
                let head = format!("{attrs}{}", timing_text(timing));
                self.body(head, body.as_deref(), true, level)
            }
            StmtKind::Wait { cond, stmt: body } => {
                let head = format!("{attrs}wait ({})", expr(cond));
                self.body(head, body.as_deref(), true, level)
            }
            StmtKind::Call(call) => line(format!("{};", expr(call))),
            StmtKind::Disable(target) => line(format!("disable {};", expr(target))),
            StmtKind::Trigger(target) => line(format!("-> {};", expr(target))),
            StmtKind::Procedural { keyword, lhs, rhs } => match rhs {
                Some(rhs) => line(format!("{keyword} {} = {};", expr(lhs), expr(rhs))),
                None => line(format!("{keyword} {};", expr(lhs))),
            },
            StmtKind::Return(value) => match value {
                Some(value) => line(format!("return {};", expr(value))),
                None => line("return;".into()),
            },
            StmtKind::Break => line("break;".into()),
            StmtKind::Continue => line("continue;".into()),
            StmtKind::Decl(decl) => line(format!("{};", decl_text(decl))),
            StmtKind::Directive(text) => vec![(None, text.clone())],
            StmtKind::Empty => line(";".into()),
        }
    }

    /// A part of a `for`'s head: an assignment or declaration, no `;`.
    fn part(&mut self, stmt: &Stmt) -> String {
        match &stmt.kind {
            StmtKind::Decl(decl) => decl_text(decl),
            _ => self
                .stmt(stmt, 0)
                .first()
                .map(|line| line.1.trim_end_matches(';').to_owned())
                .unwrap_or_default(),
        }
    }
}

/// A head and its body's lines: `begin` (or a one-line body, if `same`)
/// on the head's line, else the body a level in.
fn joined(head: String, mut body: Vec<Line>, same: bool) -> Vec<Line> {
    let opens_block = body.first().is_some_and(|line| {
        let text = line.1.as_str();
        let words: Vec<&str> = text.split_whitespace().collect();
        matches!(words.first(), Some(&"begin") | Some(&"fork"))
            || (words.get(1) == Some(&":")
                && matches!(words.get(2), Some(&"begin") | Some(&"fork")))
    });
    if body.is_empty() {
        return vec![(Some(0), format!("{head};"))];
    }
    if opens_block || (same && body.len() == 1 && body[0].0.is_some()) {
        let first = body.remove(0);
        let mut lines = vec![(Some(0), format!("{head} {}", first.1))];
        lines.extend(body);
        return lines;
    }
    let mut lines = vec![(Some(0), head)];
    indent(&mut body, 1);
    lines.extend(body);
    lines
}

fn indent(lines: &mut [Line], by: usize) {
    for line in lines {
        if let Some(level) = &mut line.0 {
            *level += by;
        }
    }
}

/// `else ...` after an `if`'s lines: on the line of its `end`, if it
/// ended so.
fn attach_else(lines: &mut Vec<Line>, mut rest: Vec<Line>) {
    let level = lines.first().and_then(|line| line.0);
    let ends_block = lines.last().is_some_and(|last| {
        last.0 == level
            && (last.1 == "end" || last.1.starts_with("end :") || last.1.starts_with("end //"))
    }) && lines.len() > 1;
    if ends_block && !lines.last().unwrap().1.contains("//") {
        let first = rest.remove(0);
        lines.last_mut().unwrap().1.push(' ');
        lines.last_mut().unwrap().1.push_str(&first.1);
    } else {
        let first = rest.remove(0);
        lines.push(first);
    }
    lines.extend(rest);
}

// ---- pieces as text ----

pub fn name_text(name: &str) -> String {
    if name.starts_with('\\') {
        format!("{name} ")
    } else {
        name.to_owned()
    }
}

fn dims_text(dims: &[Dim]) -> String {
    dims.iter()
        .map(|dim| match dim {
            Dim::Range(msb, lsb) => format!("[{}:{}]", compact(msb), compact(lsb)),
            Dim::Size(size) => format!("[{}]", compact(size)),
        })
        .collect()
}

/// An expression in brackets: arithmetic without spaces, `WIDTH-1`.
fn compact(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Binary(left, op, right)
            if matches!(op.as_str(), "+" | "-" | "*" | "/" | "%" | "**") =>
        {
            let power = binding(op).unwrap_or(0);
            let left_text = if tightness(left) < power {
                format!("({})", compact(left))
            } else {
                compact(left)
            };
            let right_text = if tightness(right) <= power {
                format!("({})", compact(right))
            } else {
                compact(right)
            };
            // `a- -b`, not `a--b`.
            if right_text.starts_with(['+', '-', '~', '!', '&', '|', '^', '*']) {
                format!("{left_text}{op} {right_text}")
            } else {
                format!("{left_text}{op}{right_text}")
            }
        }
        _ => expr(e),
    }
}

pub fn type_text(ty: &DataType) -> String {
    let mut parts = Vec::new();
    if let Some(keyword) = &ty.keyword {
        parts.push(name_text(keyword));
    }
    if let Some(enumeration) = &ty.enumeration {
        let base = type_text(&enumeration.base);
        let members: Vec<String> = enumeration
            .members
            .iter()
            .map(|(name, dim, value)| {
                let mut out = name_text(name);
                if let Some(dim) = dim {
                    out.push_str(&dims_text(std::slice::from_ref(dim)));
                }
                if let Some(value) = value {
                    out.push_str(&format!(" = {}", expr(value)));
                }
                out
            })
            .collect();
        if base.is_empty() {
            parts.push(format!("enum {{{}}}", members.join(", ")));
        } else {
            parts.push(format!("enum {base} {{{}}}", members.join(", ")));
        }
    }
    if let Some(signing) = &ty.signing {
        parts.push(signing.clone());
    }
    if !ty.packed.is_empty() {
        parts.push(dims_text(&ty.packed));
    }
    parts.join(" ")
}

fn declarators(names: &[Declarator]) -> String {
    let each: Vec<String> = names
        .iter()
        .map(|one| {
            let mut out = format!("{}{}", name_text(&one.name), dims_text(&one.dims));
            if let Some(init) = &one.init {
                out.push_str(&format!(" = {}", expr(init)));
            }
            out
        })
        .collect();
    each.join(", ")
}

pub fn decl_text(decl: &Decl) -> String {
    let mut parts: Vec<String> = Vec::new();
    let names = match &decl.kind {
        DeclKind::Port {
            dir,
            net,
            ty,
            names,
        } => {
            parts.push(dir.clone());
            parts.extend(net.clone());
            parts.push(type_text(ty));
            declarators(names)
        }
        DeclKind::Net {
            keyword,
            strength,
            spread,
            ty,
            delay,
            names,
        } => {
            parts.push(keyword.clone());
            if let Some(strength) = strength {
                parts.push(format!("({})", strength.join(", ")));
            }
            parts.extend(spread.clone());
            parts.push(type_text(ty));
            if let Some(delay) = delay {
                parts.push(delay_text(delay));
            }
            declarators(names)
        }
        DeclKind::Var { var, ty, names } => {
            if *var {
                parts.push("var".into());
            }
            parts.push(type_text(ty));
            declarators(names)
        }
        DeclKind::Param { keyword, ty, names } => {
            parts.extend(keyword.clone());
            parts.push(type_text(ty));
            declarators(names)
        }
        DeclKind::Genvar(names) => {
            parts.push("genvar".into());
            names
                .iter()
                .map(|name| name_text(name))
                .collect::<Vec<_>>()
                .join(", ")
        }
        DeclKind::Event(names) => {
            parts.push("event".into());
            declarators(names)
        }
    };
    parts.retain(|part| !part.is_empty());
    parts.push(names);
    parts.join(" ")
}

fn port_text(port: &AnsiPort) -> String {
    let mut parts: Vec<String> = Vec::new();
    let attrs = Writer::attrs(&port.attrs);
    if !attrs.is_empty() {
        parts.push(attrs.trim_end().to_owned());
    }
    parts.extend(port.dir.clone());
    parts.extend(port.net.clone());
    parts.push(type_text(&port.ty));
    let mut name = format!("{}{}", name_text(&port.name), dims_text(&port.dims));
    if let Some(default) = &port.default {
        name.push_str(&format!(" = {}", expr(default)));
    }
    parts.push(name);
    parts.retain(|part| !part.is_empty());
    parts.join(" ")
}

fn conn_text(conn: &Conn) -> String {
    let attrs = Writer::attrs(&conn.attrs);
    if conn.star {
        return format!("{attrs}.*");
    }
    match (&conn.name, &conn.expr) {
        (Some(name), _) if conn.bare => format!("{attrs}.{}", name_text(name)),
        (Some(name), Some(value)) => format!("{attrs}.{}({})", name_text(name), expr(value)),
        (Some(name), None) => format!("{attrs}.{}()", name_text(name)),
        (None, Some(value)) => format!("{attrs}{}", expr(value)),
        (None, None) => attrs,
    }
}

fn delay_text(delay: &Delay) -> String {
    if delay.parens {
        format!("#({})", list(&delay.values))
    } else {
        format!("#{}", list(&delay.values))
    }
}

fn timing_text(timing: &Timing) -> String {
    match timing {
        Timing::Delay(delay) => delay_text(delay),
        Timing::Event(event) => event_text(event),
        Timing::Repeat(count, event) => format!("repeat ({}) {}", expr(count), event_text(event)),
    }
}

fn event_text(event: &Event) -> String {
    match event {
        Event::Star { parens: false } => "@*".into(),
        Event::Star { parens: true } => "@(*)".into(),
        Event::Name(name) => format!("@{}", expr(name)),
        Event::List(items) => {
            let mut out = String::from("@(");
            for item in items {
                if let Some(before) = &item.before {
                    if before == "," {
                        out.push_str(", ");
                    } else {
                        out.push_str(&format!(" {before} "));
                    }
                }
                if let Some(edge) = &item.edge {
                    out.push_str(edge);
                    out.push(' ');
                }
                out.push_str(&expr(&item.expr));
            }
            out.push(')');
            out
        }
    }
}

fn list(exprs: &[Expr]) -> String {
    exprs.iter().map(expr).collect::<Vec<_>>().join(", ")
}

fn args(args: &[Option<Expr>]) -> String {
    args.iter()
        .map(|arg| arg.as_ref().map(expr).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(", ")
}

/// How tightly an expression binds as an operand: a primary the most.
fn tightness(e: &Expr) -> u8 {
    match &e.kind {
        ExprKind::Binary(_, op, _) => binding(op).unwrap_or(0),
        ExprKind::Ternary(..) => 1,
        ExprKind::Unary(..) => 13,
        _ => 14,
    }
}

/// An expression as text.
pub fn expr(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Number(text) | ExprKind::Real(text) | ExprKind::Str(text) => text.clone(),
        ExprKind::Name(name) => name_text(name),
        ExprKind::Keyword(word) => word.clone(),
        ExprKind::System(name, call) => match call {
            Some(given) => format!("{name}({})", args(given)),
            None => name.clone(),
        },
        ExprKind::Call(name, given) => format!("{}({})", expr(name), args(given)),
        ExprKind::Member(base, name) => format!("{}.{}", expr(base), name_text(name)),
        ExprKind::Index(base, index) => format!("{}[{}]", expr(base), compact(index)),
        ExprKind::Range(base, op, first, second) => {
            if op == ":" {
                format!("{}[{}:{}]", expr(base), compact(first), compact(second))
            } else {
                format!(
                    "{}[{} {op} {}]",
                    expr(base),
                    compact(first),
                    compact(second)
                )
            }
        }
        ExprKind::Unary(op, inner) => {
            let text = expr(inner);
            let needs_parens = tightness(inner) < 13;
            let text = if needs_parens {
                format!("({text})")
            } else {
                text
            };
            // Two operators would read as one: `- -a`, `~ &a`.
            if matches!(inner.kind, ExprKind::Unary(..)) {
                format!("{op} {text}")
            } else {
                format!("{op}{text}")
            }
        }
        ExprKind::Binary(left, op, right) => {
            let power = binding(op).unwrap_or(0);
            let left_text = if tightness(left) < power {
                format!("({})", expr(left))
            } else {
                expr(left)
            };
            let right_text = if tightness(right) <= power {
                format!("({})", expr(right))
            } else {
                expr(right)
            };
            format!("{left_text} {op} {right_text}")
        }
        ExprKind::Ternary(cond, yes, no) => {
            let cond_text = if tightness(cond) <= 1 {
                format!("({})", expr(cond))
            } else {
                expr(cond)
            };
            format!("{cond_text} ? {} : {}", expr(yes), expr(no))
        }
        ExprKind::Concat(items) => format!("{{{}}}", list(items)),
        ExprKind::Repeat(count, items) => format!("{{{}{{{}}}}}", expr(count), list(items)),
        ExprKind::Paren(inner) => format!("({})", expr(inner)),
        ExprKind::MinTypMax(min, typ, max) => format!("{}:{}:{}", expr(min), expr(typ), expr(max)),
        ExprKind::Cast(ty, inner) => format!("{}'({})", expr(ty), expr(inner)),
        ExprKind::Sized(size, number) => format!("{}{number}", expr(size)),
        ExprKind::Attributed(attrs, inner) => format!("{}{}", Writer::attrs(attrs), expr(inner)),
        ExprKind::Pattern(items) => {
            let each: Vec<String> = items
                .iter()
                .map(|(key, value)| match key {
                    Some(key) => format!("{}: {}", expr(key), expr(value)),
                    None => expr(value),
                })
                .collect();
            format!("'{{{}}}", each.join(", "))
        }
    }
}
