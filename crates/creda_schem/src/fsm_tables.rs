//! A state machine set out in tables: for each state and each value of
//! the inputs, the next state and the outputs; the same with the codes
//! of the states; a Karnaugh map of each bit of the next state and of
//! each output, with its sum of products at least cost; the encodings
//! side by side; and the codes no state has, and where each leads.
//!
//! The variables of a map are the bits of the state, the highest first,
//! and then the bits of the inputs the machine reads, each input its
//! highest bit first. A code no state has is a "don't care" in a map:
//! what the machine does there is the encoding's, not the drawing's.

use std::collections::BTreeMap;

use crate::fsm::{Encoding, Fsm};
use crate::fsm_analysis::Analysis;
use crate::model::Module;

/// The most variables a map's equation is worked out for.
pub const MOST_VARIABLES: usize = 10;

/// A function of a map: whether it is 1 in a state, by its number, on a
/// way of the inputs, by its number.
type Function = Box<dyn Fn(usize, usize) -> bool>;

/// What an encoding's sums of products cost: products and literals.
pub type Cost = Option<(usize, u32)>;

/// A product of literals: the variables in `care` are `value`'s bits
/// there, the rest any.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Term {
    pub care: u64,
    pub value: u64,
}

impl Term {
    fn covers(self, minterm: u64) -> bool {
        minterm & self.care == self.value
    }

    fn literals(self) -> u32 {
        self.care.count_ones()
    }
}

/// One function of the variables: a bit of the next state or of an
/// output.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Map {
    /// Such as `next[1]`, `found` or `z[2]`.
    pub name: String,
    /// The minterms that are 1, and those that are "don't care".
    pub ones: Vec<u64>,
    pub dont_care: Vec<u64>,
    /// A sum of products that is 1 on every one and 0 on every zero;
    /// `least` if it is shown to be at least cost: fewest products, and
    /// of those the fewest literals.
    pub terms: Vec<Term>,
    pub least: bool,
}

/// A row of the state table: a state, and on each way of the inputs the
/// next state and the outputs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Row {
    pub name: String,
    pub code: u64,
    /// For each way of the inputs: the name and code of the next state,
    /// and each output's value.
    pub cells: Vec<(String, u64, Vec<u64>)>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Tables {
    /// The width of the state's code.
    pub width: u32,
    /// The variables of the maps, the highest bit first: the state's
    /// bits `q2 q1 q0`, then those of the inputs.
    pub variables: Vec<String>,
    /// Each way of the inputs, as `din=1`; and the outputs by name and
    /// width.
    pub ways: Vec<String>,
    pub outputs: Vec<(String, u32)>,
    pub rows: Vec<Row>,
    /// The maps; empty if there are more variables than
    /// [`MOST_VARIABLES`], or the inputs were not tried every way.
    pub maps: Vec<Map>,
    /// The codes no state has, each with where it leads: none in
    /// one-hot are listed past the first 16, which `more_unused` counts.
    pub unused: Vec<(u64, String)>,
    pub more_unused: u64,
    /// Each encoding with the flip-flops it takes, and the products and
    /// literals of the sums of products of its maps; `None` for those
    /// where there are too many variables to map.
    pub encodings: Vec<(String, u32, Cost)>,
}

/// Every minterm of the variables, the highest bit first, for a state's
/// code and a way of the inputs.
fn minterm(code: u64, width: u32, inputs: &[(String, u32)], way: &BTreeMap<String, u64>) -> u64 {
    let mut minterm = code;
    for (name, bits) in inputs {
        minterm = (minterm << bits) | way.get(name).copied().unwrap_or(0);
    }
    let _ = width;
    minterm
}

/// The prime implicants of `ones` and `dont_care`, by merging.
fn primes(count: usize, ones: &[u64], dont_care: &[u64]) -> Vec<Term> {
    let all = if count >= 64 {
        u64::MAX
    } else {
        (1u64 << count) - 1
    };
    let mut level: Vec<Term> = ones
        .iter()
        .chain(dont_care)
        .map(|minterm| Term {
            care: all,
            value: *minterm,
        })
        .collect();
    level.sort();
    level.dedup();
    let mut primes = Vec::new();
    while !level.is_empty() {
        // Each term merges with the one that differs from it in one bit
        // it cares about, if that is there too.
        let here: std::collections::HashSet<Term> = level.iter().copied().collect();
        let mut merged: std::collections::HashSet<Term> = std::collections::HashSet::new();
        let mut next = Vec::new();
        for term in &level {
            let mut bits = term.care;
            while bits != 0 {
                let bit = bits.isolate_lowest_one();
                bits &= bits - 1;
                let partner = Term {
                    care: term.care,
                    value: term.value ^ bit,
                };
                if here.contains(&partner) {
                    merged.insert(*term);
                    merged.insert(partner);
                    next.push(Term {
                        care: term.care & !bit,
                        value: term.value & !bit,
                    });
                }
            }
        }
        primes.extend(level.iter().filter(|term| !merged.contains(term)));
        next.sort();
        next.dedup();
        level = next;
    }
    primes.sort();
    primes.dedup();
    primes
}

/// A cover of `ones` by `primes`: the fewest, and of those the fewest
/// literals, found by search; or, past `budget` steps of it, a short one
/// found greedily, and `false`.
fn cover(ones: &[u64], primes: &[Term]) -> (Vec<Term>, bool) {
    struct Search<'a> {
        ones: &'a [u64],
        primes: &'a [Term],
        best: Option<(usize, u32, Vec<usize>)>,
        steps: usize,
    }
    const BUDGET: usize = 200_000;
    impl Search<'_> {
        fn go(&mut self, chosen: &mut Vec<usize>, covered: &mut Vec<bool>) {
            self.steps += 1;
            if self.steps > BUDGET {
                return;
            }
            let cost = |chosen: &[usize], primes: &[Term]| {
                (
                    chosen.len(),
                    chosen.iter().map(|n| primes[*n].literals()).sum::<u32>(),
                )
            };
            if let Some((count, _, _)) = &self.best
                && chosen.len() >= *count
                && covered.iter().any(|done| !done)
            {
                return;
            }
            // The one not yet covered that the fewest primes cover.
            let open = (0..self.ones.len())
                .filter(|n| !covered[*n])
                .min_by_key(|n| {
                    self.primes
                        .iter()
                        .filter(|p| p.covers(self.ones[*n]))
                        .count()
                });
            let Some(open) = open else {
                let (count, literals) = cost(chosen, self.primes);
                if self
                    .best
                    .as_ref()
                    .is_none_or(|(c, l, _)| (count, literals) < (*c, *l))
                {
                    self.best = Some((count, literals, chosen.clone()));
                }
                return;
            };
            for (number, prime) in self.primes.iter().enumerate() {
                if !prime.covers(self.ones[open]) {
                    continue;
                }
                let before = covered.clone();
                for (n, minterm) in self.ones.iter().enumerate() {
                    if prime.covers(*minterm) {
                        covered[n] = true;
                    }
                }
                chosen.push(number);
                self.go(chosen, covered);
                chosen.pop();
                *covered = before;
            }
        }
    }
    // The essential primes, each the only one that covers some one, are
    // in every cover: taken first, the search is of what is left.
    let mut essential: Vec<Term> = Vec::new();
    for minterm in ones {
        let mut covering = primes.iter().filter(|prime| prime.covers(*minterm));
        if let (Some(only), None) = (covering.next(), covering.next())
            && !essential.contains(only)
        {
            essential.push(*only);
        }
    }
    let left: Vec<u64> = ones
        .iter()
        .copied()
        .filter(|minterm| !essential.iter().any(|prime| prime.covers(*minterm)))
        .collect();
    let rest: Vec<Term> = primes
        .iter()
        .copied()
        .filter(|prime| {
            !essential.contains(prime) && left.iter().any(|minterm| prime.covers(*minterm))
        })
        .collect();
    let mut search = Search {
        ones: &left,
        primes: &rest,
        best: None,
        steps: 0,
    };
    search.go(&mut Vec::new(), &mut vec![false; left.len()]);
    if search.steps <= BUDGET
        && let Some((_, _, chosen)) = search.best
    {
        let mut terms: Vec<Term> = essential;
        terms.extend(chosen.into_iter().map(|n| rest[n]));
        terms.sort();
        return (terms, true);
    }
    // Greedily: the prime that covers most of what is left.
    let mut left: Vec<u64> = ones.to_vec();
    let mut terms = Vec::new();
    while !left.is_empty() {
        let best = primes
            .iter()
            .max_by_key(|p| {
                (
                    left.iter().filter(|m| p.covers(**m)).count(),
                    std::cmp::Reverse(p.literals()),
                )
            })
            .copied()
            .expect("every one is covered by a prime");
        left.retain(|m| !best.covers(*m));
        terms.push(best);
    }
    terms.sort();
    (terms, false)
}

/// A sum of products written out with the variables' names: `q1 & !din
/// | q0`, `0` or `1`.
pub fn written(terms: &[Term], variables: &[String]) -> String {
    if terms.is_empty() {
        return "0".to_owned();
    }
    let count = variables.len();
    let products: Vec<String> = terms
        .iter()
        .map(|term| {
            let literals: Vec<String> = (0..count)
                .filter(|place| term.care >> (count - 1 - place) & 1 == 1)
                .map(|place| match term.value >> (count - 1 - place) & 1 {
                    1 => variables[place].clone(),
                    _ => format!("!{}", variables[place]),
                })
                .collect();
            match literals.is_empty() {
                true => "1".to_owned(),
                false => literals.join(" & "),
            }
        })
        .collect();
    products.join(" | ")
}

/// A sum of products for a function of `count` variables that is 1 at
/// `ones`, may be anything at `dont_care`, and is 0 elsewhere; and
/// whether it is shown to be at least cost.
pub fn least_cover(count: usize, ones: &[u64], dont_care: &[u64]) -> (Vec<Term>, bool) {
    let primes = primes(count, ones, dont_care);
    cover(ones, &primes)
}

/// The tables of a machine, from what trying it found.
pub fn tables(module: &Module, fsm: &Fsm, analysis: &Analysis) -> Tables {
    // The module's own ports are what trying it found already.
    let _ = module;
    build(fsm, analysis, true)
}

/// The same, with the encodings side by side if `compare`.
fn build(fsm: &Fsm, analysis: &Analysis, compare: bool) -> Tables {
    let (width, codes) = crate::lower_fsm::codes(fsm);
    let mut tables = Tables {
        width,
        outputs: analysis.outputs.clone(),
        ..Tables::default()
    };
    tables.variables = (0..width).rev().map(|bit| format!("q{bit}")).collect();
    for (name, bits) in &analysis.read {
        match bits {
            1 => tables.variables.push(name.clone()),
            _ => tables
                .variables
                .extend((0..*bits).rev().map(|bit| format!("{name}[{bit}]"))),
        }
    }
    tables.ways = analysis
        .values
        .iter()
        .map(|way| {
            let parts: Vec<String> = way
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            parts.join(" ")
        })
        .collect();
    for (number, state) in fsm.states.iter().enumerate() {
        let cells = (0..analysis.values.len())
            .map(|way| {
                let next = analysis.goes[number][way];
                (
                    fsm.states[next].name.clone(),
                    codes[next],
                    analysis.shows[number][way].clone(),
                )
            })
            .collect();
        tables.rows.push(Row {
            name: state.name.clone(),
            code: codes[number],
            cells,
        });
    }

    // The maps: of each bit of the next state, then of each output.
    let count = tables.variables.len();
    if analysis.every_way && count <= MOST_VARIABLES {
        let used: Vec<u64> = codes.clone();
        let mut dont_care = Vec::new();
        for code in 0..1u64 << width {
            if !used.contains(&code) {
                for way in &analysis.values {
                    dont_care.push(minterm(code, width, &analysis.read, way));
                }
            }
        }
        let mut functions: Vec<(String, Function)> = Vec::new();
        for bit in (0..width).rev() {
            let codes = codes.clone();
            let goes = analysis.goes.clone();
            functions.push((
                format!("next[{bit}]"),
                Box::new(move |state, way| codes[goes[state][way]] >> bit & 1 == 1),
            ));
        }
        for (output, (name, bits)) in analysis.outputs.iter().enumerate() {
            for bit in (0..*bits).rev() {
                let shows = analysis.shows.clone();
                let name = match bits {
                    1 => name.clone(),
                    _ => format!("{name}[{bit}]"),
                };
                functions.push((
                    name,
                    Box::new(move |state, way| shows[state][way][output] >> bit & 1 == 1),
                ));
            }
        }
        for (name, function) in functions {
            let mut ones = Vec::new();
            for (number, code) in codes.iter().enumerate() {
                for (w, way) in analysis.values.iter().enumerate() {
                    if function(number, w) {
                        ones.push(minterm(*code, width, &analysis.read, way));
                    }
                }
            }
            ones.sort();
            let primes = primes(count, &ones, &dont_care);
            let (terms, least) = cover(&ones, &primes);
            tables.maps.push(Map {
                name,
                ones,
                dont_care: dont_care.clone(),
                terms,
                least,
            });
        }
    }

    // The codes no state has.
    let start = fsm
        .state(&fsm.start)
        .map_or("the start".to_owned(), |state| state.name.clone());
    let leads = match fsm.safe {
        true => format!("goes to {start}"),
        false => "stays".to_owned(),
    };
    let all = match width < 64 {
        true => 1u64 << width,
        false => u64::MAX,
    };
    let unused_count = all - codes.len() as u64;
    let mut code = 0;
    while tables.unused.len() < 16 && code < all {
        if !codes.contains(&code) {
            tables.unused.push((code, leads.clone()));
        }
        code += 1;
    }
    tables.more_unused = unused_count - tables.unused.len() as u64;

    // Each encoding: its flip-flops, and what its maps' sums of products
    // cost. What trying the machine found is the same for each.
    if compare {
        for (name, encoding) in [
            ("binary", Encoding::Binary),
            ("gray", Encoding::Gray),
            ("one-hot", Encoding::OneHot),
        ] {
            let mut other = fsm.clone();
            other.encoding = encoding;
            let flops = crate::lower_fsm::codes(&other).0;
            let made = build(&other, analysis, false);
            let cost = (!made.maps.is_empty()).then(|| {
                let products = made.maps.iter().map(|map| map.terms.len()).sum();
                let literals = made
                    .maps
                    .iter()
                    .flat_map(|map| &map.terms)
                    .map(|term| term.literals())
                    .sum();
                (products, literals)
            });
            tables.encodings.push((name.to_owned(), flops, cost));
        }
    }
    tables
}
