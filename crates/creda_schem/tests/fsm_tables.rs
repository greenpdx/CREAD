//! A state machine in tables: the state table, the maps of its next
//! state and outputs with their sums of products, the codes no state
//! has, and the encodings side by side.

use std::collections::BTreeMap;

use creda_schem::file::read_module;
use creda_schem::fsm::Encoding;
use creda_schem::fsm_analysis::analyse;
use creda_schem::fsm_tables::{Tables, Term, tables, written};
use creda_schem::model::Module;

/// A row of the state table as the test reads it: the state, its code,
/// and on each way of the inputs the next state and the outputs.
type StateRow = (String, u64, Vec<(String, Vec<u64>)>);

fn detector() -> Module {
    read_module(include_str!("fsm_detector_code.ron")).unwrap()
}

fn of(module: &Module) -> Tables {
    let fsm = module.fsm.as_ref().unwrap();
    tables(module, fsm, &analyse(module, fsm).unwrap())
}

fn equations(tables: &Tables) -> Vec<(String, String, bool)> {
    tables
        .maps
        .iter()
        .map(|map| {
            (
                map.name.clone(),
                written(&map.terms, &tables.variables),
                map.least,
            )
        })
        .collect()
}

#[test]
fn the_detector_in_tables() {
    let found = of(&detector());
    assert_eq!(found.width, 2);
    assert_eq!(found.variables, ["q1", "q0", "din"]);
    assert_eq!(found.ways, ["din=0", "din=1"]);
    assert_eq!(
        found.outputs,
        [("code".to_owned(), 2), ("found".to_owned(), 1)]
    );
    // Each state, and where it goes on 0 and on 1, with the outputs.
    let rows: Vec<StateRow> = found
        .rows
        .iter()
        .map(|row| {
            let cells = row
                .cells
                .iter()
                .map(|(name, _, shows)| (name.clone(), shows.clone()))
                .collect();
            (row.name.clone(), row.code, cells)
        })
        .collect();
    let cell = |name: &str, code: u64, found: u64| (name.to_owned(), vec![code, found]);
    assert_eq!(
        rows,
        [
            (
                "none".to_owned(),
                0,
                vec![cell("none", 0, 0), cell("one", 0, 0)]
            ),
            (
                "one".to_owned(),
                1,
                vec![cell("one_zero", 1, 0), cell("one", 1, 0)]
            ),
            (
                "one_zero".to_owned(),
                2,
                vec![cell("none", 2, 0), cell("one_zero_one", 2, 0)]
            ),
            (
                "one_zero_one".to_owned(),
                3,
                vec![cell("one_zero", 3, 0), cell("one", 3, 1)]
            ),
        ]
    );
    // Worked out by hand: q1 q0 din.
    let wanted = [
        ("next[1]", "q0 & !din | q1 & !q0 & din"),
        ("next[0]", "din"),
        ("code[1]", "q1"),
        ("code[0]", "q0"),
        ("found", "q1 & q0 & din"),
    ];
    let got = equations(&found);
    assert_eq!(got.len(), wanted.len());
    for ((name, equation, least), (want_name, want)) in got.iter().zip(wanted) {
        assert_eq!(
            (name.as_str(), equation.as_str(), *least),
            (want_name, want, true)
        );
    }
    // Every code is a state's.
    assert!(found.unused.is_empty());
    // Two flip-flops in binary and Gray, four one-hot.
    let flops: Vec<(&str, u32)> = found
        .encodings
        .iter()
        .map(|(name, flops, _)| (name.as_str(), *flops))
        .collect();
    assert_eq!(flops, [("binary", 2), ("gray", 2), ("one-hot", 4)]);
    // Binary, from the equations above: six products, eleven literals.
    assert_eq!(found.encodings[0].2, Some((6, 11)));
    assert!(found.encodings.iter().all(|(_, _, cost)| cost.is_some()));
}

#[test]
fn codes_no_state_has_are_dont_care_and_lead_where_the_machine_says() {
    // Three states of the four codes of two bits.
    let mut module = detector();
    let fsm = module.fsm.as_mut().unwrap();
    fsm.states.retain(|state| state.id != "s_onezeroone");
    fsm.transitions
        .retain(|each| each.from != "s_onezeroone" && each.to != "s_onezeroone");
    let found = of(&module);
    assert_eq!(found.unused, [(3, "stays".to_owned())]);
    // Code 3 is "don't care" in each map, on both ways of din.
    assert!(found.maps.iter().all(|map| map.dont_care == [6, 7]));
    module.fsm.as_mut().unwrap().safe = true;
    assert_eq!(of(&module).unused, [(3, "goes to none".to_owned())]);
    // One-hot: every code but four is unused; sixteen are listed.
    module.fsm.as_mut().unwrap().encoding = Encoding::OneHot;
    let found = of(&module);
    assert_eq!(found.width, 3);
    assert_eq!(found.unused.len(), 5, "eight codes, three states");
    assert_eq!(found.more_unused, 0);
}

#[test]
fn a_sum_of_products_is_at_least_cost() {
    // f(a, b, c) = 1 at 0, 1, 2, 5, 6, 7: cyclic, with two covers of
    // three products and six literals, none smaller.
    use creda_schem::fsm_tables::least_cover;
    let ones = [0, 1, 2, 5, 6, 7];
    let (terms, least) = least_cover(3, &ones, &[]);
    assert!(least);
    assert_eq!(terms.len(), 3);
    assert_eq!(
        terms.iter().map(|term| term.care.count_ones()).sum::<u32>(),
        6
    );
    for minterm in 0..8u64 {
        let one = terms
            .iter()
            .any(|term: &Term| minterm & term.care == term.value);
        assert_eq!(one, ones.contains(&minterm), "{minterm}");
    }
    // With "don't care", fewer: 1 at 1 and 3, don't care at 5 and 7, is
    // c alone.
    let (terms, _) = least_cover(3, &[1, 3], &[5, 7]);
    let names = ["a", "b", "c"].map(String::from);
    assert_eq!(written(&terms, &names), "c");
    // Nothing is 0; everything is 1.
    assert_eq!(written(&least_cover(2, &[], &[]).0, &names[..2]), "0");
    assert_eq!(
        written(&least_cover(2, &[0, 1, 2, 3], &[]).0, &names[..2]),
        "1"
    );
}

/// Each map's sum of products, on every minterm that is not "don't care",
/// is what the state table says: for machines made at random.
#[test]
fn every_map_is_its_table() {
    let mut seed = 5u64;
    let mut next = || {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let mut checked = 0;
    for _ in 0..200 {
        let mut module = detector();
        let fsm = module.fsm.as_mut().unwrap();
        // Shuffled targets and conditions, and an encoding at random.
        let conditions = ["din", "!din", "", "din & 1", "0"];
        for transition in fsm.transitions.iter_mut() {
            transition.to = fsm.states[(next() % 4) as usize].id.clone();
            transition.when = conditions[(next() % 5) as usize].to_owned();
        }
        fsm.encoding = [Encoding::Binary, Encoding::Gray, Encoding::OneHot][(next() % 3) as usize];
        let found = of(&module);
        let variables = found.variables.len();
        for map in &found.maps {
            for minterm in 0..1u64 << variables {
                if map.dont_care.contains(&minterm) {
                    continue;
                }
                let sum = map
                    .terms
                    .iter()
                    .any(|term| minterm & term.care == term.value);
                assert_eq!(
                    sum,
                    map.ones.contains(&minterm),
                    "{} at {minterm}",
                    map.name
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 9_000, "{checked}");
    let _ = BTreeMap::<u8, u8>::new();
}
