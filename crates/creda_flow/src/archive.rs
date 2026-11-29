//! The results of a run come as a `.tar.gz`: gzip, then tar. Both read
//! here: the gzip by `miniz_oxide`, the tar by hand (ustar, with the long
//! names of pax and GNU).

/// A file of an archive: its path and contents. Folders are left out.
#[derive(Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub data: Vec<u8>,
}

/// The contents of a gzip file.
pub fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 18 || bytes[0] != 0x1f || bytes[1] != 0x8b || bytes[2] != 8 {
        return Err("not a gzip file".to_owned());
    }
    let flags = bytes[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let extra = usize::from(bytes[at]) | usize::from(bytes[at + 1]) << 8;
        at += 2 + extra;
    }
    for flag in [8, 16] {
        if flags & flag != 0 {
            while at < bytes.len() && bytes[at] != 0 {
                at += 1;
            }
            at += 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let body = bytes
        .get(at..bytes.len() - 8)
        .ok_or("a gzip file cut short")?;
    miniz_oxide::inflate::decompress_to_vec(body)
        .map_err(|error| format!("the gzip does not inflate: {error:?}"))
}

fn octal(field: &[u8]) -> Result<u64, String> {
    let text: String = field
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as char)
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(text, 8).map_err(|_| format!("`{text}` is not octal"))
}

fn text(field: &[u8]) -> String {
    String::from_utf8_lossy(
        &field[..field
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(field.len())],
    )
    .into_owned()
}

/// The path a pax header gives, if it gives one.
fn pax_path(data: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(data);
    text.lines().find_map(|line| {
        let (_, record) = line.split_once(' ')?;
        record.strip_prefix("path=").map(str::to_owned)
    })
}

/// The files of a tar.
pub fn untar(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    let mut at = 0;
    let mut long_name: Option<String> = None;
    while at + 512 <= bytes.len() {
        let header = &bytes[at..at + 512];
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        let size = octal(&header[124..136])? as usize;
        let kind = header[156];
        let data_start = at + 512;
        let data = bytes
            .get(data_start..data_start + size)
            .ok_or("a tar cut short")?;
        at = data_start + size.div_ceil(512) * 512;
        match kind {
            b'x' => long_name = pax_path(data),
            b'L' => long_name = Some(text(data)),
            b'0' | 0 | b'7' => {
                let path = long_name.take().unwrap_or_else(|| {
                    let (prefix, name) = (text(&header[345..500]), text(&header[0..100]));
                    if &header[257..262] == b"ustar" && !prefix.is_empty() {
                        format!("{prefix}/{name}")
                    } else {
                        name
                    }
                });
                entries.push(Entry {
                    path,
                    data: data.to_vec(),
                });
            }
            _ => long_name = None,
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A header block of a tar.
    fn header(name: &str, kind: u8, size: usize) -> [u8; 512] {
        let mut block = [0u8; 512];
        let kept = name.len().min(100);
        block[..kept].copy_from_slice(&name.as_bytes()[..kept]);
        block[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        block[156] = kind;
        block[257..263].copy_from_slice(b"ustar\0");
        block
    }

    /// Data in a tar, filled to a whole block.
    fn put(out: &mut Vec<u8>, data: &[u8]) {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }

    /// A tar of files, as `tar` writes one, a long name by pax.
    fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, data) in files {
            if name.len() > 100 {
                // A pax record is its own length, a space, and key=value.
                let record = format!(" path={name}\n");
                let record = format!(
                    "{}{record}",
                    record.len() + (record.len() + 2).to_string().len()
                );
                out.extend_from_slice(&header("PaxHeader", b'x', record.len()));
                put(&mut out, record.as_bytes());
            }
            out.extend_from_slice(&header(name, b'0', data.len()));
            put(&mut out, data);
        }
        out.extend_from_slice(&[0; 1024]);
        out
    }

    #[test]
    fn a_tar_gz_read_back() {
        let long = format!("final/{}/top.gds", "deep".repeat(30));
        let files: Vec<(&str, &[u8])> = vec![
            ("final/metrics.json", b"{\"a\": 1}"),
            (&long, &[7u8; 700]),
            ("empty", b""),
        ];
        let tarred = tar(&files);
        let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
        gz.extend(miniz_oxide::deflate::compress_to_vec(&tarred, 6));
        gz.extend([0; 8]);
        let entries = untar(&gunzip(&gz).unwrap()).unwrap();
        let read: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.data.as_slice()))
            .collect();
        assert_eq!(read, files);
    }

    #[test]
    fn a_gzip_with_its_file_name_and_a_tar_with_a_prefix() {
        // gzip as `gzip` writes it, the file's name in its header.
        let mut tarred = Vec::new();
        let mut block = header("top.gds", b'0', 3);
        block[345..355].copy_from_slice(b"final/gds\0");
        tarred.extend_from_slice(&block);
        put(&mut tarred, b"GDS");
        tarred.extend_from_slice(&[0; 1024]);
        let mut gz = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 3];
        gz.extend_from_slice(b"archive.tar\0");
        gz.extend(miniz_oxide::deflate::compress_to_vec(&tarred, 6));
        gz.extend([0; 8]);
        let entries = untar(&gunzip(&gz).unwrap()).unwrap();
        assert_eq!(
            entries,
            [Entry {
                path: "final/gds/top.gds".to_owned(),
                data: b"GDS".to_vec()
            }]
        );
    }

    #[test]
    fn not_gzip_is_said() {
        assert_eq!(
            gunzip(b"plain text, not gzipped").unwrap_err(),
            "not a gzip file"
        );
    }
}
