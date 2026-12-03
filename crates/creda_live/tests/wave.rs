//! The waveform of a known run, as display lists kept in files, and
//! what the pointer does to the view.

use std::path::{Path, PathBuf};

use creda_live::Session;
use creda_live::wave::{AXIS, Act, GUTTER, ROW, Wave, What, window};
use creda_schem::draw::{Item, Style, dump};
use creda_schem::file::read_project;
use creda_schem::model::Radix;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The counter of `tests/projects`, driven as its testbench drives it.
fn counter() -> Session {
    let dir = root().join("tests/projects/counter");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let project = read_project(
        &read(dir.join("creda.toml")),
        &[(
            "counter.ron".to_owned(),
            read(dir.join("modules/counter.ron")),
        )],
    )
    .unwrap();
    let bench = creda_live::bench::read(&read(dir.join("bench.ron"))).unwrap();
    Session::replay(&project, &bench, &mut |_| {}).unwrap()
}

/// A wave of the counter's clock, enable, count in hex, wrap, and the
/// adder's output in decimal.
fn wave() -> Wave {
    let mut wave = Wave::new(800.0, 200.0);
    wave.set_probes(vec![
        ("b_clk".into(), "p_clk".into(), "clk".into(), Radix::Hex),
        ("b_en".into(), "p_en".into(), "en".into(), Radix::Hex),
        ("b_q".into(), "p_q".into(), "q".into(), Radix::Hex),
        ("b_wrap".into(), "p_wrap".into(), "wrap".into(), Radix::Hex),
        ("b_next".into(), "n_next".into(), "next".into(), Radix::Dec),
    ]);
    wave
}

/// Asks the session for what the wave needs, as the page asks the
/// worker.
fn refresh(wave: &mut Wave, session: &Session) {
    wave.set_window(window(session, &wave.request()));
}

fn golden(name: &str, wave: &Wave) {
    let text = dump(&wave.items());
    let path = root()
        .join("crates/creda_live/tests/golden")
        .join(format!("{name}.txt"));
    if std::env::var_os("CREDA_BLESS").is_some() {
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("{} is missing; run with CREDA_BLESS=1", path.display()));
    if kept != text {
        let line = kept.lines().zip(text.lines()).position(|(a, b)| a != b);
        let line = line.unwrap_or(kept.lines().count().min(text.lines().count()));
        panic!(
            "{name}.txt differs from line {}:\n  kept: {:?}\n  now:  {:?}\nrun with CREDA_BLESS=1 if the change is meant",
            line + 1,
            kept.lines().nth(line),
            text.lines().nth(line)
        );
    }
}

fn count(items: &[Item], wanted: Style) -> usize {
    let style = |item: &Item| match item {
        Item::Grid { .. } => Style::Grid,
        Item::Line { style, .. }
        | Item::Rect { style, .. }
        | Item::Text { style, .. }
        | Item::Marker { style, .. }
        | Item::Circle { style, .. } => *style,
    };
    items.iter().filter(|item| style(item) == wanted).count()
}

#[test]
fn the_counter_draws_as_kept_at_three_zooms() {
    let session = counter();
    let mut wave = wave();
    refresh(&mut wave, &session);

    // As it opens: four pixels to a time unit, the end of the run at the
    // right. Every edge of the clock is drawn, and the count's values
    // are written in their boxes.
    refresh(&mut wave, &session);
    golden("counter-near", &wave);
    let near = wave.items();
    assert_eq!(
        count(&near, Style::WaveBusy),
        0,
        "nothing is too busy to draw"
    );
    assert!(count(&near, Style::WaveText) > 20, "values are written");

    // The whole run in view: 2,610 units in 670 pixels. The clock is a
    // band, since each column holds an edge or more; the count changes
    // every tenth unit, two or three columns apart, so its boxes are
    // drawn but are too narrow to write in.
    wave.fit();
    refresh(&mut wave, &session);
    golden("counter-all", &wave);
    let all = wave.items();
    assert!(count(&all, Style::WaveBusy) >= 1);
    assert!(count(&all, Style::WaveText) < 5);

    // Close in on the start, with the cursor where the reset lets go and
    // a marker half a cycle on: the count is unknown, then zero, then
    // counts.
    wave.wheel(GUTTER, 0.25 / wave.view().1 * 100.0);
    let (x, _) = (GUTTER + 20.0 * wave.view().1, 0.0);
    wave.pointer_down(x, 60.0, false);
    wave.pointer_up(x, 60.0);
    let later = GUTTER + 25.0 * wave.view().1;
    wave.pointer_down(later, 60.0, true);
    wave.pointer_up(later, 60.0);
    assert_eq!((wave.cursor(), wave.marker()), (Some(20), Some(25)));
    refresh(&mut wave, &session);
    golden("counter-start", &wave);
    let start = wave.items();
    assert_eq!(
        count(&start, Style::WaveUnknown),
        3,
        "before the reset: q, wrap which is made from it, and next"
    );
    assert_eq!(
        count(&start, Style::WaveCursor),
        2,
        "the cursor's line and its time"
    );
    assert_eq!(count(&start, Style::WaveMarker), 1);
    assert_eq!(
        wave.at_cursor(),
        [
            Some("0".into()),
            Some("1".into()),
            Some("00".into()),
            Some("0".into()),
            Some("1".into())
        ],
        "at 20: the clock has just fallen, en is set, the count is 0, next is 1 in decimal"
    );
    assert!(start.contains(&Item::Text {
        at: (GUTTER - 6.0, AXIS / 2.0 - 1.0),
        text: "14  \u{394} 5".into(), // cursor 0x14 (20), marker 5 away, in hex
        size: 11.0,
        align: creda_schem::draw::Align::End,
        style: Style::WaveCursor,
    }));
}

#[test]
fn what_is_asked_for_is_what_is_on_screen() {
    let session = counter();
    let mut wave = wave();
    // Before anything is known of the run: from zero, a column a pixel.
    let first = wave.request();
    assert_eq!((first.from, first.to, first.columns), (0, 168, 670));
    assert_eq!(first.signals, ["p_clk", "p_en", "p_q", "p_wrap", "n_next"]);
    assert_eq!(first.cursor, None);

    // The answer says where the run ends, and the view goes there.
    refresh(&mut wave, &session);
    let (from, scale) = wave.view();
    assert_eq!(scale, 4.0);
    assert!((from + 670.0 / 4.0 * 0.98 - 2610.0).abs() < 1e-9, "{from}");
    let window = window(&session, &wave.request());
    assert_eq!((window.start, window.end, window.columns), (0, 2610, 670));
    // The clock at four pixels a unit: low and high by turns, five
    // units each, twenty columns.
    let clock = window.traces[0].as_ref().unwrap();
    assert!(
        clock
            .stretches
            .iter()
            .all(|stretch| matches!(stretch.what, What::Value(_)))
    );
    let inner = &clock.stretches[1..clock.stretches.len() - 1];
    assert!(
        inner
            .iter()
            .all(|stretch| (19..=21).contains(&stretch.count)),
        "{inner:?}"
    );
    // Low and high by turns.
    assert!(inner.windows(2).all(|pair| pair[0].what != pair[1].what));
    // A probe on something the simulation does not have has no trace,
    // and its row is drawn empty.
    wave.set_probes(vec![(
        "b_x".into(),
        "n_gone".into(),
        "gone".into(),
        Radix::Hex,
    )]);
    refresh(&mut wave, &session);
    assert_eq!(wave.at_cursor(), [None]);
    assert_eq!(count(&wave.items(), Style::WaveName), 1);
    assert_eq!(
        count(&wave.items(), Style::One) + count(&wave.items(), Style::Zero),
        0
    );
}

#[test]
fn the_pointer_moves_the_view_and_the_rows() {
    let session = counter();
    let mut wave = wave();
    refresh(&mut wave, &session);
    let (from, scale) = wave.view();

    // The wheel zooms about the pointer: the time under it stays.
    let x = GUTTER + 300.0;
    let under = from + 300.0 / scale;
    wave.wheel(x, 2.0);
    let (zoomed_from, zoomed) = wave.view();
    assert_eq!(zoomed, 8.0);
    assert!((zoomed_from + 300.0 / zoomed - under).abs() < 1e-9);
    // A drag moves time with the pointer, and is not a press.
    wave.pointer_down(x, 80.0, false);
    wave.pointer_move(x - 40.0, 80.0);
    wave.pointer_move(x - 80.0, 82.0);
    assert_eq!(wave.pointer_up(x - 80.0, 82.0), None);
    assert!((wave.view().0 - (zoomed_from + 10.0)).abs() < 1e-9);
    assert_eq!(wave.cursor(), None);
    // The view no longer follows the run: more of it does not move it.
    let held = wave.view();
    refresh(&mut wave, &session);
    assert_eq!(wave.view(), held);
    // Nor does the run going on, as it would if the view still followed:
    // an answer that says the run has reached further.
    let mut longer = window(&session, &wave.request());
    longer.end += 500;
    wave.set_window(longer.clone());
    assert_eq!(wave.view(), held);
    // Fit shows all of it, and follows again.
    wave.fit();
    assert_eq!(wave.view().0, 0.0);
    assert!((wave.view().1 - 670.0 / (3110.0 * 1.02)).abs() < 1e-9);
    // Following, more of the run moves the view to keep its end in
    // sight, once it no longer all fits.
    wave.wheel(GUTTER, 4.0);
    wave.fit();
    wave.wheel(GUTTER + 600.0, 2.0);
    let zoomed = wave.view();
    longer.end += 5000;
    wave.set_window(longer);
    assert_eq!(wave.view(), zoomed, "zooming stopped the following");
    refresh(&mut wave, &session);
    wave.fit();
    assert!((wave.view().1 - 670.0 / (2610.0 * 1.02)).abs() < 1e-9);

    // A press on the plot puts the cursor on the nearest time unit,
    // never past the end of the run.
    wave.pointer_down(GUTTER + 100.0, 80.0, false);
    wave.pointer_up(GUTTER + 101.0, 80.0);
    assert_eq!(wave.cursor(), Some((101.0 / wave.view().1).round() as u64));
    wave.pointer_down(799.0, 80.0, false);
    wave.pointer_up(799.0, 80.0);
    assert_eq!(wave.cursor(), Some(2610));

    // The cursor is set from outside too, and taken away with the
    // marker.
    wave.set_cursor(Some(9_999));
    assert_eq!((wave.cursor(), wave.end()), (Some(2610), 2610));
    wave.pointer_down(GUTTER + 50.0, 80.0, true);
    wave.pointer_up(GUTTER + 50.0, 80.0);
    assert!(wave.marker().is_some());
    wave.set_cursor(None);
    assert_eq!((wave.cursor(), wave.marker()), (None, None));

    // A press on a name selects its row.
    let row = |number: f64| AXIS + ROW * (number + 0.5);
    wave.pointer_down(40.0, row(2.0), false);
    assert_eq!(wave.pointer_up(40.0, row(2.0)), None);
    assert_eq!(wave.selected(), Some("b_q"));
    assert_eq!(
        count(&wave.items(), Style::Selected),
        2,
        "its name, and a bar at the edge"
    );
    assert!(wave.items().contains(&Item::Line {
        from: (1.0, AXIS + ROW * 2.0 + 2.0),
        to: (1.0, AXIS + ROW * 3.0 - 2.0),
        style: Style::Selected,
    }));
    // A press on the mark of a bus opens it: eight more rows, each a
    // bit, named so, and a press again shuts it.
    let rows = |wave: &Wave| count(&wave.items(), Style::WaveName) + 1;
    assert_eq!(rows(&wave), 5);
    let before = wave.items().len();
    wave.pointer_down(6.0, row(2.0), false);
    wave.pointer_up(6.0, row(2.0));
    assert!(wave.rows()[2].open);
    let open = wave.items();
    assert_eq!(
        count(&open, Style::Selected),
        2,
        "the bar is on the row, not on each of its bits"
    );
    assert!(
        open.len() >= before + 6,
        "a name for each bit that fits, at least"
    );
    let bits: Vec<&str> = open
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, .. } if text.starts_with("q[") => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        bits,
        ["q[7]", "q[6]", "q[5]", "q[4]", "q[3]", "q[2]"],
        "as many as fit in 200 pixels"
    );
    // The rows under it have moved down: a press where `wrap` was is on
    // a bit of q.
    wave.pointer_down(40.0, row(3.0), false);
    wave.pointer_up(40.0, row(3.0));
    assert_eq!(wave.selected(), Some("b_q"));
    wave.pointer_down(6.0, row(2.0), false);
    wave.pointer_up(6.0, row(2.0));
    assert!(!wave.rows()[2].open);
    // The mark of a one bit row does nothing.
    wave.pointer_down(6.0, row(0.0), false);
    wave.pointer_up(6.0, row(0.0));
    assert!(!wave.rows()[0].open);

    // A row dragged to another is to be moved there; below them all, to
    // the end; not dragged far, nothing.
    wave.pointer_down(40.0, row(0.0), false);
    wave.pointer_move(40.0, row(3.0));
    assert_eq!(
        wave.pointer_up(40.0, row(3.0)),
        Some(Act::Move {
            probe: "b_clk".into(),
            index: 3
        })
    );
    wave.pointer_down(40.0, row(1.0), false);
    assert_eq!(
        wave.pointer_up(40.0, 195.0),
        Some(Act::Move {
            probe: "b_en".into(),
            index: 4
        })
    );
    wave.pointer_down(40.0, row(4.0), false);
    assert_eq!(
        wave.pointer_up(40.0, 2.0),
        Some(Act::Move {
            probe: "b_next".into(),
            index: 0
        })
    );
    wave.pointer_down(40.0, row(1.0), false);
    assert_eq!(wave.pointer_up(41.0, row(1.0) + 3.0), None);

    // Rows set again keep what they can: the open bus stays open, the
    // selection stays if its probe does.
    wave.pointer_down(6.0, row(2.0), false);
    wave.pointer_up(6.0, row(2.0));
    wave.set_probes(vec![
        ("b_q".into(), "p_q".into(), "q".into(), Radix::Signed),
        ("b_clk".into(), "p_clk".into(), "clk".into(), Radix::Hex),
    ]);
    assert!(wave.rows()[0].open);
    assert_eq!(wave.selected(), Some("b_q"));
    wave.set_probes(vec![(
        "b_clk".into(),
        "p_clk".into(),
        "clk".into(),
        Radix::Hex,
    )]);
    assert_eq!(wave.selected(), None);
}

#[test]
fn a_request_and_its_answer_cross_as_json() {
    let session = counter();
    let mut wave = wave();
    wave.fit();
    let request = wave.request();
    let sent = serde_json::to_string(&request).unwrap();
    let answer = window(&session, &serde_json::from_str(&sent).unwrap());
    let back = serde_json::to_string(&answer).unwrap();
    assert_eq!(
        serde_json::from_str::<creda_live::wave::Window>(&back).unwrap(),
        answer
    );
    // A screen of five rows is a few kilobytes, however long the run.
    assert!(back.len() < 20_000, "{}", back.len());
}

/// What is under a point of the plot, for an input set there from a
/// time: a row and the time; nothing on the gutter, a bit of an open bus,
/// or below the rows.
#[test]
fn a_place_on_the_plot_is_a_row_and_a_time() {
    let session = counter();
    let mut wave = wave();
    refresh(&mut wave, &session);
    // The whole run in view.
    wave.fit();
    refresh(&mut wave, &session);
    let row = |number: f64| AXIS + ROW * (number + 0.5);
    let (from, scale) = wave.view();
    let x = |time: f64| GUTTER + (time - from) * scale;
    let (number, time, top) = wave.place_at(x(40.2), row(1.0)).unwrap();
    assert_eq!(
        (wave.rows()[number].name.as_str(), time, top),
        ("en", 40, AXIS + ROW)
    );
    assert_eq!(wave.place_at(GUTTER - 5.0, row(1.0)), None, "the gutter");
    assert_eq!(wave.place_at(x(40.0), row(30.0)), None, "below the rows");
    // `q` opened: the line under it is a bit of it, not a row.
    wave.pointer_down(6.0, row(2.0), false);
    wave.pointer_up(6.0, row(2.0));
    assert!(wave.rows()[2].open);
    assert_eq!(
        wave.place_at(x(40.0), row(3.0)),
        None,
        "a bit of an open bus"
    );
    assert_eq!(
        wave.place_at(x(40.0), row(2.0)).map(|(number, ..)| number),
        Some(2)
    );
}

#[test]
fn rows_scroll_are_found_and_a_span_is_zoomed_to() {
    let session = counter();
    // Room for three and a half rows of five under the axis.
    let mut wave = Wave::new(800.0, AXIS + 3.5 * ROW);
    wave.set_probes(vec![
        ("b_clk".into(), "p_clk".into(), "clk".into(), Radix::Hex),
        ("b_en".into(), "p_en".into(), "en".into(), Radix::Hex),
        ("b_q".into(), "p_q".into(), "q".into(), Radix::Hex),
        ("b_wrap".into(), "p_wrap".into(), "wrap".into(), Radix::Hex),
        ("b_next".into(), "n_next".into(), "next".into(), Radix::Dec),
    ]);
    refresh(&mut wave, &session);
    // Scrolled no further than the last row at the bottom, nor above
    // the first.
    wave.scroll_by(1000.0);
    assert_eq!(wave.scroll(), 1.5 * ROW);
    wave.scroll_by(-1000.0);
    assert_eq!(wave.scroll(), 0.0);
    // A press below the axis is on the row scrolled there.
    wave.scroll_by(ROW);
    wave.pointer_down(20.0, AXIS + 2.0, false);
    wave.pointer_up(20.0, AXIS + 2.0);
    assert_eq!(wave.selected(), Some("b_en"));
    // Found by part of the name, after the one selected, going round.
    assert_eq!(wave.find("E"), Some("b_next"));
    wave.show_row("b_next");
    assert_eq!(
        (wave.selected(), wave.scroll()),
        (Some("b_next"), 1.5 * ROW)
    );
    assert_eq!(wave.find("e"), Some("b_en"));
    assert_eq!(wave.find("nothing"), None);
    wave.show_row("b_clk");
    assert_eq!(wave.scroll(), 0.0);
    // From the marker to the cursor: all of it in view, and little more.
    assert!(!wave.zoom_to_span(), "no marker yet");
    let end = wave.end();
    assert!(end > 100);
    wave.set_cursor(Some(end / 2));
    wave.pointer_down(GUTTER + 10.0, AXIS + 2.0, true);
    wave.pointer_up(GUTTER + 10.0, AXIS + 2.0);
    let marker = wave.marker().unwrap();
    assert!(wave.zoom_to_span());
    let (from, scale) = wave.view();
    let to = from + (800.0 - GUTTER) / scale;
    let (low, high) = (marker.min(end / 2) as f64, marker.max(end / 2) as f64);
    assert!(
        from <= low && to >= high,
        "{from}..{to} holds {low}..{high}"
    );
    assert!(to - from < (high - low) * 1.1);
}

#[test]
fn the_pointer_over_a_row_reads_its_value_as_drawn() {
    let session = counter();
    let mut wave = wave();
    refresh(&mut wave, &session);
    wave.fit();
    refresh(&mut wave, &session);
    let row = |number: f64| AXIS + ROW * (number + 0.5);
    // The width the wave of these tests is made with.
    let width = 800.0;
    // Across the plot, on q (a bus) and en (one bit): where the row is
    // drawn as one value, the hover reads what a cursor put at that time
    // reads, written in hex.
    let mut values = 0;
    for (number, name) in [(2.0, "q"), (1.0, "en")] {
        let mut x = GUTTER + 2.0;
        while x < width - 2.0 {
            let hover = wave.hover_at(x, row(number)).expect("a row of the plot");
            assert_eq!(wave.rows()[hover.row].name, name);
            assert_eq!(hover.bit, None);
            // Inside a stretch, not at its edge, where a column may hold
            // the time a change is at.
            let near = |dx: f64| wave.hover_at(x + dx, row(number)).map(|other| other.what);
            if let What::Value(bits) = &hover.what
                && near(-2.0).as_ref() == Some(&hover.what)
                && near(2.0).as_ref() == Some(&hover.what)
            {
                let mut cursor = wave_at(&session, hover.time);
                refresh(&mut cursor, &session);
                let at = cursor.at_cursor()[number as usize].clone();
                assert_eq!(
                    Some(creda_live::wave::shown(bits, Radix::Hex)),
                    at,
                    "{name} at {} (x {x})",
                    hover.time
                );
                values += 1;
            }
            x += 5.0;
        }
    }
    assert!(values > 20, "only {values} places read a value");
    // Nothing in the gutter of names, or below the rows.
    assert_eq!(wave.hover_at(GUTTER - 5.0, row(2.0)), None);
    assert_eq!(wave.hover_at(GUTTER + 50.0, row(30.0)), None);
    // q opened: the line under it reads one bit of it.
    wave.pointer_down(6.0, row(2.0), false);
    wave.pointer_up(6.0, row(2.0));
    assert!(wave.rows()[2].open);
    let mut x = GUTTER + 2.0;
    let mut bits_read = 0;
    while x < width - 2.0 {
        let (bus, bit) = (wave.hover_at(x, row(2.0)), wave.hover_at(x, row(3.0)));
        if let (Some(bus), Some(bit)) = (bus, bit)
            && let (What::Value(all), What::Value(one)) = (&bus.what, &bit.what)
        {
            assert_eq!(bit.row, 2);
            let number = bit.bit.expect("a bit of the bus") as usize;
            let place = all.len() - 1 - number;
            assert_eq!(
                one.as_str(),
                &all[place..=place],
                "bit {number} of {all} at x {x}"
            );
            bits_read += 1;
        }
        x += 5.0;
    }
    assert!(bits_read > 10, "only {bits_read} places read a bit");
}

/// The wave of the counter, fitted to the run, with the cursor at a time.
fn wave_at(session: &Session, time: u64) -> Wave {
    let mut wave = wave();
    refresh(&mut wave, session);
    wave.fit();
    wave.set_cursor(Some(time));
    wave
}

#[test]
fn a_span_is_shown_and_its_times_are_written_in_hex() {
    let session = counter();
    let mut wave = wave();
    refresh(&mut wave, &session);
    // 0x100 time units across the plot of 800 - 130 pixels.
    wave.show_span(0.0, 256.0);
    refresh(&mut wave, &session);
    let plot = 800.0 - GUTTER;
    assert_eq!(wave.view(), (0.0, plot / 256.0));
    let request = wave.request();
    assert_eq!((request.from, request.to), (0, 256));
    // A tick each 0x20, the first 80 pixels apart or more, written in
    // hex.
    let ticks: Vec<String> = wave
        .items()
        .into_iter()
        .filter_map(|item| match item {
            Item::Text {
                text,
                style: Style::WaveAxis,
                at,
                ..
            } if at.1 < AXIS => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(
        ticks,
        ["0", "20", "40", "60", "80", "A0", "C0", "E0", "100"]
    );
    // The cursor's time in the corner, in hex too.
    wave.set_cursor(Some(0xAB));
    let corner: Vec<String> = wave
        .items()
        .into_iter()
        .filter_map(|item| match item {
            Item::Text {
                text,
                style: Style::WaveCursor,
                ..
            } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(corner, ["AB"]);
}
