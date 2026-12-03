//! Why a run is slow: its setup timing report (`max.rpt`, as OpenSTA's
//! `report_checks` writes it), its list of failing endpoints
//! (`violator_list.rpt`) and its netlist, read together. The paths that
//! fail, grouped by the registers they start and end at; the slowest of
//! them taken apart (clock, logic, buffers, delay cells, wires); and what
//! might be done about them, each with why.
//!
//! Nothing here talks to the server: the command line and the page each
//! fetch the files and hand their text in.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde_json::{Value, json};

/// What a cell on a path is there for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The register, macro or port the path starts at.
    Start,
    /// Logic: a gate that works something out.
    Logic,
    /// A buffer or inverter pair put in to drive a long wire or many loads.
    Buffer,
    /// A cell made to be slow, used where a buffer would do.
    Delay,
    /// A cell put in to fix hold time (named `hold…` by the resizer).
    Hold,
}

impl Kind {
    pub fn said(self) -> &'static str {
        match self {
            Kind::Start => "start",
            Kind::Logic => "logic",
            Kind::Buffer => "buffer",
            Kind::Delay => "delay cell",
            Kind::Hold => "hold buffer",
        }
    }
}

/// One cell of a path: the pin it drives from, its cell, the net it
/// drives, and the time it and the wire into it take.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// `instance/pin` of the output, or the port.
    pub pin: String,
    pub cell: String,
    pub net: String,
    pub fanout: Option<u32>,
    /// From its input to its output, ns.
    pub delay: f64,
    /// The wire into its input, ns.
    pub wire: f64,
    pub slew: f64,
    pub kind: Kind,
}

/// One path of the report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub start: String,
    /// As the report says it: `rising edge-triggered flip-flop clocked by clk`.
    pub start_what: String,
    pub end: String,
    pub end_what: String,
    pub group: String,
    /// The pin the path ends at, `instance/D` or a macro's pin.
    pub end_pin: String,
    /// From the launching clock edge to the capturing one, ns.
    pub allowed: f64,
    /// How late the clock reaches the start, after its edge, ns.
    pub launch_clock: f64,
    /// How late the clock reaches the end, after its edge, ns.
    pub capture_clock: f64,
    /// The time the report assumes outside, before an input port, ns.
    pub input_delay: f64,
    /// Setup (or recovery) time of the end, or the delay outside an
    /// output port, as the report gives it (it adds it to the required time).
    pub end_time: f64,
    /// Clock uncertainty, as it adds to the required time (negative).
    pub uncertainty: f64,
    /// Clock reconvergence pessimism removed, ns.
    pub crpr: f64,
    /// The wire into the end pin, ns.
    pub end_wire: f64,
    pub arrival: f64,
    pub required: f64,
    pub slack: f64,
    pub stages: Vec<Stage>,
}

impl Path {
    /// A recovery or removal check: the asynchronous reset of a register.
    pub fn is_reset(&self) -> bool {
        self.end_what.contains("recovery") || self.end_what.contains("removal")
    }

    pub fn from_port(&self) -> bool {
        self.start_what.starts_with("input port")
    }

    pub fn to_port(&self) -> bool {
        self.end_what.starts_with("output port")
    }

    fn sum(&self, kind: Kind) -> (usize, f64) {
        self.stages
            .iter()
            .filter(|stage| stage.kind == kind)
            .fold((0, 0.0), |(count, ns), stage| (count + 1, ns + stage.delay))
    }

    /// The wires, all of them, ns.
    pub fn wires(&self) -> f64 {
        self.stages.iter().map(|stage| stage.wire).sum::<f64>() + self.end_wire
    }
}

/// Reads a setup report: every path in it, in its order.
pub fn parse_paths(text: &str) -> Vec<Path> {
    let mut paths = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(rest) = line.strip_prefix("Startpoint: ") else {
            continue;
        };
        let mut block = vec![rest];
        while let Some(next) = lines.peek() {
            if next.starts_with("Startpoint: ") {
                break;
            }
            let next = lines.next().unwrap_or_default();
            let done = next.contains("slack (");
            block.push(next);
            if done {
                break;
            }
        }
        if let Some(path) = parse_path(&block) {
            paths.push(path);
        }
    }
    paths
}

/// A row of a path: its numbers, rightmost under the rightmost columns,
/// and what it says.
struct Row<'a> {
    numbers: Vec<f64>,
    said: &'a str,
}

fn row(line: &str) -> Row<'_> {
    let mut numbers = Vec::new();
    let mut rest = line.trim_start();
    while let Some(word) = rest.split_whitespace().next() {
        match word.parse::<f64>() {
            Ok(number) => {
                numbers.push(number);
                rest = rest[word.len()..].trim_start();
            }
            Err(_) => break,
        }
    }
    // the edge mark, `^` rising and `v` falling, is not wanted
    let said = rest.trim_end();
    let said = said
        .strip_prefix("^ ")
        .or_else(|| said.strip_prefix("v "))
        .unwrap_or(said);
    Row { numbers, said }
}

/// `name (what)`: the name before its bracket, and what is in the bracket.
fn named(text: &str) -> Option<(&str, &str)> {
    let open = text.rfind(" (")?;
    let what = text[open + 2..].strip_suffix(')')?;
    Some((text[..open].trim(), what))
}

/// The pin of a row (`^ u_a/X (cell)`), without its edge mark.
fn pin_row(said: &str) -> Option<(&str, &str)> {
    let said = said
        .strip_prefix("^ ")
        .or_else(|| said.strip_prefix("v "))
        .unwrap_or(said);
    let (pin, cell) = named(said)?;
    (!pin.contains(' ')).then_some((pin, cell))
}

fn instance_of(pin: &str) -> &str {
    pin.rsplit_once('/').map_or(pin, |(instance, _)| instance)
}

/// What a cell is there for, by its kind and the name the tools gave it.
pub fn kind_of(cell: &str, instance: &str) -> Kind {
    let base = cell
        .rsplit("__")
        .next()
        .unwrap_or(cell)
        .to_ascii_lowercase();
    let leaf = instance.rsplit(['.', '/']).next().unwrap_or(instance);
    if leaf.starts_with("hold") {
        return Kind::Hold;
    }
    if base.starts_with("clkdlybuf")
        || base.starts_with("dlygate")
        || base.starts_with("dlymetal")
        || base.starts_with("dly")
    {
        return Kind::Delay;
    }
    if base.starts_with("buf") || base.starts_with("clkbuf") {
        return Kind::Buffer;
    }
    Kind::Logic
}

fn parse_path(block: &[&str]) -> Option<Path> {
    let (start, start_what) = named(block.first()?.trim())?;
    let mut path = Path {
        start: start.to_owned(),
        start_what: start_what.to_owned(),
        ..Path::default()
    };
    let mut at = 1;
    while at < block.len() && !block[at].trim_start().starts_with("---") {
        let line = block[at].trim();
        if let Some(rest) = line.strip_prefix("Endpoint: ") {
            let (end, what) = named(rest)?;
            path.end = end.to_owned();
            path.end_what = what.to_owned();
        } else if let Some(rest) = line.strip_prefix("Path Group: ") {
            rest.clone_into(&mut path.group);
        }
        at += 1;
    }
    let start_instance = path.start.clone();
    let mut launch_edge = None;
    let mut capture_edge = None;
    let mut clock_at_start = None;
    let mut clock_at_end = None;
    let mut started = false;
    let mut capture = false;
    let mut wire = 0.0;
    let mut last_time = 0.0;
    for line in &block[at + 1..] {
        let row = row(line);
        let said = row.said;
        let time = row.numbers.last().copied();
        if said == "data arrival time" {
            if !capture {
                path.arrival = time?;
                capture = true;
            }
            continue;
        }
        if said == "data required time" {
            path.required = time?;
            continue;
        }
        if said.starts_with("slack (") {
            path.slack = time?;
            break;
        }
        if said.starts_with("clock ")
            && (said.ends_with("(rise edge)") || said.ends_with("(fall edge)"))
        {
            if capture {
                capture_edge = capture_edge.or(time);
            } else {
                launch_edge = launch_edge.or(time);
            }
            continue;
        }
        if capture {
            let delay = row.numbers.first().copied().unwrap_or(0.0);
            match said {
                "clock uncertainty" => path.uncertainty = delay,
                "clock reconvergence pessimism" => path.crpr = delay,
                said if said.starts_with("library ") || said == "output external delay" => {
                    path.end_time = delay;
                }
                said => {
                    if let Some((pin, _)) = pin_row(said)
                        && row.numbers.len() == 3
                        && instance_of(pin) == instance_of(&path.end_pin)
                    {
                        clock_at_end = time;
                    }
                }
            }
            continue;
        }
        if said == "input external delay" {
            path.input_delay = row.numbers.first().copied().unwrap_or(0.0);
            clock_at_start = Some(last_time);
            started = true;
            if let Some(time) = time {
                last_time = time;
            }
            continue;
        }
        if let Some(net) = said.strip_suffix(" (net)") {
            if started
                && let Some(stage) = path.stages.last_mut()
                && stage.net.is_empty()
            {
                net.trim().clone_into(&mut stage.net);
            }
            continue;
        }
        let Some((pin, cell)) = pin_row(said) else {
            if let Some(time) = time {
                last_time = time;
            }
            continue;
        };
        let instance = instance_of(pin);
        let output = row.numbers.len() >= 5;
        if !started {
            if instance == start_instance {
                if output {
                    // the register's or macro's output: the path starts
                    clock_at_start = clock_at_start.or(Some(last_time));
                    started = true;
                } else {
                    clock_at_start = time;
                }
            }
            if !started {
                if let Some(time) = time {
                    last_time = time;
                }
                continue;
            }
        }
        if output {
            let n = row.numbers.len();
            let kind = if path.stages.is_empty() {
                Kind::Start
            } else {
                kind_of(cell, instance)
            };
            path.stages.push(Stage {
                pin: pin.to_owned(),
                cell: cell.to_owned(),
                net: String::new(),
                fanout: row.numbers.first().map(|fanout| *fanout as u32),
                delay: row.numbers[n - 2],
                wire,
                slew: row.numbers[n - 3],
                kind,
            });
            wire = 0.0;
        } else if row.numbers.len() == 3 {
            wire += row.numbers[1];
            path.end_pin = pin.to_owned();
        }
        if let Some(time) = time {
            last_time = time;
        }
    }
    // The last input is the end; its wire is not a stage's.
    path.end_wire = wire;
    let launch_edge = launch_edge.unwrap_or(0.0);
    let capture_edge = capture_edge.unwrap_or(launch_edge);
    path.allowed = capture_edge - launch_edge;
    path.launch_clock = clock_at_start.map_or(0.0, |at| at - launch_edge);
    path.capture_clock = clock_at_end.map_or(0.0, |at| at - capture_edge);
    Some(path)
}

/// One failing endpoint of `violator_list.rpt`.
#[derive(Clone, Debug, PartialEq)]
pub struct Violator {
    /// `setup reg-reg`, `setup in-reg` and so on.
    pub check: String,
    /// `instance/pin` or a port.
    pub start: String,
    pub end: String,
    pub slack: f64,
}

/// Reads a list of failing endpoints: `[setup reg-reg] a/Q -> b/D : -1.2`.
pub fn parse_violators(text: &str) -> Vec<Violator> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim().strip_prefix('[')?;
            let (check, rest) = line.split_once(']')?;
            let (route, slack) = rest.rsplit_once(" : ")?;
            let (start, end) = route.split_once(" -> ")?;
            Some(Violator {
                check: check.trim().to_owned(),
                start: start.trim().to_owned(),
                end: end.trim().to_owned(),
                slack: slack.trim().parse().ok()?,
            })
        })
        .collect()
}

/// The output nets of the instances asked for, from a gate-level
/// netlist: for each, the net on its `Q` (or the one pin given), which
/// carries the register's own name where the tools kept it.
pub fn register_names(netlist: &str, wanted: &HashSet<String>) -> HashMap<String, String> {
    let mut found = HashMap::new();
    if wanted.is_empty() {
        return found;
    }
    for statement in netlist.split(';') {
        let statement = statement.trim_start();
        let mut words = statement.split_whitespace();
        let (Some(cell), Some(raw)) = (words.next(), words.next()) else {
            continue;
        };
        if matches!(
            cell,
            "wire" | "reg" | "input" | "output" | "inout" | "assign" | "module" | "endmodule"
        ) {
            continue;
        }
        let instance = clean(raw);
        if !wanted.contains(instance) {
            continue;
        }
        let mut pins = BTreeMap::new();
        // the connections, after the instance's own name (which may hold dots)
        let mut rest = statement
            .find(raw)
            .map_or(statement, |at| &statement[at + raw.len()..]);
        while let Some(dot) = rest.find('.') {
            rest = &rest[dot + 1..];
            let Some(open) = rest.find('(') else { break };
            let pin = rest[..open].trim();
            if pin.is_empty() || pin.contains(char::is_whitespace) {
                continue;
            }
            let after = &rest[open + 1..];
            let Some(close) = closing(after) else { break };
            let net = clean(after[..close].trim());
            if !net.is_empty() {
                pins.insert(pin.to_owned(), net.to_owned());
            }
            rest = &after[close + 1..];
        }
        let output = ["Q", "Q_N", "QN", "Z", "X", "Y"]
            .iter()
            .find_map(|pin| pins.get(*pin));
        if let Some(net) = output {
            found.insert(instance.to_owned(), net.clone());
        }
    }
    found
}

/// Where the bracket closing a connection is: escaped names may hold
/// brackets of their own, up to the space that ends them.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut escaped = false;
    for (at, character) in text.char_indices() {
        if escaped {
            if character.is_whitespace() {
                escaped = false;
            }
            continue;
        }
        match character {
            '\\' => escaped = true,
            '(' | '{' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

fn clean(name: &str) -> &str {
    name.trim().trim_start_matches('\\').trim()
}

/// A name the tools made up (`_1234_`, `net56`), not one from the design.
pub fn made_up(name: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let leaf = name.rsplit('.').next().unwrap_or(name);
    leaf.strip_prefix('_')
        .and_then(|rest| rest.strip_suffix('_'))
        .is_some_and(digits)
        || leaf.strip_prefix("net").is_some_and(digits)
}

/// A pin or a port said by the design's name for it: a register by the
/// net on its output, a macro's pin as it is.
fn design_name(pin: &str, names: &HashMap<String, String>) -> String {
    let instance = instance_of(pin);
    match names.get(instance) {
        Some(net) if !made_up(net) => net.clone(),
        _ => pin.to_owned(),
    }
}

/// `a.b[3]` as `a.b` and 3; anything else as itself.
fn bus_bit(name: &str) -> (&str, Option<u32>) {
    if let Some(open) = name.rfind('[')
        && let Some(bit) = name[open + 1..].strip_suffix(']')
        && let Ok(bit) = bit.parse()
    {
        return (&name[..open], Some(bit));
    }
    (name, None)
}

/// A bus and the bits of it named: `a[0..31]`, `a[3,7]`, or `a`.
fn bits_said(base: &str, bits: &BTreeSet<u32>) -> String {
    let Some(&low) = bits.first() else {
        return base.to_owned();
    };
    let high = *bits.last().unwrap_or(&low);
    if bits.len() == 1 {
        format!("{base}[{low}]")
    } else if (high - low) as usize + 1 == bits.len() {
        format!("{base}[{low}..{high}]")
    } else if bits.len() <= 4 {
        let list: Vec<String> = bits.iter().map(ToString::to_string).collect();
        format!("{base}[{}]", list.join(","))
    } else {
        format!("{base}[{low}..{high}, {} bits]", bits.len())
    }
}

/// Failing paths that start at one register (or bus) and end at one bus.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub check: String,
    pub start: String,
    pub end: String,
    pub count: usize,
    pub worst: f64,
}

/// A thing to try, why, and what it may give back.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub title: String,
    pub why: String,
    pub fix: String,
    /// A LibreLane setting that does it, `KEY` and its value as JSON.
    pub setting: Option<(String, Value)>,
    /// About how much faster the slowest path would be, ns.
    pub gain: Option<f64>,
}

/// A path taken apart, as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Slow {
    pub start: String,
    pub end: String,
    pub path: Path,
}

/// All of it: what fails, the slowest paths, and what to do.
#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    /// Whether every setup and recovery check is met.
    pub met: bool,
    /// Failing endpoints, all of them when the violator list was given.
    pub failing: usize,
    /// Their slacks added up, ns (negative).
    pub total: f64,
    pub worst: Option<f64>,
    /// From the slowest path: the time between its clock edges, ns.
    pub allowed: Option<f64>,
    /// Every failing path, grouped, the worst first.
    pub groups: Vec<Group>,
    /// Failing endpoints by where they start, the most first.
    pub starts: Vec<(String, usize, f64)>,
    /// Every failing endpoint, by the design's names, the worst first.
    pub endpoints: Vec<Violator>,
    /// The slowest paths taken apart: one for each of the worst groups,
    /// or the five slowest when nothing fails.
    pub slowest: Vec<Slow>,
    pub suggestions: Vec<Suggestion>,
}

/// A group of failing paths: its check, where they start, where they end.
type GroupKey = (String, String, String);
/// A group as it is gathered: the bits it starts and ends at, how many,
/// and the worst slack.
type GroupSoFar = (BTreeSet<u32>, BTreeSet<u32>, usize, f64);

/// The slowest paths shown in full.
pub const SHOWN: usize = 5;

/// Reads the report, the failing endpoints (if given, else the paths of
/// the report that fail stand for them) and the netlist (if given, for
/// the registers' own names), and works out what is slow and why.
pub fn analyse(report: &str, violators: Option<&str>, netlist: Option<&str>) -> Analysis {
    let mut paths = parse_paths(report);
    paths.sort_by(|a, b| a.slack.total_cmp(&b.slack));
    let violators: Vec<Violator> = match violators.map(parse_violators) {
        Some(list) if !list.is_empty() || paths.iter().all(|path| path.slack >= 0.0) => list,
        _ => paths
            .iter()
            .filter(|path| path.slack < 0.0)
            .map(|path| Violator {
                check: if path.is_reset() {
                    "recovery".to_owned()
                } else {
                    "setup".to_owned()
                },
                start: path
                    .stages
                    .first()
                    .map_or_else(|| path.start.clone(), |stage| stage.pin.clone()),
                end: if path.end_pin.is_empty() {
                    path.end.clone()
                } else {
                    path.end_pin.clone()
                },
                slack: path.slack,
            })
            .collect(),
    };
    let mut wanted = HashSet::new();
    for violator in &violators {
        wanted.insert(instance_of(&violator.start).to_owned());
        wanted.insert(instance_of(&violator.end).to_owned());
    }
    for path in paths.iter().take(64) {
        wanted.insert(path.start.clone());
        wanted.insert(path.end.clone());
    }
    let names = netlist.map_or_else(HashMap::new, |text| register_names(text, &wanted));

    // Grouped: start (as a bus) to end (as a bus).
    let mut groups: BTreeMap<GroupKey, GroupSoFar> = BTreeMap::new();
    let mut starts: BTreeMap<String, (BTreeSet<u32>, usize, f64)> = BTreeMap::new();
    for violator in &violators {
        let start = design_name(&violator.start, &names);
        let end = design_name(&violator.end, &names);
        let (start_base, start_bit) = bus_bit(&start);
        let (end_base, end_bit) = bus_bit(&end);
        let entry = groups
            .entry((
                violator.check.clone(),
                start_base.to_owned(),
                end_base.to_owned(),
            ))
            .or_insert_with(|| (BTreeSet::new(), BTreeSet::new(), 0, f64::INFINITY));
        entry.0.extend(start_bit);
        entry.1.extend(end_bit);
        entry.2 += 1;
        entry.3 = entry.3.min(violator.slack);
        let by_start = starts
            .entry(start_base.to_owned())
            .or_insert_with(|| (BTreeSet::new(), 0, f64::INFINITY));
        by_start.0.extend(start_bit);
        by_start.1 += 1;
        by_start.2 = by_start.2.min(violator.slack);
    }
    let mut groups: Vec<Group> = groups
        .into_iter()
        .map(
            |((check, start, end), (start_bits, end_bits, count, worst))| Group {
                check,
                start: bits_said(&start, &start_bits),
                end: bits_said(&end, &end_bits),
                count,
                worst,
            },
        )
        .collect();
    groups.sort_by(|a, b| a.worst.total_cmp(&b.worst).then(b.count.cmp(&a.count)));
    let mut starts: Vec<(String, usize, f64)> = starts
        .into_iter()
        .map(|(start, (bits, count, worst))| (bits_said(&start, &bits), count, worst))
        .collect();
    starts.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)));

    let met = violators.is_empty() && paths.iter().all(|path| path.slack >= 0.0);
    let worst = violators
        .iter()
        .map(|violator| violator.slack)
        .chain(paths.iter().map(|path| path.slack))
        .reduce(f64::min);

    // The paths shown: the slowest of each of the worst groups, or the
    // slowest five when nothing fails; one a destination.
    let name_of = |path: &Path| {
        let start = path
            .stages
            .first()
            .map_or_else(|| path.start.clone(), |stage| stage.pin.clone());
        let end = if path.end_pin.is_empty() {
            path.end.clone()
        } else {
            path.end_pin.clone()
        };
        (design_name(&start, &names), design_name(&end, &names))
    };
    let mut slowest = Vec::new();
    let mut seen = HashSet::new();
    for path in &paths {
        if slowest.len() == SHOWN || (!met && path.slack >= 0.0) {
            break;
        }
        let (start, end) = name_of(path);
        let key = (bus_bit(&start).0.to_owned(), bus_bit(&end).0.to_owned());
        if !seen.insert(key) {
            continue;
        }
        slowest.push(Slow {
            start,
            end,
            path: path.clone(),
        });
    }

    let mut endpoints: Vec<Violator> = violators
        .iter()
        .map(|violator| Violator {
            check: violator.check.clone(),
            start: design_name(&violator.start, &names),
            end: design_name(&violator.end, &names),
            slack: violator.slack,
        })
        .collect();
    endpoints.sort_by(|a, b| a.slack.total_cmp(&b.slack));
    let mut analysis = Analysis {
        met,
        failing: violators.len(),
        total: violators
            .iter()
            .map(|violator| violator.slack.min(0.0))
            .sum(),
        worst,
        allowed: paths.first().map(|path| path.allowed),
        groups,
        starts,
        endpoints,
        slowest,
        suggestions: Vec::new(),
    };
    analysis.suggestions = suggest(&analysis, &paths);
    analysis
}

/// `sky130_fd_sc_hd__clkdlybuf4s25_1` as `sky130_fd_sc_hd__clkdlybuf4s25*`:
/// the cell in every drive strength.
fn every_strength(cell: &str) -> String {
    match cell.rsplit_once('_') {
        Some((stem, drive))
            if !drive.is_empty() && drive.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            format!("{stem}*")
        }
        _ => format!("{cell}*"),
    }
}

fn ns(value: f64) -> String {
    format!("{value:.2} ns")
}

fn megahertz(period: f64) -> String {
    if period > 0.0 {
        format!("{:.1} MHz", 1000.0 / period)
    } else {
        "-".to_owned()
    }
}

/// What might be done, from the slowest path and how the failing ones
/// are spread.
fn suggest(analysis: &Analysis, paths: &[Path]) -> Vec<Suggestion> {
    let mut said = Vec::new();
    let Some(slowest) = analysis.slowest.first() else {
        return said;
    };
    let path = &slowest.path;
    let data: f64 = path
        .stages
        .iter()
        .map(|stage| stage.delay + stage.wire)
        .sum::<f64>()
        + path.end_wire;
    let (_, logic) = path.sum(Kind::Logic);
    let (buffers, buffer_ns) = path.sum(Kind::Buffer);

    // Delay cells used as buffers.
    let delays: Vec<&Stage> = path
        .stages
        .iter()
        .filter(|stage| stage.kind == Kind::Delay)
        .collect();
    if !delays.is_empty() {
        let cost: f64 = delays.iter().map(|stage| stage.delay).sum();
        let mut cells: Vec<String> = delays
            .iter()
            .map(|stage| every_strength(&stage.cell))
            .collect();
        cells.sort();
        cells.dedup();
        let used = paths
            .iter()
            .filter(|path| path.slack < 0.0)
            .flat_map(|path| &path.stages)
            .filter(|stage| stage.kind == Kind::Delay)
            .map(|stage| instance_of(&stage.pin))
            .collect::<HashSet<_>>()
            .len();
        let typical = if buffers > 0 {
            buffer_ns / buffers as f64
        } else {
            0.25
        };
        let gain = (cost - typical * delays.len() as f64).max(0.0);
        said.push(Suggestion {
            title: "Delay cells are used as buffers".to_owned(),
            why: format!(
                "{} of the cells on the slowest path are cells made to be slow ({}), put in to drive many loads; they take {} of it. Ordinary buffers would take about {}.",
                delays.len(),
                cells.join(", "),
                ns(cost),
                ns(typical * delays.len() as f64),
            ) + if used > delays.len() {
                format!(" The failing paths in the report go through {used} different ones.")
            } else {
                String::new()
            }
            .as_str(),
            fix: "Keep the tools from using them: they then buffer with ordinary buffers. Hold fixing uses other cells, so it is not hurt.".to_owned(),
            setting: Some(("EXTRA_EXCLUDED_CELLS".to_owned(), json!(cells))),
            gain: Some(gain),
        });
    }

    // Hold buffers on a setup path.
    let (holds, hold_ns) = path.sum(Kind::Hold);
    if holds > 0 && hold_ns > 0.3 {
        said.push(Suggestion {
            title: "Hold fixing slowed the slowest path".to_owned(),
            why: format!("{holds} cells put in to fix hold time take {} of it.", ns(hold_ns)),
            fix: "Hold is fixed where the clock reaches the end much later than the start. Even out the clock (CTS), or lower the hold margin the resizer aims for (PL_RESIZER_HOLD_SLACK_MARGIN, GRT_RESIZER_HOLD_SLACK_MARGIN).".to_owned(),
            setting: None,
            gain: Some(hold_ns),
        });
    }

    // One register at the start of most of them.
    if let Some((start, count, worst)) = analysis.starts.first()
        && analysis.failing >= 10
        && *count * 10 >= analysis.failing * 3
    {
        said.push(Suggestion {
            title: format!("Most failing paths start at {start}"),
            why: format!(
                "{count} of the {} failing paths start there (worst {}). It is the logic after it that is slow, not one path.",
                analysis.failing,
                ns(*worst)
            ),
            fix: format!(
                "Look at what {start} feeds{}. Decode it once into a register of its own (one-hot), or act on what it decides a clock later, so it does not run through a long chain of logic in one clock.",
                module_of(start).map_or(String::new(), |module| format!(" in {module}")),
            ),
            setting: None,
            gain: None,
        });
    }

    // Logic too deep for the clock, or not.
    let over = path.arrival - path.required;
    if !analysis.met && logic > 0.0 {
        if logic + path.sum(Kind::Start).1 > path.allowed * 0.8 {
            said.push(Suggestion {
                title: "The logic alone is too slow for this clock".to_owned(),
                why: format!(
                    "Its gates take {} of the {} between clock edges, before any wire or buffer.",
                    ns(logic),
                    ns(path.allowed)
                ),
                fix: "No setting will make this fit. Split the logic with a register (a pipeline stage), or work part of it out a clock earlier.".to_owned(),
                setting: None,
                gain: None,
            });
        } else if over > 0.0 {
            said.push(Suggestion {
                title: "The logic fits; the rest is buffers, wires and clock".to_owned(),
                why: format!(
                    "Its gates take {} of the {} allowed; what is over ({}) is in buffering, wires and the clock.",
                    ns(logic),
                    ns(path.allowed),
                    ns(over)
                ),
                fix: "Placement and buffering can fix this without changing the design: see the other suggestions.".to_owned(),
                setting: None,
                gain: None,
            });
        }
    }

    // A long chain of buffers: one signal with many loads.
    if let Some((from, length, cost)) = longest_chain(path)
        && length >= 3
        && cost > 1.0
    {
        said.push(Suggestion {
            title: format!("A signal goes through {length} buffers in a row"),
            why: format!(
                "{from} reaches its loads through {length} buffers, {}: it drives a great many of them, far apart.",
                ns(cost)
            ),
            fix: "Give its loads copies of their own: duplicate the register or logic that drives it, one copy for each group of loads, or register the signal nearer to where it is used.".to_owned(),
            setting: None,
            gain: None,
        });
    }

    // Wires.
    let wires = path.wires();
    if data > 0.0 && wires > 1.0 && wires > data * 0.15 {
        said.push(Suggestion {
            title: "Long wires".to_owned(),
            why: format!("{} of the path is wire: the cells on it are far apart.", ns(wires)),
            fix: "Place them closer: macros nearer to the logic that uses them, a smaller die, or a higher placement density (PL_TARGET_DENSITY_PCT).".to_owned(),
            setting: None,
            gain: None,
        });
    }

    // Clock skew.
    let skew = path.launch_clock - path.capture_clock;
    if skew > 0.5 {
        said.push(Suggestion {
            title: "The clock reaches the start later than the end".to_owned(),
            why: format!(
                "The clock arrives {} after its edge at the start and {} at the end: {} lost.",
                ns(path.launch_clock),
                ns(path.capture_clock),
                ns(skew)
            ),
            fix: "Balance the clock tree (CTS settings), or move the two registers closer."
                .to_owned(),
            setting: None,
            gain: Some(skew),
        });
    }

    // Resets and ports.
    let resets = analysis
        .groups
        .iter()
        .filter(|group| group.check.contains("recovery") || group.check.contains("removal"))
        .map(|group| group.count)
        .sum::<usize>();
    if resets > 0 {
        said.push(Suggestion {
            title: "Resets arrive too late".to_owned(),
            why: format!("{resets} registers get their reset released too late (recovery checks fail)."),
            fix: "Release the reset from a register (synchronised to the clock), and let the tools buffer it as a tree; or leave the asynchronous reset out of the registers that do not need it.".to_owned(),
            setting: None,
            gain: None,
        });
    }
    if path.from_port() && path.slack < 0.0 && path.input_delay > 0.0 {
        said.push(Suggestion {
            title: "The slowest path starts at a port".to_owned(),
            why: format!(
                "{} is taken as arriving {} after the clock edge, set in the timing constraints.",
                slowest.start,
                ns(path.input_delay)
            ),
            fix: "Check the input delay in the SDC against what drives the pin; or register the input as it comes in.".to_owned(),
            setting: None,
            gain: None,
        });
    }

    // What clock it works at as built.
    if let Some(worst) = analysis.worst
        && path.allowed > 0.0
    {
        let period = path.allowed - worst;
        said.push(Suggestion {
            title: if worst < 0.0 {
                format!("As built, it works at {} ({})", ns(period), megahertz(period))
            } else {
                format!("{} to spare: it could run at {} ({})", ns(worst), ns(period), megahertz(period))
            },
            why: format!(
                "The slowest path needs {} where {} is allowed.",
                ns(period),
                ns(path.allowed)
            ),
            fix: if worst < 0.0 {
                "To sign off as it is, set the clock period to this (or a little more). Hold and other corners are not counted here.".to_owned()
            } else {
                "The period could be this much shorter, if hold and the other corners allow it.".to_owned()
            },
            setting: (worst < 0.0).then(|| ("CLOCK_PERIOD".to_owned(), json!((period * 10.0).ceil() / 10.0))),
            gain: None,
        });
    }
    said
}

/// The longest run of buffers and delay cells one after another: the
/// net that feeds it, how many, and how long they take.
fn longest_chain(path: &Path) -> Option<(String, usize, f64)> {
    let mut best: Option<(String, usize, f64)> = None;
    let mut run = (0usize, 0.0f64, String::new());
    let mut before = String::new();
    for stage in &path.stages {
        if matches!(stage.kind, Kind::Buffer | Kind::Delay) {
            if run.0 == 0 {
                run.2.clone_from(&before);
            }
            run.0 += 1;
            run.1 += stage.delay + stage.wire;
        } else {
            run = (0, 0.0, String::new());
        }
        if run.0 > 0 && best.as_ref().is_none_or(|(_, _, cost)| run.1 > *cost) {
            best = Some((run.2.clone(), run.0, run.1));
        }
        before = if stage.net.is_empty() || made_up(&stage.net) {
            format!("The output of {} ({})", stage.pin, stage.cell)
        } else {
            stage.net.clone()
        };
    }
    best.map(|(from, length, cost)| {
        let from = if from.is_empty() {
            "A signal".to_owned()
        } else {
            from
        };
        (from, length, cost)
    })
}

/// The instance a hierarchical name is inside: `u_soc.u_core` of
/// `u_soc.u_core.o_Dbg_State[1]`.
fn module_of(name: &str) -> Option<&str> {
    let (base, _) = bus_bit(name);
    base.rsplit_once('.').map(|(module, _)| module)
}

/// The time of a path, part by part.
pub fn parts(path: &Path) -> Vec<(&'static str, usize, f64)> {
    let start = path.sum(Kind::Start);
    let logic = path.sum(Kind::Logic);
    let buffers = path.sum(Kind::Buffer);
    let delays = path.sum(Kind::Delay);
    let holds = path.sum(Kind::Hold);
    let mut out = vec![("clock to the start", 0, path.launch_clock)];
    if path.input_delay != 0.0 {
        out.push(("input delay", 0, path.input_delay));
    }
    out.push(("start (clock to output)", start.0, start.1));
    out.push(("logic", logic.0, logic.1));
    out.push(("buffers", buffers.0, buffers.1));
    if delays.0 > 0 {
        out.push(("delay cells", delays.0, delays.1));
    }
    if holds.0 > 0 {
        out.push(("hold buffers", holds.0, holds.1));
    }
    out.push(("wires", 0, path.wires()));
    out
}

/// The analysis as JSON, for the page.
pub fn to_json(analysis: &Analysis) -> Value {
    json!({
        "met": analysis.met,
        "failing": analysis.failing,
        "total": analysis.total,
        "worst": analysis.worst,
        "allowed": analysis.allowed,
        "groups": analysis.groups.iter().map(|group| json!({
            "check": group.check, "start": group.start, "end": group.end,
            "count": group.count, "worst": group.worst,
        })).collect::<Vec<_>>(),
        "starts": analysis.starts.iter().take(10).map(|(start, count, worst)| json!({
            "start": start, "count": count, "worst": worst,
        })).collect::<Vec<_>>(),
        "slowest": analysis.slowest.iter().map(|slow| json!({
            "start": slow.start,
            "end": slow.end,
            "slack": slow.path.slack,
            "allowed": slow.path.allowed,
            "arrival": slow.path.arrival,
            "required": slow.path.required,
            "capture_clock": slow.path.capture_clock,
            "end_time": slow.path.end_time,
            "uncertainty": slow.path.uncertainty,
            "crpr": slow.path.crpr,
            "parts": parts(&slow.path).iter().map(|(said, count, ns)| json!([said, count, ns])).collect::<Vec<_>>(),
            "stages": slow.path.stages.iter().map(|stage| json!({
                "pin": stage.pin, "cell": stage.cell, "net": stage.net,
                "fanout": stage.fanout, "delay": stage.delay, "wire": stage.wire,
                "kind": stage.kind.said(),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "suggestions": analysis.suggestions.iter().map(|one| json!({
            "title": one.title, "why": one.why, "fix": one.fix,
            "setting": one.setting.as_ref().map(|(key, value)| json!({"key": key, "value": value})),
            "gain": one.gain,
        })).collect::<Vec<_>>(),
    })
}

/// The analysis written out, as `creda flow slow` prints it. With
/// `every`, each failing endpoint too, not only the groups.
pub fn to_text(analysis: &Analysis, every: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    match (analysis.met, analysis.worst, analysis.allowed) {
        (true, Some(worst), Some(allowed)) => {
            let _ = writeln!(
                out,
                "timing met: {} to spare of {} ({})",
                ns(worst),
                ns(allowed),
                megahertz(allowed)
            );
        }
        (false, Some(worst), allowed) => {
            let _ = writeln!(
                out,
                "timing not met: {}, worst {}{}, {} in all",
                if analysis.failing == 1 {
                    "1 path fails".to_owned()
                } else {
                    format!("{} paths fail", analysis.failing)
                },
                ns(worst),
                allowed.map_or(String::new(), |allowed| format!(" of {}", ns(allowed))),
                ns(analysis.total)
            );
        }
        _ => {
            let _ = writeln!(out, "no paths in the report");
            return out;
        }
    }
    if !analysis.groups.is_empty() {
        let _ = writeln!(
            out,
            "\nFailing paths, by where they start and end ({} groups):",
            analysis.groups.len()
        );
        let _ = writeln!(
            out,
            "  {:>5}  {:>8}  check / from -> to",
            "paths", "worst ns"
        );
        for group in &analysis.groups {
            let _ = writeln!(
                out,
                "  {:>5}  {:>8.3}  {}  {} -> {}",
                group.count, group.worst, group.check, group.start, group.end
            );
        }
    }
    if every && !analysis.endpoints.is_empty() {
        let _ = writeln!(
            out,
            "\nEvery failing endpoint ({}):",
            analysis.endpoints.len()
        );
        for violator in &analysis.endpoints {
            let _ = writeln!(
                out,
                "  {:>8.3}  {}  {} -> {}",
                violator.slack, violator.check, violator.start, violator.end
            );
        }
    }
    if analysis.starts.len() > 1 {
        let _ = writeln!(out, "\nWhere they start, the most first:");
        for (start, count, worst) in analysis.starts.iter().take(5) {
            let _ = writeln!(out, "  {count:>5}  {worst:>8.3}  {start}");
        }
    }
    let _ = writeln!(
        out,
        "\n{}:",
        if analysis.met {
            "The slowest paths"
        } else {
            "The slowest failing paths, one of each kind"
        }
    );
    for (at, slow) in analysis.slowest.iter().enumerate() {
        let path = &slow.path;
        let _ = writeln!(
            out,
            "\n{}. {} -> {}   slack {}",
            at + 1,
            slow.start,
            slow.end,
            ns(path.slack)
        );
        for (said, count, time) in parts(path) {
            let cells = match count {
                0 => String::new(),
                1 => "  1 cell".to_owned(),
                _ => format!("  {count} cells"),
            };
            let _ = writeln!(out, "     {said:<24} {time:>7.2}{cells}");
        }
        let _ = writeln!(
            out,
            "     {:<24} {:>7.2}\n     {:<24} {:>7.2}  (edge {:.2} + clock {:.2} {:+.2} uncertainty {:+.2} pessimism {:+.2} end)",
            "arrives",
            path.arrival,
            "needed by",
            path.required,
            path.allowed,
            path.capture_clock,
            path.uncertainty,
            path.crpr,
            path.end_time,
        );
    }
    if !analysis.suggestions.is_empty() {
        let _ = writeln!(out, "\nWhat might help:");
        for (at, one) in analysis.suggestions.iter().enumerate() {
            let gain = one
                .gain
                .filter(|gain| *gain > 0.05)
                .map_or(String::new(), |gain| format!("  (about {} back)", ns(gain)));
            let _ = writeln!(out, "\n{}. {}{gain}", at + 1, one.title);
            let _ = writeln!(out, "   {}", one.why);
            let _ = writeln!(out, "   {}", one.fix);
            if let Some((key, value)) = &one.setting {
                let _ = writeln!(out, "   setting: {key}={value}");
            }
        }
    }
    out
}
