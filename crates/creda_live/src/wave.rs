//! The waveform: rows of signals drawn against time.
//!
//! A [`Wave`] is the view: which stretch of time is on screen, which
//! rows, where the cursor is. It says what it needs to draw, a
//! [`Request`]; whoever holds the history answers with a [`Window`]; and
//! the wave makes a display list of that. The history is in a worker and
//! the canvas on the page, so the two are a message apart.
//!
//! Like the schematic's editor it is told what the pointer did in pixels
//! and answers with plain data, and so is tested without a browser.

use creda_schem::draw::{Align, Item, Style, written};
use creda_schem::model::{Id, Radix};
use serde::{Deserialize, Serialize};

use crate::history::Column;
use crate::session::Session;

/// The room on the left for names and values, the height of the time
/// axis, and of a row, in pixels.
pub const GUTTER: f64 = 130.0;
pub const AXIS: f64 = 22.0;
pub const ROW: f64 = 22.0;
/// How far a wave is in from the top and bottom of its row.
const PAD: f64 = 4.0;
/// The size of text.
const TEXT: f64 = 11.0;
/// How far the pointer must move with the button down to be a drag.
const DRAG: f64 = 4.0;

/// What a stretch of columns of a row holds.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum What {
    /// One value throughout: its bits, the most significant first.
    Value(String),
    /// More happens than there are columns to show it in.
    Busy,
    /// The history does not reach back this far.
    Nothing,
}

/// `count` columns of a row from column `from` on that hold the same.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Stretch {
    pub from: u32,
    pub count: u32,
    pub what: What,
}

/// Columns of a window, the like ones joined.
pub fn stretches(columns: &[Column]) -> Vec<Stretch> {
    let mut joined: Vec<Stretch> = Vec::new();
    for (number, column) in columns.iter().enumerate() {
        let what = match (&column.value, column.changes) {
            (None, _) => What::Nothing,
            (Some(_), changes) if changes > 0 => What::Busy,
            (Some(value), _) => What::Value(value.to_string()),
        };
        match joined.last_mut() {
            Some(last) if last.what == what => last.count += 1,
            _ => joined.push(Stretch {
                from: number as u32,
                count: 1,
                what,
            }),
        }
    }
    joined
}

/// What a wave needs to draw itself: these signals, by the IDs of their
/// ports and nets, over this time, in this many columns, and what each
/// is at the cursor.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Request {
    pub signals: Vec<Id>,
    pub from: u64,
    pub to: u64,
    pub columns: u32,
    pub cursor: Option<u64>,
}

/// One signal of a window.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Trace {
    pub width: u32,
    pub stretches: Vec<Stretch>,
    /// Its bits at the cursor, if there is a cursor and the history
    /// reaches it.
    pub at_cursor: Option<String>,
}

/// The answer to a [`Request`]: the same span and columns, the time the
/// history starts and the run has reached, and each signal asked for.
/// A signal that is not in the simulation has no trace.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Window {
    pub from: u64,
    pub to: u64,
    pub columns: u32,
    pub start: u64,
    pub end: u64,
    pub traces: Vec<Option<Trace>>,
}

/// What the key of a testbench's own wire or reg begins with, its name
/// after it: `tb:pc`.
pub const WATCHED: &str = "tb:";

/// Answers a request from a session's history.
pub fn window(session: &Session, request: &Request) -> Window {
    let history = session.history();
    let traces = request
        .signals
        .iter()
        .map(|id| {
            // A wire or reg of the testbench's own, as it watched it.
            if let Some(name) = id.strip_prefix(WATCHED) {
                let number = session
                    .watched()
                    .iter()
                    .position(|(each, _)| each == name)?;
                let watched = session.watch_history();
                let columns =
                    watched.window(number, request.from, request.to, request.columns as usize);
                let at_cursor = request
                    .cursor
                    .and_then(|time| watched.value_at(number, time))
                    .map(|value| value.to_string());
                return Some(Trace {
                    width: session.watched()[number].1,
                    stretches: stretches(&columns),
                    at_cursor,
                });
            }
            let number = session.find(id)?;
            let columns =
                session.window(number, request.from, request.to, request.columns as usize);
            let at_cursor = request
                .cursor
                .and_then(|time| session.value_at(number, time))
                .map(|value| value.to_string());
            Some(Trace {
                width: session.signals()[number].width,
                stretches: stretches(&columns),
                at_cursor,
            })
        })
        .collect();
    Window {
        from: request.from,
        to: request.to,
        columns: request.columns,
        start: history.start(),
        end: history.end(),
        traces,
    }
}

/// Bits as a row writes them. Hex is as on the sheet. Decimal, signed
/// or not, needs every bit known and at most 128 of them; otherwise the
/// value is written in hex.
pub fn shown(bits: &str, radix: Radix) -> String {
    shown_named(bits, radix, &[])
}

/// The same, with names for values by their codes: the states of a
/// machine for a row of its state, or a set of the module's names. A
/// value with no name is written as the radix says.
pub fn shown_named(bits: &str, radix: Radix, names: &[(u64, String)]) -> String {
    let known = bits.len() <= 128 && bits.chars().all(|bit| bit == '0' || bit == '1');
    if known && !names.is_empty() && bits.len() <= 64 {
        let code = u64::from_str_radix(bits, 2).unwrap_or(0);
        if let Some((_, name)) = names.iter().find(|(each, _)| *each == code) {
            return name.clone();
        }
    }
    let number = || u128::from_str_radix(bits, 2).unwrap_or(0);
    match radix {
        Radix::Bin => bits.to_owned(),
        Radix::Dec if known && !bits.is_empty() => number().to_string(),
        Radix::State if known && bits.len() <= 64 => {
            let code = u64::from_str_radix(bits, 2).unwrap_or(0);
            match names.iter().find(|(each, _)| *each == code) {
                Some((_, name)) => name.clone(),
                None => written(bits),
            }
        }
        Radix::Op if known && bits.len() == 4 => {
            let code = u64::from_str_radix(bits, 2).unwrap_or(0);
            match creda_schem::library::alu_op_name(code) {
                Some(name) => name.to_owned(),
                None => written(bits),
            }
        }
        Radix::Signed if known && !bits.is_empty() => {
            let negative = bits.starts_with('1');
            match (negative, bits.len()) {
                (false, _) => number().to_string(),
                (true, 128) => (number() as i128).to_string(),
                (true, width) => format!("-{}", (1u128 << width) - number()),
            }
        }
        _ => written(bits),
    }
}

/// A probe for a row: its ID, the ID of what it is on, the name of that,
/// how its value is written, and the names of the states of a machine
/// by their codes, for a row of its state.
pub type NamedProbe = (Id, Id, String, Radix, Vec<(u64, String)>);

/// A row: a probe, and what was last heard of its signal.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Row {
    /// The ID of the probe.
    pub probe: Id,
    /// The ID of the port or net it is on.
    pub of: Id,
    pub name: String,
    pub radix: Radix,
    /// For the state of a machine: the name of each state, by its code.
    pub names: Vec<(u64, String)>,
    /// Whether a bus is shown with its bits under it.
    pub open: bool,
    trace: Option<Trace>,
}

/// What a row shows under a point of the plot: for the page to say
/// while the pointer rests there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hover {
    /// The row, and the bit of it when the line is a bit of an open bus.
    pub row: usize,
    pub bit: Option<u32>,
    /// The time under the point: a whole unit, within the run.
    pub time: u64,
    /// What the row holds there, as it is drawn: one value; more changes
    /// than the columns there can show; or nothing the history reaches.
    pub what: What,
}

/// What a press and release came to, for the page to act on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Act {
    /// The row of this probe was dragged to this place in the order.
    Move { probe: Id, index: usize },
}

#[derive(Clone, PartialEq, Debug)]
enum Hand {
    Idle,
    /// The button is down at this point: on a row, or on the plot with
    /// the view as it was then.
    Row {
        at: (f64, f64),
        row: usize,
    },
    Plot {
        at: (f64, f64),
        from: f64,
        dragged: bool,
        shift: bool,
    },
}

pub struct Wave {
    size: (f64, f64),
    /// The time at the left edge of the plot, and pixels to a time unit.
    from: f64,
    scale: f64,
    rows: Vec<Row>,
    /// The span and columns the traces of the rows are for.
    drawn: (u64, u64, u32),
    start: u64,
    end: u64,
    cursor: Option<u64>,
    marker: Option<u64>,
    selected: Option<Id>,
    /// Whether the view keeps up with the end of the run.
    follow: bool,
    hand: Hand,
    /// How far the rows are scrolled up, in pixels: the first shown is
    /// this far down the list of them.
    scroll: f64,
}

impl Wave {
    pub fn new(width: f64, height: f64) -> Wave {
        Wave {
            size: (width, height),
            from: 0.0,
            scale: 4.0,
            rows: Vec::new(),
            drawn: (0, 0, 0),
            start: 0,
            end: 0,
            cursor: None,
            marker: None,
            selected: None,
            follow: true,
            hand: Hand::Idle,
            scroll: 0.0,
        }
    }

    pub fn resize(&mut self, width: f64, height: f64) {
        self.size = (width, height);
        self.scroll_by(0.0);
    }

    /// How far the rows are scrolled, in pixels.
    pub fn scroll(&self) -> f64 {
        self.scroll
    }

    /// Scrolls the rows by so many pixels, down the list for more; never
    /// past the first, nor so far the last leaves the bottom empty.
    pub fn scroll_by(&mut self, dy: f64) {
        let room = (self.size.1 - AXIS).max(0.0);
        let most = (self.lines().len() as f64 * ROW - room).max(0.0);
        self.scroll = (self.scroll + dy).clamp(0.0, most);
    }

    /// Scrolls so that a row, by its probe, is in view, and selects it.
    pub fn show_row(&mut self, probe: &str) {
        let Some(line) = self
            .lines()
            .iter()
            .position(|(number, bit)| bit.is_none() && self.rows[*number].probe == probe)
        else {
            return;
        };
        self.selected = Some(probe.to_owned());
        let room = (self.size.1 - AXIS).max(ROW);
        let top = line as f64 * ROW;
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW > self.scroll + room {
            self.scroll = top + ROW - room;
        }
    }

    /// The next row after the one selected, going round, whose name has
    /// these letters in it, in any case: its probe. None if no row has.
    pub fn find(&self, text: &str) -> Option<&str> {
        let wanted = text.to_lowercase();
        if wanted.is_empty() || self.rows.is_empty() {
            return None;
        }
        let at = self
            .rows
            .iter()
            .position(|row| Some(&row.probe) == self.selected.as_ref())
            .map_or(0, |at| at + 1);
        let count = self.rows.len();
        (0..count)
            .map(|step| &self.rows[(at + step) % count])
            .find(|row| row.name.to_lowercase().contains(&wanted))
            .map(|row| row.probe.as_str())
    }

    /// Shows the time from the marker to the cursor, the whole of it,
    /// with a little room each side. Says whether there were both.
    pub fn zoom_to_span(&mut self) -> bool {
        let (Some(cursor), Some(marker)) = (self.cursor, self.marker) else {
            return false;
        };
        let (from, to) = (cursor.min(marker) as f64, cursor.max(marker) as f64);
        let span = (to - from).max(1.0);
        self.scale = (self.plot() / (span * 1.04)).clamp(1e-7, 200.0);
        self.from = from - span * 0.02;
        self.follow = false;
        true
    }

    /// How wide the plot is, right of the gutter.
    fn plot(&self) -> f64 {
        (self.size.0 - GUTTER).max(1.0)
    }

    fn x_of(&self, time: f64) -> f64 {
        GUTTER + (time - self.from) * self.scale
    }

    fn time_at(&self, x: f64) -> f64 {
        self.from + (x - GUTTER) / self.scale
    }

    /// Where a column of the traces is on screen. The time a column
    /// starts at is a whole number, worked out as the history works it
    /// out.
    fn column_x(&self, column: u32) -> f64 {
        let (drawn_from, drawn_to, columns) = self.drawn;
        let span = u128::from(drawn_to - drawn_from);
        let time = drawn_from + (span * u128::from(column) / u128::from(columns.max(1))) as u64;
        self.x_of(time as f64).clamp(GUTTER, self.size.0)
    }

    /// What the row under a point of the plot shows there, from the
    /// trace it is drawn from: none in the gutter, off the rows, or where
    /// the row has no trace.
    pub fn hover_at(&self, x: f64, y: f64) -> Option<Hover> {
        if x < GUTTER || x > self.size.0 {
            return None;
        }
        let (row, bit) = self.line_at(y)?;
        let trace = self.rows[row].trace.as_ref()?;
        let stretch = trace.stretches.iter().find(|stretch| {
            x >= self.column_x(stretch.from) && x < self.column_x(stretch.from + stretch.count)
        })?;
        let what = match (&stretch.what, bit) {
            (What::Value(bits), Some(bit)) => What::Value(
                bits.len()
                    .checked_sub(1 + bit as usize)
                    .map_or("x".to_owned(), |place| bits[place..=place].to_owned()),
            ),
            (what, _) => what.clone(),
        };
        let time = self.time_at(x).round().clamp(0.0, self.end as f64) as u64;
        Some(Hover {
            row,
            bit,
            time,
            what,
        })
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// What is under a point of the plot: the row (not a bit under an
    /// open bus), the time there (a whole unit, within the run), and the
    /// top of the row.
    pub fn place_at(&self, x: f64, y: f64) -> Option<(usize, u64, f64)> {
        if x < GUTTER {
            return None;
        }
        let line = ((y - AXIS + self.scroll) / ROW).floor();
        let (row, bit) = self.line_at(y)?;
        if bit.is_some() {
            return None;
        }
        let time = self.time_at(x).round().clamp(0.0, self.end as f64) as u64;
        Some((row, time, AXIS + line * ROW - self.scroll))
    }

    pub fn cursor(&self) -> Option<u64> {
        self.cursor
    }

    pub fn marker(&self) -> Option<u64> {
        self.marker
    }

    /// The probe of the row selected.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn select(&mut self, probe: Option<&str>) {
        self.selected = probe.map(str::to_owned);
    }

    /// Puts the cursor at a time, or takes it away, and the marker
    /// with it.
    pub fn set_cursor(&mut self, time: Option<u64>) {
        self.cursor = time.map(|time| time.min(self.end));
        if time.is_none() {
            self.marker = None;
        }
    }

    /// The time the run had reached when the wave last heard.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// The time at the left edge of the plot, and pixels to a time unit.
    pub fn view(&self) -> (f64, f64) {
        (self.from, self.scale)
    }

    /// Sets the rows: for each probe its ID, the ID of what it is on,
    /// the name of that, and how its value is written. A row that was
    /// there keeps whether it is open and what was last heard of it.
    pub fn set_probes(&mut self, probes: Vec<(Id, Id, String, Radix)>) {
        let named = probes
            .into_iter()
            .map(|(probe, of, name, radix)| (probe, of, name, radix, Vec::new()))
            .collect();
        self.set_named_probes(named);
    }

    /// The same, each with the names of the states of a machine by their
    /// codes, for a row of its state.
    pub fn set_named_probes(&mut self, probes: Vec<NamedProbe>) {
        let before = std::mem::take(&mut self.rows);
        self.rows = probes
            .into_iter()
            .map(|(probe, of, name, radix, names)| {
                let was = before.iter().find(|row| row.probe == probe && row.of == of);
                Row {
                    open: was.is_some_and(|row| row.open),
                    trace: was.and_then(|row| row.trace.clone()),
                    probe,
                    of,
                    name,
                    radix,
                    names,
                }
            })
            .collect();
        if !self
            .rows
            .iter()
            .any(|row| Some(&row.probe) == self.selected.as_ref())
        {
            self.selected = None;
        }
        self.scroll_by(0.0);
    }

    /// What to ask the history for, to draw the view as it is.
    pub fn request(&self) -> Request {
        let from = self.from.max(0.0).floor() as u64;
        let to = (self.time_at(self.size.0).max(0.0).ceil() as u64).max(from + 1);
        Request {
            signals: self.rows.iter().map(|row| row.of.clone()).collect(),
            from,
            to,
            columns: self.plot().ceil() as u32,
            cursor: self.cursor,
        }
    }

    /// Takes the history's answer. If the view follows the run and the
    /// run has gone on, the view moves with it.
    pub fn set_window(&mut self, window: Window) {
        self.drawn = (window.from, window.to, window.columns);
        self.start = window.start;
        let grown = window.end != self.end;
        self.end = window.end;
        for (row, trace) in self.rows.iter_mut().zip(window.traces) {
            row.trace = trace;
        }
        if self.follow && grown {
            self.show_end();
        }
        if self.cursor.is_some_and(|cursor| cursor > self.end) {
            // The run was reset under it.
            self.cursor = None;
            self.marker = None;
        }
    }

    /// Puts the end of the run at the right edge, or the start of the
    /// history at the left if all of it fits.
    fn show_end(&mut self) {
        let span = self.plot() / self.scale;
        let begin = self.start as f64;
        self.from = (self.end as f64 - span * 0.98).max(begin);
    }

    /// Shows the whole run, and keeps up with it from now.
    pub fn fit(&mut self) {
        let span = (self.end - self.start).max(1) as f64;
        self.scale = (self.plot() / (span * 1.02)).clamp(1e-7, 200.0);
        self.from = self.start as f64;
        self.follow = true;
    }

    /// Shows the times from `from` to `to` across the plot, as the slider
    /// over the axis sets them. Showing up to the end of the run keeps up
    /// with it, as Fit does.
    pub fn show_span(&mut self, from: f64, to: f64) {
        let span = (to - from).max(1e-3);
        self.scale = (self.plot() / span).clamp(1e-7, 200.0);
        self.from = from;
        self.follow = to >= self.end as f64;
    }

    /// Moves the times shown by a distance on the screen, as a trackpad's
    /// sideways scroll does: what was under the pointer goes with it.
    pub fn pan(&mut self, dx: f64) {
        self.from -= dx / self.scale;
        self.follow = false;
    }

    /// Zooms time about a point of the screen.
    pub fn wheel(&mut self, x: f64, factor: f64) {
        let x = x.max(GUTTER);
        let under = self.time_at(x);
        self.scale = (self.scale * factor).clamp(1e-7, 200.0);
        self.from = under - (x - GUTTER) / self.scale;
        self.follow = false;
    }

    /// The rows as they are drawn, one under another: which row of
    /// [`Wave::rows`], and which bit of it for the bits under an open
    /// bus.
    fn lines(&self) -> Vec<(usize, Option<u32>)> {
        let mut lines = Vec::new();
        for (number, row) in self.rows.iter().enumerate() {
            lines.push((number, None));
            let width = row.trace.as_ref().map_or(0, |trace| trace.width);
            if row.open && width > 1 {
                lines.extend((0..width).rev().map(|bit| (number, Some(bit))));
            }
        }
        lines
    }

    fn line_at(&self, y: f64) -> Option<(usize, Option<u32>)> {
        if y < AXIS {
            return None;
        }
        let number = ((y - AXIS + self.scroll) / ROW).floor();
        (number >= 0.0)
            .then(|| self.lines().get(number as usize).copied())
            .flatten()
    }

    pub fn pointer_down(&mut self, x: f64, y: f64, shift: bool) {
        self.hand = match (x < GUTTER, self.line_at(y)) {
            (true, Some((row, _))) => {
                self.selected = Some(self.rows[row].probe.clone());
                Hand::Row { at: (x, y), row }
            }
            (true, None) => Hand::Idle,
            (false, _) => Hand::Plot {
                at: (x, y),
                from: self.from,
                dragged: false,
                shift,
            },
        };
    }

    pub fn pointer_move(&mut self, x: f64, _y: f64) {
        if let Hand::Plot {
            at, from, dragged, ..
        } = &mut self.hand
        {
            if (x - at.0).abs() > DRAG {
                *dragged = true;
            }
            if *dragged {
                self.from = *from - (x - at.0) / self.scale;
                self.follow = false;
            }
        }
    }

    /// The button comes up. A press on the plot that was not a drag
    /// puts the cursor there, or with shift the marker. A press on the
    /// mark of a bus opens or shuts it. A row dragged to another place
    /// is to be moved, which is for the page to do.
    pub fn pointer_up(&mut self, x: f64, y: f64) -> Option<Act> {
        match std::mem::replace(&mut self.hand, Hand::Idle) {
            Hand::Plot {
                dragged: false,
                shift,
                ..
            } => {
                let time = self.time_at(x).round().max(self.start as f64) as u64;
                let time = time.min(self.end);
                match shift {
                    true => self.marker = Some(time),
                    false => self.cursor = Some(time),
                }
                None
            }
            Hand::Row { at, row } if (y - at.1).abs() <= DRAG => {
                let wide = self.rows[row]
                    .trace
                    .as_ref()
                    .is_some_and(|trace| trace.width > 1);
                if x < 16.0 && wide {
                    self.rows[row].open = !self.rows[row].open;
                }
                None
            }
            Hand::Row { row, .. } => {
                // The row the pointer is over, or the last if it is
                // below them all, or the first if above.
                let over = match self.line_at(y) {
                    Some((over, _)) => over,
                    None if y < AXIS => 0,
                    None => self.rows.len() - 1,
                };
                (over != row).then(|| Act::Move {
                    probe: self.rows[row].probe.clone(),
                    index: over,
                })
            }
            _ => None,
        }
    }

    /// The value of each row at the cursor, as the row writes it.
    pub fn at_cursor(&self) -> Vec<Option<String>> {
        self.rows
            .iter()
            .map(|row| {
                let bits = row.trace.as_ref()?.at_cursor.as_ref()?;
                Some(shown_named(bits, row.radix, &row.names))
            })
            .collect()
    }

    /// The display list.
    pub fn items(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let (width, height) = self.size;
        let text =
            |items: &mut Vec<Item>, at: (f64, f64), text: &str, align: Align, style: Style| {
                items.push(Item::Text {
                    at,
                    text: text.to_owned(),
                    size: TEXT,
                    align,
                    style,
                });
            };

        // The axis: a tick wherever a round number of time units in hex
        // falls, no closer than 80 pixels, written in hex.
        let mut step = 1u64;
        'found: loop {
            for by in [1, 2, 4, 8] {
                if (step * by) as f64 * self.scale >= 80.0 {
                    step *= by;
                    break 'found;
                }
            }
            step *= 16;
        }
        let first = (self.from.max(0.0) / step as f64).ceil() as u64 * step;
        let mut tick = first;
        while self.x_of(tick as f64) <= width {
            let x = self.x_of(tick as f64);
            items.push(Item::Line {
                from: (x, AXIS - 6.0),
                to: (x, AXIS),
                style: Style::WaveAxis,
            });
            text(
                &mut items,
                (x + 3.0, AXIS / 2.0 - 1.0),
                &format!("{tick:X}"),
                Align::Start,
                Style::WaveAxis,
            );
            tick += step;
        }
        items.push(Item::Line {
            from: (0.0, AXIS),
            to: (width, AXIS),
            style: Style::WaveAxis,
        });

        // Where a column of the traces is on screen.
        let column_x = |column: u32| self.column_x(column);
        let at_cursor = self.at_cursor();
        for (line, (number, bit)) in self.lines().into_iter().enumerate() {
            let row = &self.rows[number];
            let top = AXIS + line as f64 * ROW - self.scroll;
            if top > height {
                break;
            }
            // Scrolled up past the axis.
            if top < AXIS {
                continue;
            }
            let (high, low, middle) = (top + PAD, top + ROW - PAD, top + ROW / 2.0);
            let selected = self.selected.as_ref() == Some(&row.probe);
            // The row selected has a bar down the edge, which is seen
            // from across the page.
            if selected && bit.is_none() {
                items.push(Item::Line {
                    from: (1.0, top + 2.0),
                    to: (1.0, top + ROW - 2.0),
                    style: Style::Selected,
                });
            }
            let name_style = if selected {
                Style::Selected
            } else {
                Style::WaveName
            };
            let wide = row.trace.as_ref().is_some_and(|trace| trace.width > 1);
            match bit {
                None => {
                    if wide {
                        let mark = if row.open { "\u{25be}" } else { "\u{25b8}" };
                        text(
                            &mut items,
                            (4.0, middle),
                            mark,
                            Align::Start,
                            Style::WaveAxis,
                        );
                    }
                    text(
                        &mut items,
                        (16.0, middle),
                        &row.name,
                        Align::Start,
                        name_style,
                    );
                    if let Some(value) = &at_cursor[number] {
                        text(
                            &mut items,
                            (GUTTER - 6.0, middle),
                            value,
                            Align::End,
                            Style::Live,
                        );
                    }
                }
                Some(bit) => {
                    let name = format!("{}[{bit}]", row.name);
                    text(
                        &mut items,
                        (28.0, middle),
                        &name,
                        Align::Start,
                        Style::WaveAxis,
                    );
                }
            }
            let Some(trace) = &row.trace else {
                continue;
            };
            // One bit of a bus is drawn as a signal of one bit.
            let one_bit = trace.width == 1 || bit.is_some();
            let bit_of = |bits: &str| -> String {
                match bit {
                    Some(bit) => {
                        let place = bits.len().checked_sub(1 + bit as usize);
                        place.map_or("x".to_owned(), |place| bits[place..=place].to_owned())
                    }
                    None => bits.to_owned(),
                }
            };
            // Where each stretch is on screen. A value held for under
            // three pixels beside something busy, or beside another as
            // brief, is part of the busyness: a clock seen from far off
            // is a band, not a comb.
            let mut spans: Vec<(f64, f64, &What)> = trace
                .stretches
                .iter()
                .map(|stretch| {
                    let x0 = column_x(stretch.from);
                    (x0, column_x(stretch.from + stretch.count), &stretch.what)
                })
                .filter(|(x0, x1, _)| x1 > x0)
                .collect();
            let brief = |span: &(f64, f64, &What)| match span.2 {
                What::Busy => true,
                What::Value(_) => span.1 - span.0 < 3.0,
                What::Nothing => false,
            };
            let busy: Vec<bool> = (0..spans.len())
                .map(|number| {
                    let beside = |other: Option<&(f64, f64, &What)>| other.is_some_and(brief);
                    let before = number.checked_sub(1).and_then(|at| spans.get(at));
                    matches!(spans[number].2, What::Busy)
                        || (brief(&spans[number])
                            && (beside(before) || beside(spans.get(number + 1))))
                })
                .collect();
            let mut joined: Vec<(f64, f64, &What)> = Vec::new();
            for (span, busy) in spans.drain(..).zip(busy) {
                match joined.last_mut() {
                    Some(last) if busy && matches!(last.2, What::Busy) => last.1 = span.1,
                    _ if busy => joined.push((span.0, span.1, &What::Busy)),
                    _ => joined.push(span),
                }
            }
            let mut before: Option<String> = None;
            for (x0, x1, what) in joined {
                let rect = |style: Style| Item::Rect {
                    x: x0,
                    y: high,
                    width: x1 - x0,
                    height: low - high,
                    style,
                };
                let held = match what {
                    What::Nothing => None,
                    What::Busy => {
                        items.push(rect(Style::WaveBusy));
                        None
                    }
                    What::Value(bits) => Some(bit_of(bits)),
                };
                if let Some(bits) = &held {
                    // Where the value before was another, an edge.
                    if before.as_ref().is_some_and(|before| before != bits) {
                        items.push(Item::Line {
                            from: (x0, high),
                            to: (x0, low),
                            style: if one_bit { Style::One } else { Style::WaveBus },
                        });
                    }
                    let level = |y: f64, style: Style| Item::Line {
                        from: (x0, y),
                        to: (x1, y),
                        style,
                    };
                    match (one_bit, bits.as_str()) {
                        (true, "1") => items.push(level(high, Style::One)),
                        (true, "0") => items.push(level(low, Style::Zero)),
                        (true, "z") => items.push(level(middle, Style::Floating)),
                        (true, _) => items.push(rect(Style::WaveUnknown)),
                        (false, bits) if bits.chars().all(|bit| bit == 'x') => {
                            items.push(rect(Style::WaveUnknown));
                        }
                        (false, bits) => {
                            items.push(rect(Style::WaveBus));
                            // The value, where there is room for it.
                            let value = shown_named(bits, row.radix, &row.names);
                            if x1 - x0 >= value.len() as f64 * TEXT * 0.62 + 6.0 {
                                let at = ((x0 + x1) / 2.0, middle);
                                text(&mut items, at, &value, Align::Center, Style::WaveText);
                            }
                        }
                    }
                }
                before = held;
            }
        }

        // The gutter's edge, the cursor and the marker over everything.
        items.push(Item::Line {
            from: (GUTTER, 0.0),
            to: (GUTTER, height),
            style: Style::WaveAxis,
        });
        for (time, style) in [
            (self.marker, Style::WaveMarker),
            (self.cursor, Style::WaveCursor),
        ] {
            let Some(time) = time else {
                continue;
            };
            let x = self.x_of(time as f64);
            if x >= GUTTER && x <= width {
                items.push(Item::Line {
                    from: (x, 0.0),
                    to: (x, height),
                    style,
                });
            }
        }
        // In the corner: where the cursor is, and how far from the
        // marker.
        let corner = match (self.cursor, self.marker) {
            (Some(cursor), Some(marker)) => {
                format!("{cursor:X}  \u{394} {:X}", cursor.abs_diff(marker))
            }
            (Some(cursor), None) => format!("{cursor:X}"),
            (None, _) => String::new(),
        };
        text(
            &mut items,
            (GUTTER - 6.0, AXIS / 2.0 - 1.0),
            &corner,
            Align::End,
            Style::WaveCursor,
        );
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use creda_core::value::Value;

    #[test]
    fn like_columns_are_joined() {
        let column = |value: Option<u64>, changes: u64| Column {
            value: value.map(|value| Value::from_u64(4, value)),
            changes,
        };
        let columns = [
            column(None, 0),
            column(None, 0),
            column(Some(3), 0),
            column(Some(3), 0),
            column(Some(3), 2),
            column(Some(5), 1),
            column(Some(5), 0),
            column(Some(6), 0),
        ];
        let joined: Vec<(u32, u32, What)> = stretches(&columns)
            .into_iter()
            .map(|stretch| (stretch.from, stretch.count, stretch.what))
            .collect();
        assert_eq!(
            joined,
            [
                (0, 2, What::Nothing),
                (2, 2, What::Value("0011".into())),
                (4, 2, What::Busy),
                (6, 1, What::Value("0101".into())),
                (7, 1, What::Value("0110".into())),
            ]
        );
        assert_eq!(stretches(&[]), []);
    }

    #[test]
    fn values_are_written_in_their_radix() {
        for (bits, radix, text) in [
            ("00001111", Radix::Hex, "0f"),
            ("00001111", Radix::Bin, "00001111"),
            ("00001111", Radix::Dec, "15"),
            ("00001111", Radix::Signed, "15"),
            ("11111110", Radix::Dec, "254"),
            ("11111110", Radix::Signed, "-2"),
            ("10000000", Radix::Signed, "-128"),
            ("1", Radix::Signed, "-1"),
            ("0", Radix::Dec, "0"),
            ("1", Radix::Hex, "1"),
            // What is not all known has no number, and is written in hex.
            ("0000xxxx", Radix::Dec, "0x"),
            ("zzzzzzzz", Radix::Signed, "zz"),
            ("x", Radix::Bin, "x"),
        ] {
            assert_eq!(shown(bits, radix), text, "{bits} as {radix:?}");
        }
        let wide = "1".repeat(128);
        assert_eq!(shown(&wide, Radix::Signed), "-1");
        // A machine's state by its name, or its code if no state has it.
        let names = [(0, "idle".to_owned()), (2, "busy".to_owned())];
        assert_eq!(shown_named("10", Radix::State, &names), "busy");
        assert_eq!(shown_named("00", Radix::State, &names), "idle");
        assert_eq!(shown_named("01", Radix::State, &names), "1");
        assert_eq!(shown_named("x0", Radix::State, &names), "X");
        assert_eq!(shown(&wide, Radix::Dec), u128::MAX.to_string());
        assert_eq!(
            shown(&"1".repeat(129), Radix::Dec),
            format!("1{}", "f".repeat(32))
        );
    }
}
