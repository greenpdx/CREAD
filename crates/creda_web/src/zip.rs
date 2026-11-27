//! A project as one zip file, for browsers that cannot open a folder.
//!
//! Only what that needs: files, deflated or stored, in one archive of
//! less than four gigabytes. What is written is the same bytes for the
//! same files, since nothing in it depends on the clock.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

/// The most one file may unpack to. A project is text; anything near
/// this is not one.
const LIMIT: usize = 64 << 20;

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
/// Midnight, January 1, 1980: the earliest date the format can hold.
const DATE: u16 = 0x0021;
/// Names are UTF-8.
const UTF8: u16 = 1 << 11;

/// The CRC-32 of the zip format.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (!(crc & 1)).wrapping_add(1));
        }
    }
    !crc
}

fn u16_to(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn u32_to(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

/// Packs files, each a path and its bytes, in the order given.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (path, bytes) in files {
        let deflated = compress_to_vec(bytes, 6);
        // Stored when deflating does not help.
        let (method, data) = if deflated.len() < bytes.len() {
            (8u16, &deflated)
        } else {
            (0u16, bytes)
        };
        let offset = out.len() as u32;
        // What a local header and a directory entry both say.
        let mut common = Vec::new();
        u16_to(&mut common, 20); // the version needed to unpack
        u16_to(&mut common, UTF8);
        u16_to(&mut common, method);
        u16_to(&mut common, 0); // time
        u16_to(&mut common, DATE);
        u32_to(&mut common, crc32(bytes));
        u32_to(&mut common, data.len() as u32);
        u32_to(&mut common, bytes.len() as u32);
        u16_to(&mut common, path.len() as u16);
        u16_to(&mut common, 0); // no extra field

        u32_to(&mut out, LOCAL);
        out.extend(&common);
        out.extend(path.as_bytes());
        out.extend(data);

        u32_to(&mut directory, CENTRAL);
        u16_to(&mut directory, 20); // made by
        directory.extend(&common);
        u16_to(&mut directory, 0); // no comment
        u16_to(&mut directory, 0); // disk
        u16_to(&mut directory, 0); // internal attributes
        u32_to(&mut directory, 0); // external attributes
        u32_to(&mut directory, offset);
        directory.extend(path.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&directory);
    u32_to(&mut out, END);
    u16_to(&mut out, 0);
    u16_to(&mut out, 0);
    u16_to(&mut out, files.len() as u16);
    u16_to(&mut out, files.len() as u16);
    u32_to(&mut out, directory.len() as u32);
    u32_to(&mut out, start);
    u16_to(&mut out, 0);
    out
}

/// Reads little-endian numbers out of a slice, refusing to run off it.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .filter(|end| *end <= self.bytes.len());
        let end = end.ok_or("the zip file is cut short")?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn u16(&mut self) -> Result<u16, String> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// Unpacks every file of a zip, with its path. Folders are left out.
pub fn unpack(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    // The end record is last, before a comment of at most 65,535 bytes.
    let signature = END.to_le_bytes();
    let earliest = bytes.len().saturating_sub(22 + 65_535);
    let end = (earliest..bytes.len().saturating_sub(21))
        .rev()
        .find(|at| bytes[*at..*at + 4] == signature)
        .ok_or("this is not a zip file")?;
    let mut reader = Reader {
        bytes,
        at: end + 10,
    };
    let count = reader.u16()?;
    let _size = reader.u32()?;
    let start = reader.u32()?;
    if count == 0xffff || start == 0xffff_ffff {
        return Err(
            "the zip file is in the format for very large archives, which is not read".into(),
        );
    }

    let mut files = Vec::new();
    let mut entry = Reader {
        bytes,
        at: start as usize,
    };
    for _ in 0..count {
        if entry.u32()? != CENTRAL {
            return Err("the zip file's list of contents is damaged".into());
        }
        let _made_by = entry.u16()?;
        let _needed = entry.u16()?;
        let flags = entry.u16()?;
        let method = entry.u16()?;
        let _time = entry.u32()?;
        let crc = entry.u32()?;
        let packed = entry.u32()? as usize;
        let size = entry.u32()? as usize;
        let name_length = entry.u16()? as usize;
        let extra_length = entry.u16()? as usize;
        let comment_length = entry.u16()? as usize;
        let _disk = entry.u16()?;
        let _internal = entry.u16()?;
        let _external = entry.u32()?;
        let offset = entry.u32()? as usize;
        let name = String::from_utf8_lossy(entry.take(name_length)?).into_owned();
        entry.take(extra_length + comment_length)?;
        if name.ends_with('/') {
            continue;
        }
        if flags & 1 != 0 {
            return Err(format!("`{name}` in the zip file is encrypted"));
        }
        if size > LIMIT {
            return Err(format!(
                "`{name}` in the zip file is too large to be part of a project"
            ));
        }

        // The local header says again how long the name is, and has an
        // extra field of its own length.
        let mut local = Reader { bytes, at: offset };
        if local.u32()? != LOCAL {
            return Err(format!("`{name}` is not where the zip file says it is"));
        }
        local.take(22)?;
        let skip = local.u16()? as usize + local.u16()? as usize;
        local.take(skip)?;
        let data = local.take(packed)?;
        let unpacked = match method {
            0 => data.to_vec(),
            8 => decompress_to_vec_with_limit(data, LIMIT)
                .map_err(|_| format!("`{name}` in the zip file is damaged"))?,
            other => {
                return Err(format!(
                    "`{name}` in the zip file is packed by method {other}, which is not read"
                ));
            }
        };
        if unpacked.len() != size || crc32(&unpacked) != crc {
            return Err(format!("`{name}` in the zip file is damaged"));
        }
        files.push((name, unpacked));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<(String, Vec<u8>)> {
        vec![
            ("p/creda.toml".to_owned(), b"name = \"p\"\n".to_vec()),
            (
                "p/modules/long.ron".to_owned(),
                "Wire(id: \"w_a\", net: \"n_a\", path: [(1, 2), (3, 2)]),\n"
                    .repeat(200)
                    .into_bytes(),
            ),
            ("p/modules/émpty.ron".to_owned(), Vec::new()),
            ("p/noise.bin".to_owned(), (0..=255).collect()),
        ]
    }

    #[test]
    fn the_checksum_is_the_usual_one() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    #[test]
    fn what_is_packed_unpacks_the_same() {
        let files = sample();
        let zip = pack(&files);
        assert_eq!(unpack(&zip).unwrap(), files);
        assert_eq!(pack(&files), zip, "the same files give the same bytes");
        // The long one was deflated, the noise stored.
        assert!(zip.len() < 2000, "{}", zip.len());
        assert_eq!(unpack(&pack(&[])).unwrap(), []);
    }

    #[test]
    fn damage_is_reported_and_never_panics() {
        let zip = pack(&sample());
        assert_eq!(unpack(b"not a zip").unwrap_err(), "this is not a zip file");
        assert_eq!(unpack(&[]).unwrap_err(), "this is not a zip file");
        // Any one byte changed, or the end cut off anywhere: an error or
        // files, and not a panic. Most changes are caught.
        let mut caught = 0;
        for at in 0..zip.len() {
            let mut bad = zip.clone();
            bad[at] ^= 0x55;
            if unpack(&bad).map_or(true, |files| files != sample()) {
                caught += 1;
            }
            let _ = unpack(&zip[..at]);
        }
        // A byte of a file that was stored as it is: only the checksum
        // can tell.
        let noise: Vec<u8> = (0..=255).collect();
        let stored = zip.windows(256).position(|window| window == noise).unwrap();
        let mut bad = zip.clone();
        bad[stored + 100] ^= 1;
        assert_eq!(
            unpack(&bad).unwrap_err(),
            "`p/noise.bin` in the zip file is damaged"
        );
        // Not caught: what unpacking has no use for, such as dates and
        // the second copy of each name, which is a quarter of so small
        // an archive.
        assert!(caught * 3 > zip.len() * 2, "{caught} of {}", zip.len());
    }

    /// Against another program's reading and writing of the format.
    #[test]
    fn python_reads_ours_and_we_read_its() {
        use std::process::Command;
        let python = |script: &str, path: &std::path::Path| {
            Command::new("python3")
                .arg("-c")
                .arg(script)
                .arg(path)
                .output()
        };
        let folder = std::env::temp_dir().join(format!("creda-zip-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let ours = folder.join("ours.zip");
        std::fs::write(&ours, pack(&sample())).unwrap();
        let read = "import sys, zipfile\n\
            z = zipfile.ZipFile(sys.argv[1])\n\
            assert z.testzip() is None\n\
            print(*[f'{i.filename}:{i.file_size}:{i.compress_type}' for i in z.infolist()])";
        let Ok(output) = python(read, &ours) else {
            eprintln!("python3 is not here; not checked");
            return;
        };
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            "p/creda.toml:11:0 p/modules/long.ron:10600:8 p/modules/émpty.ron:0:0 p/noise.bin:256:0"
        );

        let theirs = folder.join("theirs.zip");
        let write = "import sys, zipfile\n\
            z = zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED)\n\
            z.mkdir('q')\n\
            z.writestr('q/creda.toml', 'name = \"q\"\\n')\n\
            z.writestr('q/modules/é.ron', 'Module(' * 500)\n\
            z.writestr(zipfile.ZipInfo('q/stored.txt'), 'as it is')\n\
            z.close()";
        let output = python(write, &theirs).unwrap();
        assert!(output.status.success(), "{output:?}");
        let files = unpack(&std::fs::read(&theirs).unwrap()).unwrap();
        assert_eq!(
            files,
            [
                ("q/creda.toml".to_owned(), b"name = \"q\"\n".to_vec()),
                (
                    "q/modules/é.ron".to_owned(),
                    "Module(".repeat(500).into_bytes()
                ),
                ("q/stored.txt".to_owned(), b"as it is".to_vec()),
            ]
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
