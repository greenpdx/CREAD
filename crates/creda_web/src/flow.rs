//! What the page needs of a LibreLane run that is worked out in Rust: the
//! verdict on a run and its summary, said as `creda flow run` says them,
//! and files picked from a run packed in a zip. The server itself is
//! called from the page (`web/src/flow.ts`), by `fetch` and `EventSource`.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

/// The summary of a run and what keeps it from being clean, from its
/// metrics as JSON: `{"rows": [[said, value], ...], "wrong": [...]}`.
#[wasm_bindgen]
pub fn flow_verdict(metrics_json: &str) -> String {
    let metrics: BTreeMap<String, Value> = serde_json::from_str(metrics_json).unwrap_or_default();
    json!({
        "rows": creda_flow::summary_rows(&metrics),
        "wrong": creda_flow::clean(&metrics),
    })
    .to_string()
}

/// A zip of files: their paths, their sizes, and their bytes one after
/// the other, in that order.
#[wasm_bindgen]
pub fn zip_files(paths: Vec<String>, sizes: Vec<u32>, data: &[u8]) -> Result<Vec<u8>, String> {
    if paths.len() != sizes.len() {
        return Err(format!("{} paths and {} sizes", paths.len(), sizes.len()));
    }
    let mut files = Vec::new();
    let mut at = 0;
    for (path, size) in paths.into_iter().zip(sizes) {
        let end = at + size as usize;
        let bytes = data
            .get(at..end)
            .ok_or_else(|| format!("`{path}` runs past the bytes given"))?;
        files.push((path, bytes.to_vec()));
        at = end;
    }
    if at != data.len() {
        return Err(format!(
            "{} bytes given past the last file",
            data.len() - at
        ));
    }
    Ok(crate::zip::pack(&files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verdict_as_the_command_line_gives_it() {
        let said: Value = serde_json::from_str(&flow_verdict(
            r#"{"design__instance__count__stdcell": 124, "timing__setup__ws": -0.25, "magic__drc_error__count": 0}"#,
        ))
        .unwrap();
        assert_eq!(
            said,
            json!({
                "rows": [["cells", "124"], ["worst setup slack, ns", "-0.2500"], ["DRC errors, Magic", "0"]],
                "wrong": ["timing__setup__ws is -0.25, timing not met"],
            })
        );
    }

    #[test]
    fn files_zipped_come_out_as_they_went_in() {
        let zipped = zip_files(
            vec!["a/b.txt".to_owned(), "c.bin".to_owned()],
            vec![3, 2],
            b"abc\x00\xff",
        )
        .unwrap();
        assert_eq!(
            crate::zip::unpack(&zipped).unwrap(),
            [
                ("a/b.txt".to_owned(), b"abc".to_vec()),
                ("c.bin".to_owned(), vec![0, 0xff])
            ]
        );
        assert!(zip_files(vec!["a".to_owned()], vec![4], b"abc").is_err());
        assert!(zip_files(vec!["a".to_owned()], vec![2], b"abc").is_err());
    }
}
