//! The same logic many times over in one module, found so it can be one
//! module placed as many times.
//!
//! An occurrence is a set of cells in an order. Its canonical form says,
//! cell by cell in that order, what the cell is (its type and every
//! parameter) and where each bit of each input comes from: a cell of the
//! set (by its place in the order, its pin and the bit), a constant, or a
//! bit from outside the set, numbered as first met. Two occurrences with
//! the same form are the same logic, bit for bit, whatever their inputs.
//!
//! Two kinds are looked for:
//!
//!   * a generate loop: the cells Yosys names `g[0].…`, `g[1].…` and so
//!     on, each copy in the order of its names with the index taken out;
//!   * a register with the logic that feeds it and nothing else (its
//!     cone), in the order met walking back from the register; such a
//!     unit of three cells or more that comes two times or more.
//!
//! A register's reset value is a parameter, so registers alike but for
//! it are not one; a module drawn has no parameters of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use indexmap::IndexMap;

use super::{Bit, JsonCell, JsonModule, bits, own_cell, plain};

/// A module with more cells of its own than this has its registers, each
/// with the logic that feeds only it, made modules of their own.
pub(super) const CROWDED: usize = 40;

/// The most cells of a group made by how its cells are wired.
const MOST_CLUSTER: usize = 40;

/// The fewest cells of a group made by how its cells are wired.
const LEAST_CLUSTER: usize = 8;

/// The fewest cells of one stem worth a module of.
const LEAST_STEM: usize = 6;

/// The fewest cells a register and its logic are worth a module of.
const LEAST_UNIT: usize = 4;

/// The fewest cells copies must save, (copies - 1) times their size, to
/// be worth a module.
const LEAST_SAVED: usize = 8;

/// Copies worth a module of: two or more, of two cells or more, that
/// save enough.
fn worth<T>(copies: &[(String, Vec<T>)]) -> bool {
    let size = copies.first().map_or(0, |(_, cells)| cells.len());
    copies.len() >= 2 && size >= 2 && (copies.len() - 1) * size >= LEAST_SAVED
}

/// Whether a name says nothing the module's own name does not:
/// `r_Left` in `RV_DMA_CH_1_r_Left`.
fn said(module: &str, name: &str) -> bool {
    module == name || module.ends_with(&format!("_{name}"))
}

/// A name without what Yosys's autoname added: `r_Sh_$adffe_Q` is `r_Sh`.
fn short(name: &str) -> String {
    let name = name.split('$').next().unwrap_or(name).trim_end_matches('_');
    if name.is_empty() { "unit".to_owned() } else { name.to_owned() }
}

/// The same logic two times or more in a module.
#[derive(Debug)]
pub(super) struct Group {
    /// The module made of it.
    pub module: String,
    pub note: String,
    pub copies: Vec<Copy>,
    /// The names of its inputs, in the order of each copy's `inputs`.
    pub inputs: Vec<String>,
    /// Its outputs: a cell (by its place in the order) and pin, and the
    /// name of the port.
    pub outputs: Vec<(usize, String, String)>,
    /// What the names of the first copy's nets start with that is the
    /// copy's own, to be taken off inside the module: `g_entry[0].`.
    pub strip: Option<String>,
}

#[derive(Debug)]
pub(super) struct Copy {
    /// The instance's name.
    pub name: String,
    /// Its cells, in the order.
    pub cells: Vec<String>,
    /// The bits of each input, from outside.
    pub inputs: Vec<Vec<Bit>>,
}

const FLOPS: [&str; 8] = ["$dff", "$dffe", "$adff", "$adffe", "$sdff", "$sdffe", "$sdffce", "$dlatch"];

fn is_out(cell: &JsonCell, pin: &str) -> bool {
    cell.port_directions.get(pin).is_some_and(|d| d == "output")
}

/// The pins of a cell, in name order.
fn pins_sorted(cell: &JsonCell) -> Vec<&String> {
    let mut pins: Vec<&String> = cell.connections.keys().collect();
    pins.sort();
    pins
}

struct Canon {
    key: String,
    inputs: Vec<Vec<Bit>>,
}

fn canon(order: &[String], cells: &IndexMap<String, JsonCell>) -> Canon {
    let mut inside: HashMap<u64, String> = HashMap::new();
    for (i, name) in order.iter().enumerate() {
        let cell = &cells[name];
        for pin in pins_sorted(cell) {
            if is_out(cell, pin) {
                for (k, bit) in bits(&cell.connections[pin]).into_iter().enumerate() {
                    if let Bit::Net(n) = bit {
                        inside.insert(n, format!("c{i}.{pin}.{k}"));
                    }
                }
            }
        }
    }
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let mut inputs: Vec<Vec<Bit>> = Vec::new();
    let mut key = String::new();
    for name in order {
        let cell = &cells[name];
        key.push_str(&cell.kind);
        let mut params: Vec<(&String, String)> = cell.parameters.iter().map(|(k, v)| (k, v.text())).collect();
        params.sort();
        for (k, v) in params {
            key.push_str(&format!(" {k}={v}"));
        }
        for pin in pins_sorted(cell) {
            let these = bits(&cell.connections[pin]);
            if is_out(cell, pin) {
                key.push_str(&format!(" >{pin}:{}", these.len()));
                continue;
            }
            key.push_str(&format!(" <{pin}:"));
            let mut fresh = Vec::new();
            for bit in these {
                match bit {
                    Bit::Net(n) if inside.contains_key(&n) => key.push_str(&inside[&n]),
                    Bit::Net(n) => {
                        let next = seen.len();
                        let at = *seen.entry(n).or_insert_with(|| {
                            fresh.push(Bit::Net(n));
                            next
                        });
                        key.push_str(&format!("b{at}"));
                    }
                    Bit::Zero => key.push('0'),
                    Bit::One => key.push('1'),
                    Bit::X => key.push('x'),
                }
                key.push(',');
            }
            if !fresh.is_empty() {
                inputs.push(fresh);
            }
        }
        key.push(';');
    }
    Canon { key, inputs }
}

/// `prefix`, the index and what follows, of a name a generate loop gave:
/// `g_entry[3].w_Mask` is ("g_entry", 3, "w_Mask").
fn generated(name: &str) -> Option<(&str, u64, &str)> {
    let name = name.trim_start_matches('\\');
    let open = name.find('[')?;
    let close = open + name[open..].find(']')?;
    let index = name[open + 1..close].parse().ok()?;
    let rest = name[close + 1..].strip_prefix('.')?;
    Some((&name[..open], index, rest))
}

/// One name for things named alike: the name, if all are the same; else
/// what they begin and end with, `N` between.
fn pattern(names: &[Option<String>]) -> Option<String> {
    let names: Vec<&String> = names.iter().map(Option::as_ref).collect::<Option<_>>()?;
    let first = names.first()?;
    if names.iter().all(|n| n == first) {
        return Some((*first).clone());
    }
    let common = |a: &str, b: &str| a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let head = names.iter().map(|n| common(first, n)).min()?;
    let rev = |s: &str| s.chars().rev().collect::<String>();
    let tail = names.iter().map(|n| common(&rev(first), &rev(n))).min()?;
    let head = &first[..first.char_indices().nth(head).map_or(first.len(), |(i, _)| i)];
    let tail_start = first.len() - first.chars().rev().take(tail).map(char::len_utf8).sum::<usize>();
    let tail = &first[tail_start.max(head.len())..];
    if head.is_empty() && tail.is_empty() {
        return None;
    }
    Some(format!("{head}N{tail}"))
}

/// The repeats in a module's own cells. `taken` holds the names of
/// modules made already, so a new one's is its own.
pub(super) fn find(module: &str, m: &JsonModule, mods: &IndexMap<String, JsonModule>, taken: &mut HashSet<String>) -> Vec<Group> {
    let cells = &m.cells;
    let own: Vec<&String> = cells.iter().filter(|(_, c)| own_cell(&c.kind, mods)).map(|(n, _)| n).collect();
    let own_set: HashSet<&str> = own.iter().map(|n| n.as_str()).collect();

    // What drives each bit, of the own cells; and who reads it: an own
    // cell by name, or None for anything else (an instance, a port).
    let mut driver: HashMap<u64, &String> = HashMap::new();
    let mut readers: HashMap<u64, Vec<Option<&String>>> = HashMap::new();
    for (name, cell) in cells {
        let mine = own_set.contains(name.as_str());
        for (pin, b) in &cell.connections {
            for bit in bits(b) {
                let Bit::Net(n) = bit else { continue };
                if is_out(cell, pin) {
                    if mine {
                        driver.insert(n, name);
                    }
                } else {
                    readers.entry(n).or_default().push(if mine { Some(name) } else { None });
                }
            }
        }
    }
    for port in m.ports.values().filter(|p| p.direction != "input") {
        for bit in bits(&port.bits) {
            if let Bit::Net(n) = bit {
                readers.entry(n).or_default().push(None);
            }
        }
    }
    let mut by_bits: HashMap<Vec<Bit>, &String> = HashMap::new();
    for (name, net) in &m.netnames {
        if !name.starts_with('$') {
            by_bits.entry(bits(&net.bits)).or_insert(name);
        }
    }
    // Each bit's place in a wire with a name, the plainest wire (no `$`,
    // then the shortest name), for bits that are part of one.
    let mut place: HashMap<u64, (&str, usize)> = HashMap::new();
    for (name, net) in &m.netnames {
        let name = name.trim_start_matches('\\');
        if name.starts_with('$') {
            continue;
        }
        for (k, bit) in bits(&net.bits).into_iter().enumerate() {
            if let Bit::Net(n) = bit {
                let better = |old: &(&str, usize)| (name.contains('$'), name.len(), name) < (old.0.contains('$'), old.0.len(), old.0);
                if place.get(&n).is_none_or(better) {
                    place.insert(n, (name, k));
                }
            }
        }
    }
    let name_of = |b: &[Bit]| -> Option<String> {
        if let Some(n) = by_bits.get(b) {
            return Some(n.trim_start_matches('\\').to_owned());
        }
        // Part of one wire, bits in a row: the wire and where.
        let Bit::Net(first) = b.first()? else { return None };
        let (wire, lo) = *place.get(first)?;
        let in_row = b.iter().enumerate().all(|(k, bit)| matches!(bit, Bit::Net(n) if place.get(n) == Some(&(wire, lo + k))));
        if !in_row {
            // Bits of several wires, or not in a row: the wire of half of
            // them or more.
            let mut count: BTreeMap<&str, usize> = BTreeMap::new();
            for bit in b {
                if let Bit::Net(n) = bit
                    && let Some((w, _)) = place.get(n)
                {
                    *count.entry(w).or_default() += 1;
                }
            }
            let (wire, k) = count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))?;
            return (k * 2 >= b.len()).then(|| wire.to_owned());
        }
        Some(if b.len() == 1 { format!("{wire}_{lo}") } else { format!("{wire}_{lo}_{}", lo + b.len() - 1) })
    };

    let mut groups: Vec<Group> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let unique = |stem: String, taken: &mut HashSet<String>| {
        let stem = plain(&stem);
        let mut out = stem.clone();
        let mut k = 2;
        while !taken.insert(out.clone()) {
            out = format!("{stem}_{k}");
            k += 1;
        }
        out
    };

    // What to make of copies alike: their ports, named.
    let make = |copies: Vec<(String, Vec<String>)>, strip: Vec<Option<String>>, mut module_name: String, what: String, used: &mut HashSet<String>, taken: &mut HashSet<String>| -> Option<Group> {
        // One copy of nearly all of the module is no group: it would only
        // be the module again, a level down.
        if copies.len() == 1 && copies[0].1.len() * 5 > own.len() * 4 {
            return None;
        }
        if let Some(tail) = module_name.strip_prefix(&format!("{module}_"))
            && said(module, tail)
        {
            module_name = format!("{module}_unit");
        }
        let forms: Vec<Canon> = copies.iter().map(|(_, order)| canon(order, cells)).collect();
        if forms.iter().any(|f| f.key != forms[0].key) {
            return None;
        }
        let stripped = |name: Option<String>, k: usize| -> Option<String> {
            match (&strip[k], name) {
                (Some(prefix), Some(name)) => Some(name.strip_prefix(prefix.as_str()).map(str::to_owned).unwrap_or(name)),
                (_, name) => name,
            }
        };
        let mut port_names: HashSet<String> = HashSet::new();
        let mut name_port = |stem: String| {
            let stem = plain(&stem);
            let mut out = stem.clone();
            let mut k = 2;
            while !port_names.insert(out.clone()) {
                out = format!("{stem}_{k}");
                k += 1;
            }
            out
        };
        let inputs: Vec<String> = (0..forms[0].inputs.len())
            .map(|j| {
                let names: Vec<Option<String>> = forms.iter().enumerate().map(|(k, f)| stripped(name_of(&f.inputs[j]), k)).collect();
                name_port(pattern(&names).unwrap_or_else(|| format!("in{j}")))
            })
            .collect();
        // An output: a pin some copy's cell drives that something outside
        // that copy reads.
        let mut outputs = Vec::new();
        let first = &copies[0].1;
        for (i, cell_name) in first.iter().enumerate() {
            let cell = &cells[cell_name];
            for pin in pins_sorted(cell).into_iter().filter(|p| is_out(cell, p)) {
                let read_outside = copies.iter().any(|(_, order)| {
                    let set: HashSet<&str> = order.iter().map(String::as_str).collect();
                    bits(&cells[&order[i]].connections[pin]).iter().any(|bit| {
                        let Bit::Net(n) = bit else { return false };
                        readers.get(n).is_some_and(|rs| rs.iter().any(|r| r.is_none_or(|r| !set.contains(r.as_str()))))
                    })
                });
                if read_outside {
                    let names: Vec<Option<String>> = copies
                        .iter()
                        .enumerate()
                        .map(|(k, (_, order))| stripped(name_of(&bits(&cells[&order[i]].connections[pin])), k))
                        .collect();
                    let stem = pattern(&names).unwrap_or_else(|| format!("{}_{pin}", stripped(Some(cell_name.clone()), 0).unwrap_or_default()));
                    outputs.push((i, pin.clone(), name_port(stem)));
                }
            }
        }
        for (_, order) in &copies {
            for cell in order {
                used.insert(cell.clone());
            }
        }
        let n = copies.len();
        Some(Group {
            module: unique(module_name, taken),
            note: if n == 1 { format!("in {module}: {what}") } else { format!("{n} times in {module}: {what}") },
            copies: copies.into_iter().zip(forms).map(|((name, cells), form)| Copy { name, cells, inputs: form.inputs }).collect(),
            inputs,
            outputs,
            strip: strip.into_iter().next().flatten(),
        })
    };

    // Generate loops: the copies of one, in sets that are alike (the
    // first of a loop is often unlike the rest).
    // Each loop's copies by index: each cell's name past the index, and its name.
    type Copies<'a> = BTreeMap<u64, Vec<(&'a str, &'a String)>>;
    let mut loops: BTreeMap<&str, Copies> = BTreeMap::new();
    for name in &own {
        if let Some((prefix, index, rest)) = generated(name) {
            loops.entry(prefix).or_default().entry(index).or_default().push((rest, name));
        }
    }
    for (prefix, copies) in loops {
        // The copies of one form, and what to take off their names.
        type Alike = (Vec<(String, Vec<String>)>, Vec<Option<String>>);
        let mut alike: BTreeMap<String, Alike> = BTreeMap::new();
        for (index, mut members) in copies {
            members.sort();
            let order: Vec<String> = members.iter().map(|(_, n)| (*n).clone()).collect();
            let rests: Vec<&str> = members.iter().map(|(rest, _)| *rest).collect();
            let key = format!("{rests:?}{}", canon(&order, cells).key);
            let entry = alike.entry(key).or_default();
            entry.0.push((format!("{prefix}_{index}"), order));
            entry.1.push(Some(format!("{prefix}[{index}].")));
        }
        let sets: Vec<_> = alike.into_values().filter(|(list, _)| worth(list)).collect();
        let many = sets.len() > 1;
        for (k, (list, strip)) in sets.into_iter().enumerate() {
            let what = format!("the generate loop `{prefix}`");
            let name = if many { format!("{module}_{prefix}_{}", k + 1) } else { format!("{module}_{prefix}") };
            if let Some(group) = make(list, strip, name, what, &mut used, taken) {
                groups.push(group);
            }
        }
    }

    // Units: a register, or a cell read in two places or more or from
    // outside, with the cells that are read by it alone, and by them
    // alone, and on (its fanout-free cone). Every cell is in one.
    let left: Vec<&String> = own.iter().copied().filter(|n| !used.contains(n.as_str())).collect();
    let left_set: HashSet<&String> = left.iter().copied().collect();
    let only_reader = |name: &String| -> Option<&String> {
        let cell = &cells[name];
        let mut reader: Option<&String> = None;
        for (pin, b) in &cell.connections {
            if !is_out(cell, pin) {
                continue;
            }
            for bit in bits(b) {
                let Bit::Net(n) = bit else { continue };
                for r in readers.get(&n).map(Vec::as_slice).unwrap_or(&[]) {
                    let r = (*r)?;
                    if !left_set.contains(r) {
                        return None;
                    }
                    match reader {
                        None => reader = Some(r),
                        Some(x) if x == r => {}
                        Some(_) => return None,
                    }
                }
            }
        }
        reader
    };
    let is_root = |name: &String| {
        let kind = cells[name].kind.as_str();
        FLOPS.contains(&kind) || kind == "$mem_v2" || only_reader(name).is_none()
    };
    // Each cell's root: up through its one reader until a root.
    let mut owner: HashMap<&String, &String> = HashMap::new();
    for name in &left {
        let mut at = *name;
        let mut path = Vec::new();
        while !is_root(at) {
            if let Some(o) = owner.get(at) {
                at = o;
                break;
            }
            path.push(at);
            at = only_reader(at).expect("not a root");
            if path.len() > left.len() {
                break; // a loop of logic: it stops somewhere
            }
        }
        for p in path {
            owner.insert(p, at);
        }
        owner.insert(*name, owner.get(*name).copied().unwrap_or(at));
    }
    let mut members: HashMap<&String, HashSet<&String>> = HashMap::new();
    for (cell, root) in &owner {
        members.entry(*root).or_default().insert(*cell);
    }
    let mut units: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    for (root, set) in &members {
        if set.len() < 2 {
            continue;
        }
        // In the order met walking back from the root.
        let mut order: Vec<String> = Vec::new();
        let mut seen: HashSet<&String> = HashSet::new();
        fn walk<'a>(at: &'a String, cells: &'a IndexMap<String, JsonCell>, set: &HashSet<&'a String>, driver: &HashMap<u64, &'a String>, seen: &mut HashSet<&'a String>, order: &mut Vec<String>) {
            if !seen.insert(at) {
                return;
            }
            order.push(at.clone());
            let cell = &cells[at];
            for pin in pins_sorted(cell) {
                if is_out(cell, pin) {
                    continue;
                }
                for bit in bits(&cell.connections[pin]) {
                    if let Bit::Net(n) = bit
                        && let Some(d) = driver.get(&n)
                        && set.contains(d)
                    {
                        walk(d, cells, set, driver, seen, order);
                    }
                }
            }
        }
        walk(root, cells, set, &driver, &mut seen, &mut order);
        if order.len() != set.len() {
            continue; // not all reached from the root: leave it be
        }
        let cell = &cells[*root];
        let out_pin = cell.connections.keys().find(|p| is_out(cell, p) && (p.as_str() == "Q" || p.as_str() == "Y"));
        let out = out_pin.map(|p| bits(&cell.connections[p])).unwrap_or_default();
        let name = short(&name_of(&out).unwrap_or_else(|| root.trim_start_matches('\\').to_owned()));
        units.entry(canon(&order, cells).key).or_default().push((name, order));
    }
    // A module with much logic of its own: each register with the logic
    // that feeds only it, if that is enough to be worth one, a module of
    // its own, named for the register.
    let crowded = own.len() > CROWDED;
    let mut singles: Vec<(String, Vec<String>)> = Vec::new();
    for (_, mut copies) in units {
        if !worth(&copies) {
            if crowded {
                singles.extend(copies.into_iter().filter(|(_, order)| order.len() >= LEAST_UNIT && FLOPS.contains(&cells[&order[0]].kind.as_str())));
            }
            continue;
        }
        copies.sort();
        let names: Vec<Option<String>> = copies.iter().map(|(n, _)| Some(n.clone())).collect();
        let stem = pattern(&names).unwrap_or_else(|| copies[0].0.clone());
        let kind = &cells[&copies[0].1[0]].kind;
        let what = if FLOPS.contains(&kind.as_str()) {
            format!("the register `{stem}` and the logic that feeds only it")
        } else {
            format!("`{stem}` and the logic that feeds only it")
        };
        let strip = vec![None; copies.len()];
        if let Some(group) = make(copies, strip, format!("{module}_{stem}"), what, &mut used, taken) {
            groups.push(group);
        }
    }
    // The rest, by the stem of their names: Yosys names a cell for the
    // nearest wire with a name, so the cells of one stem are the logic
    // about that wire. A register's stem goes with its module; another
    // stem with enough cells is a module of its own.
    let mut stems: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if crowded {
        let in_single: HashSet<&String> = singles.iter().flat_map(|(_, order)| order.iter()).collect();
        for name in &own {
            if !used.contains(name.as_str()) && !in_single.contains(name) {
                stems.entry(short(name.trim_start_matches('\\'))).or_default().push((*name).clone());
            }
        }
    }
    let rest: usize = stems.values().map(Vec::len).sum();
    singles.sort();
    let mut joined: HashSet<String> = HashSet::new();
    for (name, mut order) in singles {
        let mut what = format!("the register `{name}` and the logic that feeds only it");
        let called = if said(module, &name) { "reg".to_owned() } else { name.clone() };
        if joined.insert(name.clone())
            && let Some(more) = stems.remove(&name)
        {
            order.extend(more);
            what = format!("the register `{name}` and the logic named for it");
        }
        if let Some(group) = make(vec![(called.clone(), order)], vec![None], format!("{module}_{called}"), what, &mut used, taken) {
            groups.push(group);
        }
    }
    // Stems alike, `w_A0` to `w_A3` the same logic, are one module placed
    // as often: each in the order of its names, the stem taken off.
    let mut alike: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    for (stem, mut order) in stems {
        if order.len() < LEAST_STEM || order.len() * 5 > rest * 4 || said(module, &stem) {
            continue;
        }
        order.sort_by(|a, b| {
            let tail = |n: &String| n.trim_start_matches('\\').strip_prefix(stem.as_str()).map(str::to_owned).unwrap_or_default();
            tail(a).cmp(&tail(b)).then(a.cmp(b))
        });
        alike.entry(canon(&order, cells).key).or_default().push((stem, order));
    }
    for (_, copies) in alike {
        let names: Vec<Option<String>> = copies.iter().map(|(n, _)| Some(n.clone())).collect();
        let stem = if copies.len() > 1 { pattern(&names).unwrap_or_else(|| copies[0].0.clone()) } else { copies[0].0.clone() };
        let what = format!("the logic named for `{stem}`");
        let strip = vec![None; copies.len()];
        if let Some(group) = make(copies, strip, format!("{module}_{stem}"), what, &mut used, taken) {
            groups.push(group);
        }
    }
    // What is left, if still much: by how it is wired.
    if crowded {
        let left: Vec<&String> = own.iter().copied().filter(|n| !used.contains(n.as_str())).collect();
        if left.len() > CROWDED {
            let mut all_stems: HashMap<String, usize> = HashMap::new();
            for n in &left {
                *all_stems.entry(short(n.trim_start_matches('\\'))).or_default() += 1;
            }
            for mut members in clusters(&left, cells, &readers) {
                members.sort();
                let stem = cluster_name(module, &members, &all_stems, left.len(), m, cells, &readers, &name_of);
                let what = format!("logic wired together, named for `{stem}`, what it drives");
                if let Some(group) = make(vec![(stem.clone(), members)], vec![None], format!("{module}_{stem}"), what, &mut used, taken) {
                    groups.push(group);
                }
            }
        }
    }
    groups
}

/// A name for cells grouped by how they are wired: for what they drive.
/// First a port of the module they drive, then a wire with a name they
/// drive that is read elsewhere, the widest; last the stem of their names
/// most their own. Never a name the module's says already, nor a stem of
/// half the module's logic or more.
#[allow(clippy::too_many_arguments)]
fn cluster_name(
    module: &str,
    members: &[String],
    all_stems: &HashMap<String, usize>,
    total: usize,
    m: &JsonModule,
    cells: &IndexMap<String, JsonCell>,
    readers: &HashMap<u64, Vec<Option<&String>>>,
    name_of: &dyn Fn(&[Bit]) -> Option<String>,
) -> String {
    let set: HashSet<&str> = members.iter().map(String::as_str).collect();
    let mut ports: Vec<(usize, String)> = Vec::new();
    let mut wires: Vec<(usize, String)> = Vec::new();
    for name in members {
        let cell = &cells[name];
        for (pin, b) in &cell.connections {
            if !is_out(cell, pin) {
                continue;
            }
            let these = bits(b);
            let outside = these.iter().any(|bit| {
                let Bit::Net(n) = bit else { return false };
                readers.get(n).is_some_and(|rs| rs.iter().any(|r| r.is_none_or(|r| !set.contains(r.as_str()))))
            });
            if !outside {
                continue;
            }
            let Some(wire) = name_of(&these) else { continue };
            if wire.contains('$') || said(module, &wire) {
                continue;
            }
            if m.ports.get(&wire).is_some_and(|p| p.direction != "input") {
                ports.push((these.len(), wire));
            } else {
                wires.push((these.len(), wire));
            }
        }
    }
    let widest = |mut list: Vec<(usize, String)>| {
        list.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        list.into_iter().next().map(|(_, n)| n)
    };
    if let Some(name) = widest(ports).or_else(|| widest(wires)) {
        return name;
    }
    // Deep in the logic: the output port nearest downstream, the widest of
    // those as near.
    let mut seen: HashSet<&str> = set.clone();
    let mut front: Vec<&String> = members.iter().collect();
    let out_ports: Vec<(&String, Vec<Bit>)> = m.ports.iter().filter(|(_, p)| p.direction != "input").map(|(n, p)| (n, bits(&p.bits))).collect();
    while !front.is_empty() {
        let mut nets: HashSet<u64> = HashSet::new();
        for name in &front {
            let cell = &cells[*name];
            for (pin, b) in &cell.connections {
                if is_out(cell, pin) {
                    nets.extend(bits(b).into_iter().filter_map(|bit| if let Bit::Net(n) = bit { Some(n) } else { None }));
                }
            }
        }
        let mut reached: Vec<(usize, &String)> = out_ports
            .iter()
            .filter(|(n, b)| !said(module, n) && b.iter().any(|bit| matches!(bit, Bit::Net(x) if nets.contains(x))))
            .map(|(n, b)| (b.len(), *n))
            .collect();
        if !reached.is_empty() {
            reached.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
            return format!("to_{}", reached[0].1);
        }
        let mut next = Vec::new();
        for n in nets {
            for r in readers.get(&n).into_iter().flatten().flatten() {
                if seen.insert(r.as_str()) {
                    next.push(*r);
                }
            }
        }
        front = next;
    }
    // Or the input port nearest upstream.
    let mut driver: HashMap<u64, &String> = HashMap::new();
    for (name, cell) in cells {
        for (pin, b) in &cell.connections {
            if is_out(cell, pin) {
                for bit in bits(b) {
                    if let Bit::Net(n) = bit {
                        driver.insert(n, name);
                    }
                }
            }
        }
    }
    let in_ports: Vec<(&String, Vec<Bit>)> = m.ports.iter().filter(|(_, p)| p.direction == "input").map(|(n, p)| (n, bits(&p.bits))).collect();
    let mut seen: HashSet<&str> = set.clone();
    let mut front: Vec<&String> = members.iter().collect();
    while !front.is_empty() {
        let mut nets: HashSet<u64> = HashSet::new();
        for name in &front {
            let cell = &cells[*name];
            for (pin, b) in &cell.connections {
                if !is_out(cell, pin) {
                    nets.extend(bits(b).into_iter().filter_map(|bit| if let Bit::Net(n) = bit { Some(n) } else { None }));
                }
            }
        }
        let mut reached: Vec<(usize, &String)> = in_ports
            .iter()
            .filter(|(n, b)| !said(module, n) && b.iter().any(|bit| matches!(bit, Bit::Net(x) if nets.contains(x))))
            .map(|(n, b)| (b.len(), *n))
            .collect();
        if !reached.is_empty() {
            reached.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
            return format!("from_{}", reached[0].1);
        }
        front = nets.into_iter().filter_map(|n| driver.get(&n).copied()).filter(|d| seen.insert(d.as_str())).collect();
        front.sort();
    }
    let mut here: BTreeMap<String, usize> = BTreeMap::new();
    for n in members {
        *here.entry(short(n.trim_start_matches('\\'))).or_default() += 1;
    }
    here.iter()
        .filter(|(s, _)| !said(module, s) && all_stems[*s] * 2 < total)
        .max_by(|a, b| {
            let score = |(s, k): (&String, &usize)| (*k * *k) as f64 / all_stems[s] as f64;
            score(*a).total_cmp(&score(*b)).then(b.0.cmp(a.0))
        })
        .map(|(s, _)| s.clone())
        .unwrap_or_else(|| "part".into())
}

/// Cells in groups by how they are wired. An output pin and the cells
/// that read it are one connection, of weight one over how many read it,
/// a bus as one; the two groups most bound to each other for their sizes
/// are made one, while that is no bigger than `MOST_CLUSTER`. The groups of
/// `LEAST_CLUSTER` cells or more.
fn clusters(left: &[&String], cells: &IndexMap<String, JsonCell>, readers: &HashMap<u64, Vec<Option<&String>>>) -> Vec<Vec<String>> {
    let at: HashMap<&String, usize> = left.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let mut links: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); left.len()];
    for (u, name) in left.iter().enumerate() {
        let cell = &cells[*name];
        for (pin, b) in &cell.connections {
            if !is_out(cell, pin) {
                continue;
            }
            let mut read: Vec<usize> = bits(b)
                .iter()
                .filter_map(|bit| if let Bit::Net(n) = bit { readers.get(n) } else { None })
                .flatten()
                .filter_map(|r| r.and_then(|r| at.get(r)).copied())
                .filter(|v| *v != u)
                .collect();
            read.sort_unstable();
            read.dedup();
            if read.is_empty() {
                continue;
            }
            let weight = 1.0 / read.len() as f64;
            for v in read {
                *links[u].entry(v).or_default() += weight;
                *links[v].entry(u).or_default() += weight;
            }
        }
    }
    let mut members: Vec<Vec<usize>> = (0..left.len()).map(|i| vec![i]).collect();
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for (a, theirs) in links.iter().enumerate() {
            for (&b, &w) in theirs.range(a + 1..) {
                let (sa, sb) = (members[a].len(), members[b].len());
                if sa + sb > MOST_CLUSTER {
                    continue;
                }
                let score = w / (sa * sb) as f64;
                if best.is_none_or(|(s, _, _)| score > s) {
                    best = Some((score, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { break };
        let moved = std::mem::take(&mut members[b]);
        members[a].extend(moved);
        let theirs = std::mem::take(&mut links[b]);
        for (c, w) in theirs {
            links[c].remove(&b);
            if c != a {
                *links[a].entry(c).or_default() += w;
                *links[c].entry(a).or_default() += w;
            }
        }
        links[a].remove(&b);
    }
    members.into_iter().filter(|m| m.len() >= LEAST_CLUSTER).map(|m| m.into_iter().map(|i| left[i].clone()).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module from cells given as (name, type, inputs, output): one bit
    /// each, inputs on A (and B), the output on Y.
    fn module(cells: &[(&str, &str, &[u64], u64)], ports: &[(&str, &str, u64)]) -> JsonModule {
        let cells: Vec<String> = cells
            .iter()
            .map(|(name, kind, ins, out)| {
                let pins = ["A", "B"];
                let mut conns: Vec<String> = ins.iter().zip(pins).map(|(n, p)| format!(r#""{p}": [{n}]"#)).collect();
                conns.push(format!(r#""Y": [{out}]"#));
                let mut dirs: Vec<String> = pins[..ins.len()].iter().map(|p| format!(r#""{p}": "input""#)).collect();
                dirs.push(r#""Y": "output""#.into());
                format!(r#""{name}": {{"type": "{kind}", "parameters": {{}}, "port_directions": {{{}}}, "connections": {{{}}}}}"#, dirs.join(", "), conns.join(", "))
            })
            .collect();
        let ports: Vec<String> = ports.iter().map(|(name, dir, bit)| format!(r#""{name}": {{"direction": "{dir}", "bits": [{bit}]}}"#)).collect();
        let nets: Vec<String> = ports.iter().map(|p| p.replacen(r#""direction": "input", "#, "", 1).replacen(r#""direction": "output", "#, "", 1)).collect();
        serde_json::from_str(&format!(r#"{{"ports": {{{}}}, "cells": {{{}}}, "netnames": {{{}}}}}"#, ports.join(", "), cells.join(", "), nets.join(", "))).expect("a module")
    }

    fn readers(m: &JsonModule) -> HashMap<u64, Vec<Option<&String>>> {
        let mut readers: HashMap<u64, Vec<Option<&String>>> = HashMap::new();
        for (name, cell) in &m.cells {
            for (pin, b) in &cell.connections {
                if !is_out(cell, pin) {
                    for bit in bits(b) {
                        if let Bit::Net(n) = bit {
                            readers.entry(n).or_default().push(Some(name));
                        }
                    }
                }
            }
        }
        for port in m.ports.values().filter(|p| p.direction == "output") {
            for bit in bits(&port.bits) {
                if let Bit::Net(n) = bit {
                    readers.entry(n).or_default().push(None);
                }
            }
        }
        readers
    }

    #[test]
    fn names_said_shortened_and_patterned() {
        assert!(said("RV_DMA_CH_1_r_Left", "r_Left"));
        assert!(said("r_Left", "r_Left"));
        assert!(!said("RV_DMA_CH_1_r_Left", "Left_x"));
        assert!(!said("RV_DMA_CH_1_xr_Left", "r_Left"));
        assert_eq!(short("r_Sh_$adffe_Q"), "r_Sh");
        assert_eq!(short("$auto"), "unit");
        assert_eq!(generated("\\g_entry[3].w_Mask"), Some(("g_entry", 3, "w_Mask")));
        assert_eq!(generated("w_Mask[3]"), None);
        let some = |v: &[&str]| v.iter().map(|s| Some((*s).to_owned())).collect::<Vec<_>>();
        assert_eq!(pattern(&some(&["r_Key_0", "r_Key_1", "r_Key_2"])), Some("r_Key_N".into()));
        assert_eq!(pattern(&some(&["w_A0", "w_A3"])), Some("w_AN".into()));
        assert_eq!(pattern(&some(&["same", "same"])), Some("same".into()));
        assert_eq!(pattern(&some(&["abc", "xyz"])), None);
        assert_eq!(pattern(&[Some("a".into()), None]), None);
    }

    /// Two chains of 25 gates, each gate also reading one wire all 50
    /// read: a wire read by many binds little, so the chains are the
    /// groups, the cell of that wire with one of them.
    #[test]
    fn a_wire_read_by_many_binds_less_than_one_read_by_one() {
        let mut cells: Vec<(String, u64, u64)> = Vec::new();
        for (chain, base) in [("a", 100u64), ("b", 200)] {
            for i in 0..25 {
                cells.push((format!("{chain}{i:02}"), base + i, base + i + 1));
            }
        }
        let list: Vec<(&str, &str, Vec<u64>, u64)> = cells.iter().map(|(n, i, o)| (n.as_str(), "$and", vec![*i, 998], *o)).collect();
        let mut spec: Vec<(&str, &str, &[u64], u64)> = list.iter().map(|(n, k, i, o)| (*n, *k, i.as_slice(), *o)).collect();
        spec.push(("all", "$not", &[999], 998));
        let m = module(&spec, &[]);
        let left: Vec<&String> = m.cells.keys().collect();
        let found = clusters(&left, &m.cells, &readers(&m));
        assert_eq!(found.len(), 2, "{found:?}");
        for group in &found {
            assert!((LEAST_CLUSTER..=MOST_CLUSTER).contains(&group.len()));
            let chains: HashSet<char> = group.iter().filter(|n| *n != "all").map(|n| n.chars().next().expect("a name")).collect();
            assert_eq!(chains.len(), 1, "one chain in a group: {group:?}");
        }
    }

    /// A chain of 100 gates: groups no bigger than the most, each a run
    /// of the chain, none smaller than the least.
    #[test]
    fn clusters_are_runs_of_a_chain_and_no_bigger_than_the_most() {
        let names: Vec<String> = (0..100).map(|i| format!("g{i:03}")).collect();
        let spec: Vec<(&str, &str, &[u64], u64)> = Vec::new();
        let ins: Vec<[u64; 1]> = (0..100u64).map(|i| [10 + i]).collect();
        let mut spec = spec;
        for (i, name) in names.iter().enumerate() {
            spec.push((name.as_str(), "$not", &ins[i], 11 + i as u64));
        }
        let m = module(&spec, &[]);
        let left: Vec<&String> = m.cells.keys().collect();
        let found = clusters(&left, &m.cells, &readers(&m));
        assert!(!found.is_empty());
        for group in &found {
            assert!((LEAST_CLUSTER..=MOST_CLUSTER).contains(&group.len()), "{}", group.len());
            let mut at: Vec<usize> = group.iter().map(|n| n[1..].parse().expect("a number")).collect();
            at.sort_unstable();
            assert!(at.windows(2).all(|w| w[1] == w[0] + 1), "a run: {at:?}");
        }
        let all: HashSet<&String> = found.iter().flatten().collect();
        assert_eq!(all.len(), found.iter().map(Vec::len).sum::<usize>(), "no cell in two groups");
    }

    /// Named for the port the cells drive; deeper, for the port they lead
    /// to; never for what the module's name says.
    #[test]
    fn a_cluster_is_named_for_what_it_drives() {
        // n0 -> n1 -> port o_Sum; n0 drives only a wire with no name.
        let m = module(&[("n0", "$not", &[1], 2), ("n1", "$not", &[2], 3)], &[("i_A", "input", 1), ("o_Sum", "output", 3)]);
        let rd = readers(&m);
        let stems: HashMap<String, usize> = [("n0".to_owned(), 1), ("n1".to_owned(), 1)].into();
        let names = |b: &[Bit]| (b == [Bit::Net(3)]).then(|| "o_Sum".to_owned());
        let name = |module: &str, members: &[&str]| {
            let members: Vec<String> = members.iter().map(|s| (*s).to_owned()).collect();
            cluster_name(module, &members, &stems, 2, &m, &m.cells, &rd, &names)
        };
        assert_eq!(name("top", &["n1"]), "o_Sum");
        assert_eq!(name("top", &["n0"]), "to_o_Sum");
        // The module is named for o_Sum already: then for what feeds it.
        assert_eq!(name("top_o_Sum", &["n1"]), "from_i_A");
    }
}
