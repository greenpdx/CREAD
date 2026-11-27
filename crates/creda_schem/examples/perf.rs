//! Times what the editor does on a large schematic made by rule.
//!
//!   cargo run --release -p creda_schem --example perf [columns rows]
//!
//! The default, 50 by 40, is 2,000 instances.

use std::time::Instant;

use creda_schem::editor::{Button, Editor, Tool};
use creda_schem::file::write_module;
use creda_schem::generate::{PITCH, grid};

/// The time one run of `action` takes, in milliseconds: the median of
/// several.
fn time<T>(runs: usize, mut action: impl FnMut() -> T) -> f64 {
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            std::hint::black_box(action());
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn main() {
    let numbers: Vec<i32> = std::env::args()
        .skip(1)
        .filter_map(|text| text.parse().ok())
        .collect();
    let (columns, rows) = match numbers[..] {
        [columns, rows] => (columns, rows),
        _ => (50, 40),
    };
    let module = grid("big", columns, rows);
    println!(
        "{} instances, {} wires, {} nets, {} ports",
        module.instances.len(),
        module.geometry.wires.len(),
        module.nets.len(),
        module.ports.len()
    );
    let project = creda_schem::Project {
        name: "big".into(),
        top: "big".into(),
        modules: [("big".to_owned(), module.clone())].into(),
    };
    let (width, height) = (1280.0, 720.0);
    let row = |what: &str, ms: f64| println!("{what:<58}{ms:>9.3} ms");

    row("write the file", time(5, || write_module(&module).len()));
    row(
        "lower the project to a netlist, as the problems list does",
        time(5, || creda_schem::lower(&project).is_ok()),
    );
    row(
        "open: check the module and build the scene",
        time(3, || Editor::new(module.clone(), width, height, 1).unwrap()),
    );
    let mut editor = Editor::new(module, width, height, 1).unwrap();
    println!("fitted at {:.2} pixels to a unit", editor.view().zoom);

    let fitted = editor.items().len();
    row(
        &format!("a frame with everything in view ({fitted} items)"),
        time(21, || editor.items().len()),
    );
    // Zoom and pan are a change of view and a frame.
    let mut step = 0;
    row(
        "a frame of zooming, everything in view",
        time(41, || {
            step += 1;
            let factor = if step % 2 == 0 { 1.05 } else { 1.0 / 1.05 };
            editor.wheel(640.0, 360.0, factor);
            editor.items().len()
        }),
    );
    editor.fit();
    editor.wheel(640.0, 360.0, 16.0 / editor.view().zoom);
    let near = editor.items().len();
    row(
        &format!("a frame at 16 pixels to a unit ({near} items)"),
        time(21, || editor.items().len()),
    );
    editor.pointer_down(1.0, 1.0, Button::Middle, false);
    let mut x = 1.0;
    row(
        "a frame of panning at 16 pixels to a unit",
        time(41, || {
            x += 7.0;
            editor.pointer_move(x, 1.0 + x / 3.0);
            editor.items().len()
        }),
    );
    editor.pointer_up(x, 1.0);

    // The pointer over the sheet with the wire tool: what would it
    // connect to?
    editor.set_tool(Tool::Wire);
    row(
        "a frame of the wire tool following the pointer",
        time(41, || {
            x += 5.0;
            editor.pointer_move(x % width, 300.0);
            (editor.status().hover, editor.items().len())
        }),
    );

    // Dragging one gate: each frame shows where it and its wires would
    // go.
    editor.set_tool(Tool::Select);
    editor.fit();
    let zoom = editor.view().zoom;
    let origin = editor.view().origin;
    let screen = |x: f64, y: f64| ((x - origin.0) * zoom, (y - origin.1) * zoom);
    let gate = (f64::from(PITCH.0 * 3) + 2.0, f64::from(PITCH.1 * 3) + 1.5);
    let from = screen(gate.0, gate.1);
    editor.pointer_down(from.0, from.1, Button::Left, false);
    assert_eq!(
        editor.status().selection.len(),
        1,
        "a gate is under the pointer"
    );
    let mut by = 0.0;
    row(
        "a frame of dragging one gate, everything in view",
        time(21, || {
            by += 6.0;
            editor.pointer_move(from.0 + by, from.1 + by);
            editor.items().len()
        }),
    );
    row(
        "letting it go: the edit, checked, and the scene again",
        time(1, || editor.pointer_up(from.0 + by, from.1 + by)),
    );
    println!(
        "    {}",
        editor
            .message()
            .unwrap_or("the move was made, wires and all")
    );
    row("undo", time(1, || editor.undo()));
    row("the list of problems", time(5, || editor.problems().len()));
}
