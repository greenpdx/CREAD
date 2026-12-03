//! The setup report of a run read and taken apart: `tests/timing/` holds
//! four of its paths (a register to a register that fails, one to an
//! SRAM's pin, a reset's recovery check and one from an input port), the
//! first of its failing endpoints, and the netlist's registers they name.

use std::collections::HashSet;

use creda_flow::timing::{
    Kind, analyse, kind_of, made_up, parse_paths, parse_violators, register_names, to_json, to_text,
};
use serde_json::json;

const REPORT: &str = include_str!("timing/max.rpt");
const VIOLATORS: &str = include_str!("timing/violator_list.rpt");
const NETLIST: &str = include_str!("timing/netlist.v");

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn a_failing_path_is_read_part_by_part() {
    let paths = parse_paths(REPORT);
    assert_eq!(paths.len(), 4);
    let path = &paths[0];
    assert_eq!(
        (path.start.as_str(), path.end.as_str()),
        ("_36968_", "_36296_")
    );
    assert_eq!(path.group, "i_Clk");
    assert!(near(path.slack, -3.681_096));
    assert!(near(path.allowed, 25.0));
    assert!(near(path.arrival, 31.233_179));
    assert!(near(path.required, 27.552_082));
    // the clock reaches the start 2.96 ns after its edge, the end 2.68
    assert!(near(path.launch_clock, 2.961_296));
    assert!(near(path.capture_clock, 2.682_903));
    assert!(near(path.uncertainty, -0.25));
    assert!(near(path.end_time, -0.096_768));
    assert_eq!(path.end_pin, "_36296_/D");
    // it starts at the register's output, which drives the net named so
    let first = &path.stages[0];
    assert_eq!((first.pin.as_str(), first.kind), ("_36968_/Q", Kind::Start));
    assert_eq!(first.net, "u_soc.u_core.o_Dbg_State[1]");
    assert!(near(first.delay, 0.466_635));
    // 21 delay cells, 13.88 ns of it
    let delays: Vec<_> = path
        .stages
        .iter()
        .filter(|stage| stage.kind == Kind::Delay)
        .collect();
    assert_eq!(delays.len(), 21);
    assert!((delays.iter().map(|stage| stage.delay).sum::<f64>() - 13.88).abs() < 0.01);
    // the parts add up to when it arrives
    let parts: f64 = path
        .stages
        .iter()
        .map(|stage| stage.delay + stage.wire)
        .sum::<f64>()
        + path.end_wire;
    assert!(near(path.launch_clock + parts, path.arrival));
}

#[test]
fn paths_to_a_macro_from_a_port_and_to_a_reset_are_read() {
    let paths = parse_paths(REPORT);
    let sram = &paths[1];
    assert_eq!(sram.end, "u_soc.u_data.u_m0");
    assert_eq!(sram.end_pin, "u_soc.u_data.u_m0/din0[31]");
    assert!(near(sram.slack, -2.682_809));
    assert!(
        sram.capture_clock > 2.0,
        "the clock reaches the SRAM at its clk0"
    );

    let reset = &paths[2];
    assert!(reset.is_reset());
    assert_eq!(reset.group, "asynchronous");
    assert!(near(reset.slack, 15.732_133));
    assert_eq!(reset.end_pin, "_36071_/RESET_B");

    let port = &paths[3];
    assert!(port.from_port());
    assert!(near(port.input_delay, 5.0));
    assert!(near(port.launch_clock, 0.0));
    assert_eq!(port.stages[0].pin, "i_Debug_En");
    let parts: f64 = port
        .stages
        .iter()
        .map(|stage| stage.delay + stage.wire)
        .sum::<f64>()
        + port.end_wire;
    assert!(near(port.input_delay + parts, port.arrival));
}

#[test]
fn failing_endpoints_and_the_registers_names() {
    let violators = parse_violators(VIOLATORS);
    assert_eq!(violators.len(), 46);
    assert_eq!(violators[0].check, "setup reg-reg");
    assert_eq!(
        (violators[0].start.as_str(), violators[0].end.as_str()),
        ("_36968_/Q", "_36296_/D")
    );
    assert!(near(violators[0].slack, -3.681_096));

    let wanted: HashSet<String> = ["_36968_", "_36296_", "u_soc.u_data.u_m0", "nothing"]
        .map(str::to_owned)
        .into();
    let names = register_names(NETLIST, &wanted);
    assert_eq!(
        names.get("_36968_").map(String::as_str),
        Some("u_soc.u_core.o_Dbg_State[1]")
    );
    assert_eq!(
        names.get("_36296_").map(String::as_str),
        Some("u_soc.u_core.o_Dbg_PC[29]")
    );
    assert!(!names.contains_key("nothing"));
}

#[test]
fn cells_are_told_apart_by_what_they_are_for() {
    assert_eq!(
        kind_of("sky130_fd_sc_hd__clkdlybuf4s25_1", "fanout4562"),
        Kind::Delay
    );
    assert_eq!(
        kind_of("sky130_fd_sc_hd__dlygate4sd3_1", "hold12"),
        Kind::Hold
    );
    assert_eq!(
        kind_of("sky130_fd_sc_hd__buf_4", "load_slew3660"),
        Kind::Buffer
    );
    assert_eq!(
        kind_of("sky130_fd_sc_hd__clkbuf_4", "wire886"),
        Kind::Buffer
    );
    assert_eq!(kind_of("sky130_fd_sc_hd__or4b_2", "_18473_"), Kind::Logic);
    assert_eq!(
        kind_of("gf180mcu_fd_sc_mcu7t5v0__dlya_1", "fanout9"),
        Kind::Delay
    );
    assert!(made_up("_16790_") && made_up("net3655") && made_up("u_soc._12_"));
    assert!(!made_up("u_soc.u_core.o_Dbg_State[1]") && !made_up("network"));
}

#[test]
fn what_fails_grouped_and_what_might_help() {
    let analysis = analyse(REPORT, Some(VIOLATORS), Some(NETLIST));
    assert!(!analysis.met);
    assert_eq!(analysis.failing, 46);
    assert!(near(analysis.worst.unwrap(), -3.681_096));
    assert!(near(analysis.allowed.unwrap(), 25.0));
    // grouped by the registers, by the design's names, the worst first
    let first = &analysis.groups[0];
    assert_eq!(first.start, "u_soc.u_core.o_Dbg_State[1]");
    assert!(
        first.end.starts_with("u_soc.u_core.o_Dbg_PC["),
        "{}",
        first.end
    );
    assert_eq!(
        analysis
            .groups
            .iter()
            .map(|group| group.count)
            .sum::<usize>(),
        46
    );
    assert_eq!(analysis.starts[0].0, "u_soc.u_core.o_Dbg_State[1]");
    assert_eq!(analysis.starts[0].1, 40);
    // the register file's write data, one bus with the bits that fail
    assert!(
        analysis
            .starts
            .iter()
            .any(|(start, _, _)| start.starts_with("u_soc.u_core.u_rf.u_wd.o_Q["))
    );
    // the failing paths shown, one of each kind: here the PC and the SRAM
    assert_eq!(analysis.slowest.len(), 2);
    assert_eq!(analysis.slowest[0].end, "u_soc.u_core.o_Dbg_PC[29]");
    assert_eq!(analysis.slowest[1].end, "u_soc.u_data.u_m0/din0[31]");

    let titles: Vec<&str> = analysis
        .suggestions
        .iter()
        .map(|one| one.title.as_str())
        .collect();
    assert_eq!(titles[0], "Delay cells are used as buffers");
    let delay = &analysis.suggestions[0];
    assert_eq!(
        delay.setting,
        Some((
            "EXTRA_EXCLUDED_CELLS".to_owned(),
            json!(["sky130_fd_sc_hd__clkdlybuf4s25*"])
        ))
    );
    assert!(delay.gain.unwrap() > 5.0);
    assert!(titles.contains(&"Most failing paths start at u_soc.u_core.o_Dbg_State[1]"));
    assert!(titles.contains(&"The logic fits; the rest is buffers, wires and clock"));
    assert!(
        titles
            .iter()
            .any(|title| title.starts_with("A signal goes through")
                || title.contains("buffers in a row"))
    );
    let clock = analysis.suggestions.last().unwrap();
    assert_eq!(clock.title, "As built, it works at 28.68 ns (34.9 MHz)");
    assert_eq!(
        clock.setting,
        Some(("CLOCK_PERIOD".to_owned(), json!(28.7)))
    );

    let text = to_text(&analysis, true);
    assert!(
        text.starts_with("timing not met: 46 paths fail, worst -3.68 ns of 25.00 ns"),
        "{text}"
    );
    assert!(text.contains("Every failing endpoint (46):"));
    assert!(text.contains("setting: EXTRA_EXCLUDED_CELLS=[\"sky130_fd_sc_hd__clkdlybuf4s25*\"]"));
    let shown = to_json(&analysis);
    assert_eq!(shown["failing"], 46);
    assert_eq!(shown["slowest"][0]["stages"][0]["kind"], "start");
    assert_eq!(
        shown["suggestions"][0]["setting"]["key"],
        "EXTRA_EXCLUDED_CELLS"
    );
}

#[test]
fn when_nothing_fails_the_slowest_are_shown() {
    // only the paths that are met, and no failing endpoints
    let met: String = REPORT
        .split("Startpoint: ")
        .skip(1)
        .filter(|block| block.contains("slack (MET)"))
        .map(|block| format!("Startpoint: {block}"))
        .collect();
    let analysis = analyse(&met, Some(""), None);
    assert!(analysis.met);
    assert_eq!(analysis.failing, 0);
    assert!(analysis.groups.is_empty());
    assert_eq!(analysis.slowest.len(), 2);
    assert!(analysis.slowest[0].path.slack <= analysis.slowest[1].path.slack);
    // without the netlist, the registers go by their instance names
    assert_eq!(analysis.slowest[0].end, "_36071_/RESET_B");
    let clock = analysis.suggestions.last().unwrap();
    assert!(
        clock.title.starts_with("15.73 ns to spare"),
        "{}",
        clock.title
    );
    assert_eq!(clock.setting, None);
    assert!(
        to_text(&analysis, false)
            .starts_with("timing met: 15.73 ns to spare of 25.00 ns (40.0 MHz)")
    );
}

#[test]
fn a_report_with_no_paths_says_so() {
    let analysis = analyse("nothing here\n", None, None);
    assert!(analysis.slowest.is_empty() && analysis.suggestions.is_empty());
    assert_eq!(to_text(&analysis, false), "no paths in the report\n");
}
