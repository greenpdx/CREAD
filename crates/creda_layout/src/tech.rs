//! What a process draws with: each GDS layer's name, colours and fill
//! pattern, the stack its solid layers sit in, and the layer standard
//! cells mark their own box with. sky130's is built in. Any other process
//! is read from its KLayout layer properties (a `.lyp`) and its stack,
//! written as text. A process with neither is still drawn: its layers in
//! colours of their own, and flat, with no heights for 3D.

use std::collections::{BTreeMap, HashMap};

use crate::{Spec, sky130, stack};

/// How a layer is drawn: its name, fill and frame (0xRRGGBB), and its
/// fill's pattern, a place in the process's patterns.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub name: String,
    pub fill: u32,
    pub frame: u32,
    pub pattern: usize,
}

/// A process: its layers' looks, their fills' patterns, and its stack.
#[derive(Clone, Debug)]
pub struct Tech {
    /// What it is, as a run names its PDK (`sky130A`), or as given.
    pub pdk: String,
    layers: BTreeMap<Spec, Look>,
    /// Rows of 16, `*` drawn: the first blank, the second solid.
    patterns: Vec<Vec<String>>,
    /// The solid layers: bottom and thickness, in microns.
    stack: BTreeMap<Spec, (f64, f64)>,
    /// The layer standard cells mark their box with, if the process has one.
    pub cell_area: Option<Spec>,
}

const BLANK: usize = 0;
const SOLID: usize = 1;
/// Of a layer the process does not name.
const DOTTED: usize = 2;

fn rows(drawn: impl Fn(usize, usize) -> bool) -> Vec<String> {
    (0..16)
        .map(|y| {
            (0..16)
                .map(|x| if drawn(x, y) { '*' } else { '.' })
                .collect()
        })
        .collect()
}

/// KLayout's own fill patterns (`I<n>` in a `.lyp`), near enough: solid,
/// hollow, dotted; hatched left, right and across, more or less densely.
fn klayout(n: usize) -> Vec<String> {
    let left = |x: usize, y: usize, every: usize, wide: usize| (x + y) % every < wide;
    let right = |x: usize, y: usize, every: usize, wide: usize| (x + 16 - y) % every < wide;
    match n {
        0 => rows(|_, _| true),
        1 => rows(|_, _| false),
        2 => rows(|x, y| (x + y) % 2 == 0),
        3 => rows(|x, y| x % 4 == 0 && y % 4 == 0),
        4 => rows(|x, y| left(x, y, 4, 1)),
        5 => rows(|x, y| left(x, y, 8, 1)),
        6 => rows(|x, y| left(x, y, 4, 2)),
        7 => rows(|x, y| left(x, y, 8, 2)),
        8 => rows(|x, y| right(x, y, 4, 1)),
        9 => rows(|x, y| right(x, y, 8, 1)),
        10 => rows(|x, y| right(x, y, 4, 2)),
        11 => rows(|x, y| right(x, y, 8, 2)),
        12 => rows(|x, y| left(x, y, 4, 1) || right(x, y, 4, 1)),
        13 => rows(|x, y| left(x, y, 8, 1) || right(x, y, 8, 1)),
        14 => rows(|x, y| x % 4 == 0 || y % 4 == 0),
        15 => rows(|x, y| x % 8 == 0 || y % 8 == 0),
        _ => rows(|x, y| x % 4 == 0 && y % 2 == 0),
    }
}

fn first_patterns() -> Vec<Vec<String>> {
    vec![klayout(1), klayout(0), klayout(3)]
}

/// A colour of its own for a layer the process does not name.
pub fn made_up(spec: Spec) -> u32 {
    let hash = (u32::from(spec.0).wrapping_mul(2_654_435_761)
        ^ u32::from(spec.1).wrapping_mul(40_503))
        >> 8;
    0x40_40_40 | (hash & 0xbf_bf_bf)
}

/// `22/0` or `COMP 22/0@1`: the first layer and datatype in it.
fn spec_in(text: &str) -> Option<Spec> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '/'))
        .find_map(|word| {
            let (layer, datatype) = word.split_once('/')?;
            Some((layer.parse().ok()?, datatype.parse().ok()?))
        })
}

/// The part of a name before its purpose: `met1` of `met1.pin`, `Metal1`
/// of `Metal1_Label`.
fn stem(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    for purpose in ["_label", "_pin", "_text", ".label", ".pin", ".text"] {
        if let Some(at) = lower.rfind(purpose) {
            return &name[..at];
        }
    }
    name.split('.').next().unwrap_or(name)
}

fn marks_a_pin(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["pin", "label", "text"]
        .iter()
        .any(|word| lower.contains(word))
}

impl Tech {
    /// A process nothing is known of: every layer in colours of its own,
    /// dotted, and flat.
    pub fn generic(pdk: &str) -> Self {
        Self {
            pdk: pdk.to_owned(),
            layers: BTreeMap::new(),
            patterns: first_patterns(),
            stack: BTreeMap::new(),
            cell_area: None,
        }
    }

    /// sky130, built in: its layers as open_pdks' `sky130.lyp` has them,
    /// and its stack as magic extracts it.
    pub fn sky130(pdk: &str) -> Self {
        Self {
            pdk: pdk.to_owned(),
            layers: sky130::LAYERS
                .iter()
                .map(|&(layer, datatype, name, fill, frame, pattern)| {
                    let look = Look {
                        name: name.to_owned(),
                        fill,
                        frame,
                        pattern: usize::from(pattern),
                    };
                    ((layer, datatype), look)
                })
                .collect(),
            patterns: sky130::PATTERNS
                .iter()
                .map(|(_, rows)| rows.iter().map(|&row| row.to_owned()).collect())
                .collect(),
            stack: stack::SKY130
                .iter()
                .map(|&(layer, datatype, z, thickness)| ((layer, datatype), (z, thickness)))
                .collect(),
            cell_area: Some((81, 4)),
        }
    }

    /// The process a run names: sky130's built in, any other knowing
    /// nothing until its files are read.
    pub fn for_pdk(pdk: &str) -> Self {
        if pdk.is_empty() || pdk.starts_with("sky130") {
            Self::sky130(if pdk.is_empty() { "sky130A" } else { pdk })
        } else {
            Self::generic(pdk)
        }
    }

    /// Whether anything is known of its layers or its stack.
    pub fn is_known(&self) -> bool {
        !self.layers.is_empty() || !self.stack.is_empty()
    }

    /// Whether it has a stack, to be shown in 3D.
    pub fn has_stack(&self) -> bool {
        !self.stack.is_empty()
    }

    /// A layer's look, if the process names it.
    pub fn layer(&self, spec: Spec) -> Option<&Look> {
        self.layers.get(&spec)
    }

    /// A layer's look, made up if the process does not name it.
    pub fn look(&self, spec: Spec) -> Look {
        self.layer(spec).cloned().unwrap_or_else(|| Look {
            name: String::new(),
            fill: made_up(spec),
            frame: made_up(spec),
            pattern: DOTTED,
        })
    }

    /// A fill pattern's rows, `*` drawn; solid if there is no such pattern.
    pub fn pattern(&self, at: usize) -> &[String] {
        self.patterns.get(at).unwrap_or(&self.patterns[SOLID])
    }

    /// The layer with a name, the first if more than one has it.
    pub fn named(&self, name: &str) -> Option<Spec> {
        self.layers
            .iter()
            .find(|(_, look)| look.name == name)
            .map(|(&spec, _)| spec)
    }

    /// A layer's bottom and thickness, in microns: a solid's; or a pin's
    /// or label's, a sheet (thickness nought) on the top of the solid it
    /// marks: the one whose name it shares (`met1` of `met1.pin`), or
    /// failing that the only one on its GDS layer.
    pub fn height(&self, spec: Spec) -> Option<(f64, f64)> {
        if let Some(&found) = self.stack.get(&spec) {
            return Some(found);
        }
        let name = &self.layer(spec)?.name;
        if !marks_a_pin(name) {
            return None;
        }
        let named = self.stack.keys().copied().find(|&other| {
            self.layer(other)
                .is_some_and(|look| stem(&look.name) == stem(name))
        });
        let under = match named {
            Some(found) => found,
            None => {
                let on_it: Vec<Spec> = self
                    .stack
                    .keys()
                    .copied()
                    .filter(|other| other.0 == spec.0)
                    .collect();
                match on_it[..] {
                    [only] => only,
                    _ => return None,
                }
            }
        };
        let (z, thickness) = self.stack[&under];
        Some((z + thickness, 0.0))
    }

    /// Its layers read from a KLayout `.lyp`: each layer's name (or, with
    /// none, the name its source gives), fill and frame colours, and fill
    /// pattern, KLayout's own or the file's. What it said before of its
    /// layers is gone.
    pub fn read_lyp(&mut self, text: &str) -> Result<(), String> {
        let found = Lyp::read(text)?;
        if found.rows.is_empty() {
            return Err("no layers in the .lyp".to_owned());
        }
        let mut patterns = first_patterns();
        let mut placed: HashMap<String, usize> =
            HashMap::from([("I0".to_owned(), SOLID), ("I1".to_owned(), BLANK)]);
        let mut place = |code: &str| -> usize {
            if let Some(&at) = placed.get(code) {
                return at;
            }
            let rows = match code.split_at(code.len().min(1)) {
                ("C", n) => n
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| found.custom.get(&(n + 1)).cloned()),
                ("I", n) => n.parse().ok().map(klayout),
                _ => None,
            };
            let at = rows.map_or(SOLID, |rows| {
                patterns.push(rows);
                patterns.len() - 1
            });
            placed.insert(code.to_owned(), at);
            at
        };
        let mut layers = BTreeMap::new();
        for row in &found.rows {
            let Some(spec) = spec_in(&row.source) else {
                continue;
            };
            // `met1.drawing - 68/20`, or with no name, `COMP 22/0@1`: the
            // words before the layer and datatype.
            let before_spec = |text: &str| {
                let words = text.split(" - ").next().unwrap_or("").split_whitespace();
                let words: Vec<&str> = words
                    .take_while(|word| !word.contains('/') || spec_in(word).is_none())
                    .collect();
                words.join(" ")
            };
            let mut name = before_spec(&row.name);
            if name.is_empty() {
                name = before_spec(&row.source);
            }
            let pattern = place(row.dither.as_deref().unwrap_or("I0"));
            layers.entry(spec).or_insert(Look {
                name,
                fill: row.fill.unwrap_or(0x808080),
                frame: row.frame.or(row.fill).unwrap_or(0x808080),
                pattern,
            });
        }
        self.layers = layers;
        self.patterns = patterns;
        Ok(())
    }

    /// Its stack read from text: a line a layer, its name or `layer/datatype`,
    /// then its bottom and thickness in microns; `cell-area` and a layer
    /// names the layer standard cells mark their box with; `#` begins a
    /// note. What it said before of its stack is gone.
    pub fn read_stack(&mut self, text: &str) -> Result<(), String> {
        let mut stack = BTreeMap::new();
        let mut cell_area = self.cell_area;
        for (number, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let wrong = |what: &str| format!("stack line {}: {what}: {line}", number + 1);
            let words: Vec<&str> = line.split_whitespace().collect();
            let spec_of = |word: &str| {
                spec_in(word)
                    .filter(|_| word.contains('/'))
                    .or_else(|| self.named(word))
                    .ok_or_else(|| wrong(&format!("no layer `{word}`")))
            };
            match words[..] {
                ["cell-area", layer] => cell_area = Some(spec_of(layer)?),
                [layer, bottom, thickness] => {
                    let number = |word: &str| {
                        word.parse::<f64>()
                            .ok()
                            .filter(|value| value.is_finite())
                            .ok_or_else(|| wrong(&format!("`{word}` is not a number")))
                    };
                    let thickness = number(thickness)?;
                    if thickness < 0.0 {
                        return Err(wrong("a thickness below nought"));
                    }
                    stack.insert(spec_of(layer)?, (number(bottom)?, thickness));
                }
                _ => return Err(wrong("not a layer, its bottom and its thickness")),
            }
        }
        if stack.is_empty() {
            return Err("no layers in the stack".to_owned());
        }
        self.stack = stack;
        self.cell_area = cell_area;
        Ok(())
    }
}

/// What a `.lyp` says, before it is made sense of.
#[derive(Default)]
struct Lyp {
    rows: Vec<Row>,
    /// The file's own patterns, by their order.
    custom: HashMap<usize, Vec<String>>,
}

#[derive(Default)]
struct Row {
    name: String,
    source: String,
    fill: Option<u32>,
    frame: Option<u32>,
    dither: Option<String>,
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn colour(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim().trim_start_matches('#'), 16).ok()
}

impl Lyp {
    /// Its layers, each `properties` element on its own (a group's members
    /// each their own), and its custom patterns. Only as much XML as a
    /// `.lyp` has: elements, text, comments and the declaration.
    fn read(text: &str) -> Result<Self, String> {
        let mut found = Lyp::default();
        // The open elements, and of each `properties` its row.
        let mut open: Vec<String> = Vec::new();
        let mut rows: Vec<Row> = Vec::new();
        let mut custom: Option<(Option<usize>, Vec<String>)> = None;
        let mut rest = text;
        let mut said = String::new();
        while let Some(at) = rest.find('<') {
            said.push_str(&rest[..at]);
            rest = &rest[at..];
            if let Some(after) = rest.strip_prefix("<!--") {
                let end = after.find("-->").ok_or("a comment not closed")?;
                rest = &after[end + 3..];
                continue;
            }
            let end = rest.find('>').ok_or("a tag not closed")?;
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if tag.starts_with('?') || tag.starts_with('!') {
                continue;
            }
            let text = unescape(said.trim());
            said.clear();
            if let Some(name) = tag.strip_prefix('/') {
                let name = name.trim();
                if open.pop().as_deref() != Some(name) {
                    return Err(format!("</{name}> closes nothing open"));
                }
                match name {
                    "properties" | "group-members" => {
                        found.rows.push(rows.pop().ok_or("a row lost")?)
                    }
                    "custom-dither-pattern" => {
                        if let Some((Some(order), lines)) = custom.take() {
                            found.custom.insert(order, lines);
                        }
                    }
                    _ => {
                        let parent = open.last().map(String::as_str);
                        match (parent, name) {
                            (Some("properties" | "group-members"), field) => {
                                let row = rows.last_mut().ok_or("a row lost")?;
                                match field {
                                    "name" => row.name = text,
                                    "source" => row.source = text,
                                    "fill-color" => row.fill = colour(&text),
                                    "frame-color" => row.frame = colour(&text),
                                    "dither-pattern" if !text.is_empty() => row.dither = Some(text),
                                    _ => {}
                                }
                            }
                            (Some("custom-dither-pattern"), "order") => {
                                if let Some(pattern) = custom.as_mut() {
                                    pattern.0 = text.parse().ok();
                                }
                            }
                            (Some("pattern"), "line") => {
                                if let Some(pattern) = custom.as_mut() {
                                    pattern.1.push(text);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                continue;
            }
            let empty = tag.ends_with('/');
            let name = tag
                .trim_end_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_owned();
            if empty {
                continue;
            }
            match name.as_str() {
                "properties" | "group-members" => rows.push(Row::default()),
                "custom-dither-pattern" => custom = Some((None, Vec::new())),
                _ => {}
            }
            open.push(name);
        }
        if let Some(name) = open.last() {
            return Err(format!("<{name}> not closed"));
        }
        Ok(found)
    }
}
