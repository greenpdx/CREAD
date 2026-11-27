//! A played bench as a VCD file.

use std::io::{self, Write};

use creda_core::value::Value;
use creda_schem::Project;
use creda_wave::vcd::Writer;

use crate::bench::Unsized;
use crate::session::Session;

/// What one time unit of a session is called in a VCD file.
pub const TIMESCALE: &str = "1ns";

/// Plays a bench on a project and writes every port and net of the top
/// module to `out` as a VCD: all of them at time zero, and after that
/// each one when it changes. The scope is the top module's name. The
/// file ends with the time the bench ends at.
pub fn play(project: &Project, bench: &Unsized, out: impl Write) -> Result<Session, String> {
    let mut state: Option<(Writer<_>, Vec<Value>)> = None;
    let mut out = Some(out);
    let mut failure: Option<io::Error> = None;
    let mut each = |session: &Session| {
        let now = session.values();
        let result = (|| -> io::Result<()> {
            match &mut state {
                None => {
                    let paths: Vec<String> = session
                        .signals()
                        .iter()
                        .map(|signal| format!("{}.{}", project.top, signal.name))
                        .collect();
                    let vars: Vec<(&str, u32)> = paths
                        .iter()
                        .map(String::as_str)
                        .zip(session.signals().iter().map(|signal| signal.width))
                        .collect();
                    let out = out.take().expect("the header is written once");
                    let mut writer = Writer::new(out, TIMESCALE, &vars)?;
                    for (number, value) in now.iter().enumerate() {
                        writer.change(session.time(), number, value)?;
                    }
                    state = Some((writer, now));
                }
                Some((writer, last)) => {
                    for (number, value) in now.iter().enumerate() {
                        if *value != last[number] {
                            writer.change(session.time(), number, value)?;
                        }
                    }
                    *last = now;
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            failure.get_or_insert(error);
        }
    };
    let session = Session::replay(project, bench, &mut each)?;
    if let Some(error) = failure {
        return Err(error.to_string());
    }
    let (writer, _) = state.expect("the first instant is always written");
    let mut out = writer.finish().map_err(|error| error.to_string())?;
    writeln!(out, "#{}", session.time()).map_err(|error| error.to_string())?;
    out.flush().map_err(|error| error.to_string())?;
    Ok(session)
}
