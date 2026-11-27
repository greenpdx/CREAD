//! A run as a VCD file.

use std::io::{self, Write};

use creda_schem::Project;
use creda_wave::vcd::Writer;

use crate::bench::Unsized;
use crate::session::Session;

/// What one time unit of a session is called in a VCD file.
pub const TIMESCALE: &str = "1ns";

/// Writes the history of a session to `out` as a VCD: every port and
/// net of the top module and of every instance below it, all of them at
/// the time the history starts, and after that each one when it
/// changes. The outer scope is `scope`, the top module's name, and each
/// instance is a scope inside the one that holds it. The file ends with the time the run has reached.
pub fn export(session: &Session, scope: &str, out: impl Write) -> io::Result<()> {
    let paths: Vec<String> = session
        .signals()
        .iter()
        .map(|signal| format!("{scope}.{}", signal.name))
        .collect();
    let vars: Vec<(&str, u32)> = paths
        .iter()
        .map(String::as_str)
        .zip(session.signals().iter().map(|signal| signal.width))
        .collect();
    let mut writer = Writer::new(out, TIMESCALE, &vars)?;
    let mut failure = None;
    // A change is of a track, and is written for every signal that has
    // that track: each name in the file has its own line.
    session.history().each_change(&mut |time, track, value| {
        for signal in session.signals_of(track) {
            if failure.is_none() {
                failure = writer.change(time, *signal, &value).err();
            }
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    let mut out = writer.finish()?;
    writeln!(out, "#{}", session.history().end())?;
    out.flush()
}

/// Plays a bench on a project and writes the run to `out` as a VCD.
pub fn play(project: &Project, bench: &Unsized, out: impl Write) -> Result<Session, String> {
    let session = Session::replay(project, bench, &mut |_| {})?;
    export(&session, &project.top, out).map_err(|error| error.to_string())?;
    Ok(session)
}
