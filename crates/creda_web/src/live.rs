//! A project being simulated: what the worker holds.
//!
//! The page sends the project's files and gets back what every port and
//! net of the top module carries. It sets an input and gets the values
//! again. Everything about simulating is in `creda_live`; this is its
//! face to JavaScript.

use creda_core::value::Value;
use creda_live::Session;
use creda_live::bench::write_value;
use creda_live::breaks::{Breakpoints, Hit};
use creda_live::console::Console;
use creda_live::session::Drive;
use creda_schem::draw::written;
use creda_sim::PowerUp;
use serde_json::{Value as Json, json};
use wasm_bindgen::prelude::*;

use crate::project::read_files;

const NO_CLOCK: &str = "no input is a clock; make one a clock to step or run";

/// The memory this module has, in bytes. It only grows. Natively there
/// is no such number to give.
fn memory() -> usize {
    #[cfg(target_arch = "wasm32")]
    return core::arch::wasm32::memory_size(0) * 65536;
    #[cfg(not(target_arch = "wasm32"))]
    0
}

#[wasm_bindgen]
pub struct Live {
    session: Session,
    /// The name of the top module, which a VCD file has as its scope.
    top: String,
    /// The level whose values the page is given: the IDs of the
    /// instances from the top down to it. The top, to begin with.
    look: Vec<String>,
    /// The project, for the state machine at the level looked at.
    project: creda_schem::Project,
    /// What a run of that machine has been through, kept from one look
    /// at the history to the next.
    cover: std::cell::RefCell<Option<creda_live::cover::Cover>>,
    /// The steps as they were before each input set from a time past,
    /// the last last: to undo them by.
    undo: Vec<Vec<creda_live::bench::Step>>,
    /// A serial console on the top module's lines, if one is attached.
    console: Option<Console>,
    /// What stops a run: see `creda_live::breaks`.
    breaks: Breakpoints,
}

impl Live {
    /// Starts simulating a project's top module from its files. Every
    /// input in `keep`, a name and a value as text, is given that value
    /// if the module still has such an input and the value still fits.
    pub fn open(
        files: &[(String, String)],
        zero: bool,
        keep: &[(String, String)],
    ) -> Result<Live, String> {
        let (project, ..) = read_files(files)?;
        let power_up = if zero { PowerUp::Zero } else { PowerUp::X };
        let mut session = Session::new(&project, power_up)?;
        for (name, text) in keep {
            // An input that has gone, or changed its width, starts at
            // zero like any other. A clock is kept as `clock` and its
            // period.
            let _ = match text.strip_prefix("clock ").map(str::parse) {
                Some(Ok(period)) => session.set_clock(name, period),
                _ => session.set_text(name, text),
            };
        }
        Ok(Live {
            session,
            top: project.top.clone(),
            look: Vec::new(),
            project,
            cover: std::cell::RefCell::new(None),
            undo: Vec::new(),
            console: None,
            breaks: Breakpoints::default(),
        })
    }

    /// Runs `cycles` periods of the fastest clock, looking at the
    /// breakpoints after each: the one that came true, if one did, and
    /// the run stopped there.
    pub fn cycles_until(&mut self, cycles: u32) -> Result<Option<Hit>, String> {
        if !self.breaks.any() {
            self.cycles(cycles)?;
            return Ok(None);
        }
        self.breaks.prime(&self.session);
        for _ in 0..cycles {
            self.cycles(1)?;
            if let Some(hit) = self.breaks.check(&self.session) {
                return Ok(Some(hit));
            }
        }
        Ok(None)
    }

    /// The breakpoints, as JSON: `[{id, signal, condition, enabled, hits}]`.
    pub fn breaks_json(&self) -> Json {
        self.breaks
            .list()
            .iter()
            .map(|one| json!({"id": one.id, "signal": one.signal, "condition": one.condition, "enabled": one.enabled, "hits": one.hits}))
            .collect()
    }

    /// Every signal a breakpoint can be put on, by name, with its width:
    /// the drawn ones and the wires inside Verilog blocks.
    pub fn signal_names_json(&self) -> Json {
        let mut names: Vec<(String, u32)> = self
            .session
            .signals()
            .iter()
            .map(|signal| (signal.name.clone(), signal.width))
            .chain(
                self.session
                    .nets()
                    .map(|(name, width)| (name.to_owned(), width)),
            )
            .collect();
        names.sort();
        names.dedup_by(|a, b| a.0 == b.0);
        names
            .into_iter()
            .map(|(name, width)| json!([name, width]))
            .collect()
    }

    /// See [`Live::play_testbench`].
    pub fn testbench(&mut self, name: &str, text: &str, limit: u64) -> Result<String, String> {
        let options = creda_live::testbench::Options {
            power_up: self.session.power_up(),
            limit,
            ..creda_live::testbench::Options::default()
        };
        let run = creda_live::testbench::play(&self.project, name, text, &options)
            .map_err(|problems| problems.join("\n"))?;
        let entries: Vec<Json> = run
            .entries
            .iter()
            .map(|entry| json!({"time": entry.time, "line": entry.line, "text": entry.text, "failed": entry.failed}))
            .collect();
        let failures: Vec<Json> = run
            .failures
            .iter()
            .map(|failure| json!({"time": failure.time, "line": failure.line, "message": failure.message}))
            .collect();
        let answer = json!({
            "entries": entries,
            "failures": failures,
            "finished": run.finished,
            "dumpfile": run.dumpfile,
            // What `$dumpvars` named, as places in the design: each how
            // many levels (0 for all) from where, by the names of the
            // instances on the way (empty for the top). The testbench's
            // own first level is itself, the design's its next.
            "dumps": run.dumps.iter().filter_map(|dump| match &dump.from {
                Some(from) => Some(json!([dump.levels, from])),
                None => match dump.levels {
                    0 => Some(json!([0, ""])),
                    1 => None,
                    levels => Some(json!([levels - 1, ""])),
                },
            }).collect::<Vec<_>>(),
            "time": run.session.time(),
            // The testbench's own wires and regs it kept, once a
            // `$dumpvars` named it: by name and width, each a row asked
            // for as `tb:` and its name.
            "watched": run.session.watched().iter().map(|(name, width)| json!([name, width])).collect::<Vec<_>>(),
            "module": run.module,
        });
        self.session = run.session;
        *self.cover.borrow_mut() = None;
        self.undo.clear();
        // The testbench drove the lines itself: a console is let go.
        self.console = None;
        Ok(answer.to_string())
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The module at the level looked at, if the path leads to one.
    fn looked_at(&self) -> Option<&creda_schem::model::Module> {
        let mut module = self.project.modules.get(&self.project.top)?;
        for step in &self.look {
            let instance = module.instances.iter().find(|each| each.id == *step)?;
            module = self.project.modules.get(&instance.of)?;
        }
        Some(module)
    }

    /// The states and transitions the run has been through, of the state
    /// machine at the level looked at: brought up to date from where it
    /// was last. `null` if that is not a machine.
    fn visited(&self) -> Json {
        let Some(module) = self.looked_at().filter(|module| module.fsm.is_some()) else {
            return Json::Null;
        };
        let mut kept = self.cover.borrow_mut();
        if kept
            .as_ref()
            .is_none_or(|cover| cover.path() != self.look.as_slice())
        {
            *kept = Some(creda_live::cover::Cover::new(self.look.clone()));
        }
        let cover = kept.as_mut().expect("made above");
        cover.update(&self.session, module);
        json!({"states": cover.states, "transitions": cover.transitions})
    }

    /// Gives an input a value, from text. Where no input is a clock,
    /// time then moves on one unit, so that each change made by hand is
    /// an instant of its own in the history.
    pub fn set(&mut self, input: &str, text: &str) -> Result<(), String> {
        self.session.set_text(input, text)?;
        self.undo.clear();
        if self.session.next_edge().is_none() {
            self.session.wait(1)?;
        }
        Ok(())
    }

    /// Makes a one bit input a clock of this period, low now.
    pub fn clock(&mut self, input: &str, period: u64) -> Result<(), String> {
        self.undo.clear();
        self.session.set_clock(input, period)
    }

    /// An input given a value, from text, from a time already run: the
    /// run played again with it, to where it was.
    pub fn set_from(&mut self, input: &str, at: u64, text: &str) -> Result<(), String> {
        let width = self
            .session
            .inputs()
            .iter()
            .find(|each| each.name == input)
            .map(|each| each.width)
            .ok_or_else(|| format!("there is no input `{input}`"))?;
        let value = creda_live::bench::parse_value(text, width)?;
        self.from(at, input, creda_live::bench::What::Value(value))
    }

    /// An input made a clock from a time already run.
    pub fn clock_from(&mut self, input: &str, at: u64, period: u64) -> Result<(), String> {
        self.from(at, input, creda_live::bench::What::Clock(period))
    }

    fn from(&mut self, at: u64, input: &str, what: creda_live::bench::What) -> Result<(), String> {
        let before = self.session.steps().to_vec();
        self.session.set_from(at, input, what)?;
        self.undo.push(before);
        if let Some(console) = &mut self.console {
            console.again(&self.session);
        }
        *self.cover.borrow_mut() = None;
        Ok(())
    }

    /// The last input set from a time past taken back: the steps as they
    /// were, played again. False if there is none.
    pub fn undo_from(&mut self) -> Result<bool, String> {
        let Some(steps) = self.undo.pop() else {
            return Ok(false);
        };
        self.session.play_steps(&steps)?;
        *self.cover.borrow_mut() = None;
        if let Some(console) = &mut self.console {
            console.again(&self.session);
        }
        Ok(true)
    }

    /// Moves to the next edge of any clock, `edges` times.
    pub fn edges(&mut self, edges: u32) -> Result<(), String> {
        for _ in 0..edges {
            let edge = self.session.next_edge().ok_or(NO_CLOCK)?;
            self.wait(edge - self.session.time())?;
        }
        Ok(())
    }

    /// Runs `cycles` periods of the fastest clock.
    pub fn cycles(&mut self, cycles: u32) -> Result<(), String> {
        let period = self.session.cycle().ok_or(NO_CLOCK)?;
        self.wait(period * u64::from(cycles))
    }

    /// Moves time on, through the console if one is attached.
    fn wait(&mut self, units: u64) -> Result<(), String> {
        match &mut self.console {
            Some(console) => console.wait(&mut self.session, units),
            None => self.session.wait(units),
        }
    }

    /// Attaches a serial console: `tx` the line it reads, `rx` the line it
    /// drives, either empty for none; a bit `cycles` cycles of the fastest
    /// clock. One already attached is let go.
    pub fn attach_console(&mut self, tx: &str, rx: &str, cycles: u64) -> Result<(), String> {
        let some = |name: &str| (!name.is_empty()).then(|| name.to_owned());
        let (tx, rx) = (some(tx), some(rx));
        self.console = None;
        self.console = Some(Console::new(
            &mut self.session,
            tx.as_deref(),
            rx.as_deref(),
            cycles,
        )?);
        Ok(())
    }

    /// The console made again on the session as it now is, as it was
    /// set; none if it no longer can be.
    fn console_again(&mut self) {
        if let Some(old) = self.console.take() {
            let (tx, rx, cycles) = (
                old.tx().map(str::to_owned),
                old.rx().map(str::to_owned),
                old.cycles(),
            );
            self.console =
                Console::new(&mut self.session, tx.as_deref(), rx.as_deref(), cycles).ok();
        }
    }

    pub fn detach_console(&mut self) {
        self.console = None;
    }

    /// Text typed at the console, each char a byte (those past 255 as
    /// `?`), sent on its line in after what it is sending.
    pub fn console_send(&mut self, text: &str) -> Result<(), String> {
        let console = self.console.as_mut().ok_or("no console is attached")?;
        let bytes: Vec<u8> = text
            .chars()
            .map(|each| u8::try_from(u32::from(each)).unwrap_or(b'?'))
            .collect();
        console.send(&self.session, &bytes)
    }

    /// What the console has read from its `from`th byte on, each byte a
    /// char.
    pub fn console_text(&self, from: usize) -> String {
        self.console
            .as_ref()
            .map(|console| console.text().chars().skip(from).collect())
            .unwrap_or_default()
    }

    /// Back to time zero, registers powered up as zero or as X, inputs
    /// and clocks as they are.
    pub fn restart(&mut self, zero: bool) -> Result<(), String> {
        let power_up = if zero { PowerUp::Zero } else { PowerUp::X };
        self.undo.clear();
        self.session.reset(power_up)?;
        // Read afresh from time zero.
        self.console_again();
        Ok(())
    }

    /// What every port and net of the level being looked at carried at
    /// a time, by its ID.
    pub fn values_at_json(&self, time: u64) -> Json {
        let session = &self.session;
        let bits: serde_json::Map<String, Json> = session
            .level(&self.look)
            .filter_map(|(number, signal)| {
                let value = session.value_at(number, time)?;
                Some((signal.id.clone(), Json::from(value.to_string())))
            })
            .collect();
        Json::from(bits)
    }

    /// The run so far as a VCD file: every port and net of the top
    /// module, as `creda play` writes it.
    pub fn vcd_text(&self) -> Result<String, String> {
        let mut out = Vec::new();
        creda_live::vcd::export(&self.session, &self.top, &mut out)
            .map_err(|error| error.to_string())?;
        String::from_utf8(out).map_err(|error| error.to_string())
    }

    /// What has been done to the inputs since time zero, as the bench
    /// file `creda play` takes.
    pub fn bench_text(&self) -> String {
        creda_live::bench::write(&self.session.bench())
    }

    /// Answers a waveform's request, both as JSON.
    pub fn window_json(&self, request: &str) -> Result<String, String> {
        let request: creda_live::wave::Request =
            serde_json::from_str(request).map_err(|error| error.to_string())?;
        let window = creda_live::wave::window(&self.session, &request);
        serde_json::to_string(&window).map_err(|error| error.to_string())
    }

    /// The state for the page: the time, what every port and net of the
    /// top module carries by its ID, and the inputs and outputs by name
    /// with their values as they are to be shown.
    pub fn state_json(&self) -> Json {
        let session = &self.session;
        // The top module's own: what is below it is asked for by level.
        let values: Vec<(&creda_live::Signal, Value)> = session
            .level(&[])
            .map(|(number, signal)| (signal, session.value(number)))
            .collect();
        // What is drawn: the level being looked at, which may be one
        // below the top.
        let bits: serde_json::Map<String, Json> = match self.look.is_empty() {
            true => values
                .iter()
                .map(|(signal, value)| (signal.id.clone(), Json::from(value.to_string())))
                .collect(),
            false => session
                .level(&self.look)
                .map(|(number, signal)| {
                    (
                        signal.id.clone(),
                        Json::from(session.value(number).to_string()),
                    )
                })
                .collect(),
        };
        let value_of = |id: &str| {
            let found = values.iter().find(|(signal, _)| signal.id == id);
            found.map(|(_, value)| value)
        };
        let inputs: Vec<Json> = session
            .inputs()
            .iter()
            .map(|input| {
                let value = value_of(&input.id);
                json!({
                    "id": input.id,
                    "name": input.name,
                    "width": input.width,
                    "bits": value.map(ToString::to_string),
                    // As it can be typed back.
                    "text": value.map(write_value),
                    // What opening again with this input kept takes.
                    "keep": match input.drive {
                        Drive::Clock { period, .. } => Some(format!("clock {period}")),
                        Drive::Value(_) => value.map(write_value),
                    },
                    "clock": match input.drive {
                        Drive::Clock { period, .. } => Some(period),
                        Drive::Value(_) => None,
                    },
                })
            })
            .collect();
        // The ports that are not inputs, in the order of the drawing:
        // signals are ports first, then nets, whose IDs begin with `n`.
        let outputs: Vec<Json> = values
            .iter()
            .filter(|(signal, _)| {
                signal.id.starts_with("p_")
                    && !session.inputs().iter().any(|input| input.id == signal.id)
            })
            .map(|(signal, value)| {
                json!({
                    "id": signal.id,
                    "name": signal.name,
                    "width": signal.width,
                    "bits": value.to_string(),
                    "text": written(&value.to_string()),
                })
            })
            .collect();
        json!({
            "time": session.time(),
            // The period of the fastest clock, if any input is one.
            "cycle": session.cycle(),
            "zero": session.power_up() == PowerUp::Zero,
            // What the history takes, in bytes, and the time it starts
            // at: after zero once the oldest of it has been dropped.
            "history": session.history().bytes(),
            "from": session.history().start(),
            // The memory the worker has taken in all, in bytes.
            "memory": memory(),
            "values": bits,
            // Of the state machine at that level: what the run has been
            // through.
            "visited": self.visited(),
            // Which level those are of: its path, as it was asked for.
            "look": self.look.join("/"),
            "inputs": inputs,
            "outputs": outputs,
            // How many inputs set from a time past there are to undo.
            "undo": self.undo.len(),
            // How many of a testbench's own wires and regs its run has
            // kept: none once the run is played again.
            "watched": session.watched().len(),
            // The serial console: its lines, its bit, how many bytes it
            // has read, how many it has still to send, and how many came
            // with no stop bit. What it read is asked for apart.
            "console": self.console.as_ref().map(|console| json!({
                "tx": console.tx(),
                "rx": console.rx(),
                "cycles": console.cycles(),
                "length": console.text().chars().count(),
                "queued": console.queued(),
                "broken": console.broken(),
            })),
        })
    }
}

#[wasm_bindgen]
impl Live {
    /// Starts simulating: the files as paths and texts in the same
    /// order, whether registers power up as zero and not X, and inputs
    /// to give values from the start, as names and texts in the same
    /// order.
    #[wasm_bindgen(constructor)]
    pub fn new(
        paths: Vec<String>,
        texts: Vec<String>,
        zero: bool,
        keep_names: Vec<String>,
        keep_texts: Vec<String>,
    ) -> Result<Live, JsError> {
        let files: Vec<(String, String)> = paths.into_iter().zip(texts).collect();
        let keep: Vec<(String, String)> = keep_names.into_iter().zip(keep_texts).collect();
        Live::open(&files, zero, &keep).map_err(|error| JsError::new(&error))
    }

    /// Gives an input a value, from text such as `12`, `0x1f`, `0b1x`
    /// or `x`.
    pub fn set_input(&mut self, input: &str, text: &str) -> Result<(), JsError> {
        self.set(input, text).map_err(|error| JsError::new(&error))
    }

    /// Makes a one bit input a clock of this period.
    /// An input given a value from a time already run; see
    /// [`Live::set_from`].
    pub fn set_input_from(&mut self, input: &str, time: f64, text: &str) -> Result<(), JsError> {
        self.set_from(input, time as u64, text)
            .map_err(|error| JsError::new(&error))
    }

    pub fn set_clock_from(&mut self, input: &str, time: f64, period: u32) -> Result<(), JsError> {
        self.clock_from(input, time as u64, u64::from(period))
            .map_err(|error| JsError::new(&error))
    }

    /// Takes back the last input set from a time past.
    pub fn undo_set_from(&mut self) -> Result<bool, JsError> {
        self.undo_from().map_err(|error| JsError::new(&error))
    }

    pub fn set_clock(&mut self, input: &str, period: u32) -> Result<(), JsError> {
        self.clock(input, u64::from(period))
            .map_err(|error| JsError::new(&error))
    }

    /// Moves to the next edge of any clock, `edges` times.
    pub fn step_edges(&mut self, edges: u32) -> Result<(), JsError> {
        self.edges(edges).map_err(|error| JsError::new(&error))
    }

    /// Runs `cycles` periods of the fastest clock.
    pub fn run_cycles(&mut self, cycles: u32) -> Result<(), JsError> {
        self.cycles(cycles).map_err(|error| JsError::new(&error))
    }

    /// Runs `cycles` periods of the fastest clock, or until a breakpoint
    /// comes true: that one, as JSON `{id, signal, condition, value,
    /// time}` (the value in hex), or nothing if none did.
    pub fn run_until(&mut self, cycles: u32) -> Result<String, JsError> {
        let hit = self
            .cycles_until(cycles)
            .map_err(|error| JsError::new(&error))?;
        Ok(hit.map_or(String::new(), |hit| {
            json!({
                "id": hit.id,
                "signal": hit.signal,
                "condition": hit.condition,
                "value": creda_live::breaks::hex(&hit.value),
                "time": hit.time,
            })
            .to_string()
        }))
    }

    /// Puts a run back as it was: a bench, as `bench` gives it, played
    /// from time zero to where it was taken. Its history, the waveform's,
    /// is made again with it.
    pub fn restore_bench(&mut self, text: &str) -> Result<(), JsError> {
        let bench = creda_live::bench::read(text).map_err(|error| JsError::new(&error))?;
        self.session = Session::replay(&self.project, &bench, &mut |_| {})
            .map_err(|error| JsError::new(&error))?;
        self.undo.clear();
        *self.cover.borrow_mut() = None;
        self.console = None;
        Ok(())
    }

    /// Puts a breakpoint on a signal: its number. See `creda_live::breaks`
    /// for the conditions.
    pub fn break_add(&mut self, signal: &str, condition: &str) -> Result<u32, JsError> {
        self.breaks
            .add(&self.session, signal, condition)
            .map_err(|error| JsError::new(&error))
    }

    pub fn break_remove(&mut self, id: u32) -> bool {
        self.breaks.remove(id)
    }

    pub fn break_enable(&mut self, id: u32, on: bool) -> bool {
        self.breaks.enable(id, on)
    }

    /// The breakpoints, as JSON: see [`Live::breaks_json`].
    pub fn breakpoints(&self) -> String {
        self.breaks_json().to_string()
    }

    /// Every signal a breakpoint can be put on, as JSON `[[name, width]]`.
    pub fn signal_names(&self) -> String {
        self.signal_names_json().to_string()
    }

    /// Plays a testbench in Verilog from time zero, registers powered up
    /// as they are now; its run is then what is simulated (its history
    /// the waveform's). As JSON: `{entries: [{time, line, text, failed}],
    /// failures: [{time, line, message}], finished, dumpfile, time}`.
    /// A testbench that cannot be played gives its problems, a line each.
    pub fn play_testbench(
        &mut self,
        name: &str,
        text: &str,
        limit: f64,
    ) -> Result<String, JsError> {
        self.testbench(name, text, limit as u64)
            .map_err(|error| JsError::new(&error))
    }

    /// Back to time zero, registers powered up as zero or as X.
    pub fn reset(&mut self, zero: bool) -> Result<(), JsError> {
        self.restart(zero).map_err(|error| JsError::new(&error))
    }

    /// The time the run has reached. A whole number as far as
    /// JavaScript counts them.
    pub fn time(&self) -> f64 {
        self.session.time() as f64
    }

    /// Answers a waveform's request, both as JSON: see
    /// `creda_live::wave`. It reads the history and changes nothing.
    pub fn window(&self, request: &str) -> Result<String, JsError> {
        self.window_json(request)
            .map_err(|error| JsError::new(&error))
    }

    /// What every port and net of the top module carried at a time, as
    /// JSON: the bits of each by its ID. One the history does not have
    /// at that time is left out.
    pub fn values_at(&self, time: f64) -> String {
        self.values_at_json(time as u64).to_string()
    }

    /// Chooses the level whose values the state has: the IDs of the
    /// instances from the top down to it, joined by `/`, or nothing
    /// for the top. A path that leads nowhere has no values.
    pub fn look(&mut self, path: &str) {
        self.look = path
            .split('/')
            .filter(|step| !step.is_empty())
            .map(str::to_owned)
            .collect();
    }

    /// The run so far as a VCD file.
    pub fn vcd(&self) -> Result<String, JsError> {
        self.vcd_text().map_err(|error| JsError::new(&error))
    }

    /// What has been done to the inputs since time zero, as a bench
    /// file.
    pub fn bench(&self) -> String {
        self.bench_text()
    }

    /// The state for the page, as JSON.
    pub fn state(&self) -> String {
        self.state_json().to_string()
    }

    /// Attaches a serial console; see [`Live::attach_console`].
    pub fn console_attach(&mut self, tx: &str, rx: &str, cycles: u32) -> Result<(), JsError> {
        self.attach_console(tx, rx, u64::from(cycles))
            .map_err(|error| JsError::new(&error))
    }

    pub fn console_detach(&mut self) {
        self.detach_console();
    }

    /// Text sent on the console's line in.
    pub fn console_type(&mut self, text: &str) -> Result<(), JsError> {
        self.console_send(text)
            .map_err(|error| JsError::new(&error))
    }

    /// What the console has read, from its `from`th byte on.
    pub fn console_read(&self, from: u32) -> String {
        self.console_text(from as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(name: &str) -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/projects")
            .join(name);
        let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap();
        vec![
            ("creda.toml".to_owned(), read(dir.join("creda.toml"))),
            (
                format!("modules/{name}.ron"),
                read(dir.join(format!("modules/{name}.ron"))),
            ),
        ]
    }

    #[test]
    fn the_alu_answers_at_once_with_no_clock() {
        let mut live = Live::open(&files("mini_alu"), false, &[]).unwrap();
        let state = live.state_json();
        assert_eq!(state["time"], 0);
        let names = |list: &Json| -> Vec<String> {
            let list = list.as_array().unwrap().iter();
            list.map(|each| each["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(&state["inputs"]), ["a", "b", "op"]);
        assert_eq!(names(&state["outputs"]), ["y", "zero"]);
        // Inputs start at zero: 0 + 0 is 0, and that is zero.
        let shown = |state: &Json| -> Vec<String> {
            let list = state["outputs"].as_array().unwrap().iter();
            list.map(|each| each["text"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(shown(&state), ["00", "1"]);

        // 3 + 5, 3 - 5, 3 & 5, 3 ^ 5, each as soon as it is set.
        live.set("a", "3").unwrap();
        live.set("b", "0x5").unwrap();
        let mut seen = Vec::new();
        for op in 0..4 {
            live.set("op", &op.to_string()).unwrap();
            seen.push(shown(&live.state_json()).join(" "));
        }
        assert_eq!(seen, ["08 0", "fe 0", "01 0", "06 0"]);
        live.set("b", "3").unwrap();
        assert_eq!(shown(&live.state_json()), ["00", "1"], "3 ^ 3");
        // With no clock, each change by hand moved time on one unit.
        let state = live.state_json();
        assert_eq!(state["time"], 7);
        assert_eq!(live.session().history().end(), 7);
        // What an input is, as bits and as it can be typed back.
        assert_eq!(
            state["inputs"][0],
            json!({"id": state["inputs"][0]["id"], "name": "a", "width": 8, "bits": "00000011", "text": "3", "keep": "3", "clock": null})
        );
        // Every port and net is in the values, by ID.
        let values = state["values"].as_object().unwrap();
        assert_eq!(values.len(), 5 + 9);
        assert_eq!(
            values[state["inputs"][0]["id"].as_str().unwrap()],
            "00000011"
        );

        // Unknown bits go through as they should: X and anything is X,
        // but X & 0 is 0.
        live.set("a", "x").unwrap();
        assert_eq!(shown(&live.state_json()), ["xx", "x"]);
        live.set("op", "2").unwrap();
        live.set("b", "0").unwrap();
        assert_eq!(shown(&live.state_json()), ["00", "1"]);

        // What cannot be set says why, and changes nothing.
        let before = live.state_json();
        assert_eq!(
            live.set("a", "256").unwrap_err(),
            "`256` does not fit in 8 bits"
        );
        assert_eq!(
            live.set("y", "1").unwrap_err(),
            "the top module has no input `y`"
        );
        assert_eq!(live.state_json(), before);
    }

    #[test]
    fn an_input_set_from_a_time_past_is_played_again_and_undone() {
        let mut live = Live::open(&files("counter"), false, &[]).unwrap();
        live.clock("clk", 10).unwrap();
        live.set("en", "1").unwrap();
        live.cycles(20).unwrap();
        let before = live.vcd_text().unwrap();
        let bench = live.bench_text();
        assert_eq!(live.state_json()["undo"], 0);
        live.set_from("en", 105, "0").unwrap();
        let state = live.state_json();
        assert_eq!(
            (state["time"].clone(), state["undo"].clone()),
            (json!(200), json!(1))
        );
        assert_ne!(live.vcd_text().unwrap(), before);
        assert!(
            live.bench_text()
                .contains("Step(at: 105, input: \"en\", value: \"0\")"),
            "{}",
            live.bench_text()
        );
        // A clock from a time, too.
        live.clock_from("clk", 150, 20).unwrap();
        assert_eq!(live.state_json()["undo"], 2);
        // Refused: why, and nothing changes.
        let now = live.vcd_text().unwrap();
        assert_eq!(
            live.set_from("en", 105, "2").unwrap_err(),
            "`2` does not fit in 1 bits"
        );
        assert_eq!(
            live.set_from("nope", 105, "0").unwrap_err(),
            "there is no input `nope`"
        );
        assert_eq!(live.vcd_text().unwrap(), now);
        // Undone, one and then the other: as it was.
        assert!(live.undo_from().unwrap());
        assert!(live.undo_from().unwrap());
        assert!(!live.undo_from().unwrap());
        assert_eq!(live.vcd_text().unwrap(), before);
        assert_eq!(live.bench_text(), bench);
        // Another change made by hand: nothing left to undo.
        live.set_from("en", 105, "0").unwrap();
        live.set("en", "1").unwrap();
        assert_eq!(live.state_json()["undo"], 0);
    }

    #[test]
    fn a_testbench_played_is_what_is_simulated_after() {
        let mut live = Live::open(&files("counter"), false, &[]).unwrap();
        let bench = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/designs/counter/tb.v"
        ))
        .unwrap();
        let answer: Json =
            serde_json::from_str(&live.testbench("tb.v", &bench, 1_000_000).unwrap()).unwrap();
        assert_eq!(answer["finished"], true);
        assert_eq!(answer["time"], 2610);
        assert_eq!(answer["failures"], json!([]));
        assert_eq!(
            answer["entries"][0],
            json!({"time": 70, "line": 18, "text": "after 5 enabled cycles q=5 wrap=0", "failed": false})
        );
        assert_eq!(answer["entries"].as_array().unwrap().len(), 4);
        // The run is the simulation now: its time, its history.
        let state = live.state_json();
        assert_eq!(state["time"], 2610);
        let vcd = live.vcd_text().unwrap();
        assert!(vcd.ends_with("#2610\n"), "{vcd}");
        // One that cannot be played changes nothing, and says why.
        let error = live
            .testbench("tb.v", "module tb; initial nope = 1; endmodule", 100)
            .unwrap_err();
        assert_eq!(error, "tb.v:1:20: there is no variable `nope`");
        assert_eq!(live.state_json()["time"], 2610);
    }

    #[test]
    fn a_run_is_handed_over_as_a_vcd_and_as_a_bench_that_plays_to_the_same() {
        let files = files("counter");
        let mut live = Live::open(&files, false, &[]).unwrap();
        live.clock("clk", 10).unwrap();
        live.set("rst", "1").unwrap();
        live.cycles(2).unwrap();
        live.set("rst", "0").unwrap();
        live.set("en", "1").unwrap();
        live.cycles(5).unwrap();
        let vcd = live.vcd_text().unwrap();
        assert!(vcd.contains("$scope module counter $end"), "{vcd}");
        assert!(vcd.contains("$var wire 8 $ q [7:0] $end"), "{vcd}");
        assert!(
            vcd.ends_with("#65\n1!\nb00000101 $\nb00000110 &\n#70\n0!\n#70\n"),
            "{vcd}"
        );

        let bench = live.bench_text();
        assert!(
            bench.contains("Step(at: 20, input: \"en\", value: \"1\")"),
            "{bench}"
        );
        assert!(bench.contains("until: 70"), "{bench}");
        // The state says what the history takes, and that it is whole.
        let state = live.state_json();
        assert!(state["history"].as_u64().unwrap() > 50, "{state}");
        assert_eq!(state["from"], 0);
        // The bench played on the same project writes the same file.
        let (project, ..) = read_files(&files).unwrap();
        let read = creda_live::bench::read(&bench).unwrap();
        let mut played = Vec::new();
        creda_live::vcd::play(&project, &read, &mut played).unwrap();
        assert_eq!(String::from_utf8(played).unwrap(), vcd);

        // With no clock, each change by hand is an instant of its own,
        // and the bench says when each was.
        let mut alu = Live::open(&self::files("mini_alu"), false, &[]).unwrap();
        alu.set("a", "3").unwrap();
        alu.set("b", "5").unwrap();
        let bench = alu.bench_text();
        assert!(
            bench.contains("Step(at: 1, input: \"b\", value: \"5\")"),
            "{bench}"
        );
        assert!(bench.contains("until: 2"), "{bench}");
    }

    fn levels() -> Vec<(String, String)> {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/levels");
        let read = |path: &str| {
            (
                path.to_owned(),
                std::fs::read_to_string(dir.join(path)).unwrap(),
            )
        };
        [
            "creda.toml",
            "modules/acc.ron",
            "modules/levels.ron",
            "modules/step.ron",
        ]
        .map(read)
        .to_vec()
    }

    #[test]
    fn the_values_are_those_of_the_level_looked_at() {
        let mut live = Live::open(&levels(), false, &[]).unwrap();
        live.clock("clk", 10).unwrap();
        live.set("rst", "1").unwrap();
        live.cycles(2).unwrap();
        live.set("rst", "0").unwrap();
        live.set("d", "0x13").unwrap();
        live.cycles(5).unwrap();
        // The top, to begin with: its own ports and nets, by ID.
        let top = live.state_json();
        assert_eq!(top["look"], "");
        assert_eq!(top["values"].as_object().unwrap().len(), 10);
        assert_eq!(top["values"]["p_wide"], "01011111");

        // One level down, each of the two: the same IDs, other values,
        // and of other widths.
        live.look("u_big");
        let big = live.state_json();
        assert_eq!(big["look"], "u_big");
        assert_eq!(big["values"].as_object().unwrap().len(), 8);
        assert_eq!(big["values"]["p_q"], "01011111");
        live.look("u_small");
        let little = live.state_json();
        assert_eq!(little["values"]["p_q"], "1111");
        assert_ne!(big["values"]["n_next"], little["values"]["n_next"]);
        // Two down.
        live.look("u_small/u_calc");
        let step = live.state_json();
        assert_eq!(
            (&step["look"], &step["values"]["n_sum"]),
            (&json!("u_small/u_calc"), &json!("0010"))
        );
        // The inputs and outputs are the top's whatever is looked at.
        assert_eq!(step["inputs"], top["inputs"]);
        assert_eq!(step["outputs"], top["outputs"]);
        assert_eq!(step["time"], 70);

        // The past is of the level looked at too.
        live.look("u_big");
        assert_eq!(live.values_at_json(4)["p_q"], "xxxxxxxx");
        assert_eq!(live.values_at_json(30)["p_q"], "00010011");
        live.look("");
        assert_eq!(live.values_at_json(30)["p_wide"], "00010011");
        assert_eq!(live.values_at_json(30).as_object().unwrap().len(), 10);
        // A path to nowhere has no values, and is no error.
        live.look("u_gone/u_calc");
        let nowhere = live.state_json();
        assert_eq!(nowhere["values"].as_object().unwrap().len(), 0);
        assert_eq!(nowhere["time"], 70);
    }

    #[test]
    fn the_counter_is_clocked_stepped_and_reset() {
        let mut live = Live::open(&files("counter"), false, &[]).unwrap();
        let q = |live: &Live| {
            live.state_json()["outputs"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let time = |live: &Live| live.state_json()["time"].as_u64().unwrap();
        // With no clock there is nothing to step.
        let no_clock = "no input is a clock; make one a clock to step or run";
        assert_eq!(live.edges(1).unwrap_err(), no_clock);
        assert_eq!(live.cycles(1).unwrap_err(), no_clock);
        assert_eq!(live.state_json()["cycle"], Json::Null);

        live.clock("clk", 10).unwrap();
        assert_eq!(live.state_json()["cycle"], 10);
        assert_eq!(live.state_json()["inputs"][0]["clock"], 10);
        assert_eq!(live.state_json()["inputs"][0]["keep"], "clock 10");
        // With a clock, a change by hand does not move time.
        live.set("rst", "1").unwrap();
        assert_eq!(time(&live), 0);
        live.cycles(1).unwrap();
        assert_eq!((time(&live), q(&live).as_str()), (10, "00"));
        live.set("rst", "0").unwrap();
        live.set("en", "1").unwrap();
        // An edge up counts; an edge down does not.
        live.edges(1).unwrap();
        assert_eq!((time(&live), q(&live).as_str()), (15, "01"));
        live.edges(1).unwrap();
        assert_eq!((time(&live), q(&live).as_str()), (20, "01"));
        live.cycles(1).unwrap();
        assert_eq!((time(&live), q(&live).as_str()), (30, "02"));
        live.cycles(5).unwrap();
        assert_eq!((time(&live), q(&live).as_str()), (80, "07"));
        live.edges(3).unwrap();
        assert_eq!((time(&live), q(&live).as_str()), (95, "09"));

        // Reset: time zero, the inputs and the clock as they were, the
        // register as it powers up.
        live.restart(false).unwrap();
        let state = live.state_json();
        assert_eq!((time(&live), q(&live).as_str()), (0, "xx"));
        assert_eq!(
            (
                &state["zero"],
                &state["inputs"][2]["bits"],
                &state["inputs"][0]["clock"]
            ),
            (&json!(false), &json!("1"), &json!(10))
        );
        live.cycles(3).unwrap();
        assert_eq!(q(&live), "xx", "never reset, never known");
        live.restart(true).unwrap();
        assert_eq!(live.state_json()["zero"], true);
        live.cycles(3).unwrap();
        assert_eq!(q(&live), "03", "powered up as zero, it counts from there");

        // What is kept across opening again: values, and clocks as such.
        let keep: Vec<(String, String)> = live.state_json()["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|input| {
                (
                    input["name"].as_str().unwrap().to_owned(),
                    input["keep"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(keep[0], ("clk".to_owned(), "clock 10".to_owned()));
        let mut again = Live::open(&files("counter"), true, &keep).unwrap();
        assert_eq!(again.state_json()["inputs"][0]["clock"], 10);
        again.cycles(2).unwrap();
        assert_eq!(q(&again), "02", "the clock runs and en is still 1");

        // What was, at a time: the history, as the sheet shows it under
        // the cursor.
        let then = again.values_at_json(15);
        let now = again.state_json()["values"].clone();
        let clk = again.state_json()["inputs"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let q = again.state_json()["outputs"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!((&then[&clk], &then[&q]), (&json!("1"), &json!("00000010")));
        assert_eq!((&now[&clk], &now[&q]), (&json!("0"), &json!("00000010")));
        assert_eq!(again.values_at_json(4)[&q], "00000000");
        assert_eq!(again.values_at_json(5)[&q], "00000001");
        assert_eq!(
            again.values_at_json(1_000_000),
            now,
            "past the end is the end"
        );
        assert_eq!(then.as_object().unwrap().len(), 7);

        // A clock given a value stops.
        again.set("clk", "0").unwrap();
        assert_eq!(again.state_json()["cycle"], Json::Null);
        assert_eq!(
            again.clock("en", 7).unwrap_err(),
            "a clock's period is an even number of time units, 2 or more, not 7"
        );
    }

    #[test]
    fn inputs_are_kept_when_a_session_is_opened_again() {
        let keep = [
            ("en".to_owned(), "1".to_owned()),
            ("gone".to_owned(), "1".to_owned()),
            ("rst".to_owned(), "300".to_owned()),
        ];
        let live = Live::open(&files("counter"), true, &keep).unwrap();
        let state = live.state_json();
        let bits: Vec<&str> = state["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|input| input["bits"].as_str().unwrap())
            .collect();
        assert_eq!(bits, ["0", "0", "1"], "clk, rst, en");
        assert_eq!(state["time"], 0);
        // Powered up as zero, the count is known before any clock.
        assert_eq!(state["outputs"][0]["text"], "00");
        let unknown = Live::open(&files("counter"), false, &[]).unwrap();
        assert_eq!(unknown.state_json()["outputs"][0]["text"], "xx");

        assert_eq!(
            Live::open(&[], false, &[]).err().unwrap(),
            "there is no `creda.toml`, so this is not a project"
        );
    }
}
