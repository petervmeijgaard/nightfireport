//! What the page shows once an ISO 9660 image has opened.
//!
//! The listing is the root directory only. One file is then read and parsed:
//! `/SYSTEM.CNF`, the boot record on a PlayStation 2 disc. File payloads other
//! than that record are not read.
//!
//! The wasm inspect path and the unit test are the callers. A host build of the
//! library has neither, so unused-function warnings are allowed there.
#![cfg_attr(not(any(test, target_arch = "wasm32")), allow(dead_code))]

use nf_formats::iso9660::{IsoEntry, IsoImage};
use std::io::{Read, Seek};

/// Root entries, then the text of `/SYSTEM.CNF` and the file `BOOT2` names.
pub fn disc_report<R: Read + Seek>(iso: &IsoImage<R>) -> String {
    let mut root: Vec<&IsoEntry> = iso.entries().iter().filter(|e| is_root(&e.path)).collect();
    root.sort_by(|a, b| a.path.cmp(&b.path));
    let mut lines = Vec::new();
    lines.push("ISO 9660".to_string());
    lines.push(format!("volume {}", iso.volume_id()));
    lines.push(format!("sectors {}", iso.sector_count()));
    lines.push(format!("root {}", root.len()));
    for entry in &root {
        if entry.is_directory {
            lines.push(format!("dir {}", entry.path));
        } else {
            lines.push(format!("file {} {}", entry.path, entry.size));
        }
    }
    lines.push(sample_cnf(iso));
    lines.join("\n")
}

fn is_root(path: &str) -> bool {
    match path.strip_prefix('/') {
        Some(rest) => !rest.is_empty() && !rest.contains('/'),
        None => false,
    }
}

/// `BOOT2 = cdrom0:\SLUS_205.79;1` → `SLUS_205.79`.
fn boot_file(cnf: &str) -> Option<String> {
    let raw = cnf.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("BOOT2")
            .then(|| value.trim())
    })?;
    let name = raw.rsplit(['\\', '/', ':']).next().unwrap_or(raw);
    let name = name.split(';').next().unwrap_or(name).trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_ascii_uppercase())
    }
}

fn sample_cnf<R: Read + Seek>(iso: &IsoImage<R>) -> String {
    let Some(entry) = iso.find("/SYSTEM.CNF") else {
        return "sample /SYSTEM.CNF: not on the disc".to_string();
    };
    if entry.is_directory {
        return "sample /SYSTEM.CNF: not a file".to_string();
    }
    // A real SYSTEM.CNF is a few dozen bytes. Refuse to dump a mis-named payload.
    if entry.size > 4096 {
        return format!(
            "sample /SYSTEM.CNF: {} bytes, too large to show",
            entry.size
        );
    }
    let bytes = match iso.read_file(entry) {
        Ok(bytes) => bytes,
        Err(err) => return format!("sample /SYSTEM.CNF: read failed: {err}"),
    };
    if bytes.len() != entry.size as usize {
        return format!(
            "sample /SYSTEM.CNF: short read {} of {}",
            bytes.len(),
            entry.size
        );
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut out = format!(
        "sample /SYSTEM.CNF {} bytes\n{}",
        bytes.len(),
        text.trim_end()
    );
    match boot_file(&text) {
        Some(name) => out.push_str(&format!("\nboot {name}")),
        None => out.push_str("\nboot (no BOOT2)"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nf_formats::iso9660::{IsoImage, SECTOR_SIZE};
    use std::io::Cursor;

    fn both_endian32(buf: &mut [u8], at: usize, value: u32) {
        buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
        buf[at + 4..at + 8].copy_from_slice(&value.to_be_bytes());
    }

    fn dir_record(lba: u32, size: u32, dir: bool, name: &[u8]) -> Vec<u8> {
        let len = (33 + name.len() + 1) & !1;
        let mut record = vec![0u8; len];
        record[0] = len as u8;
        both_endian32(&mut record, 2, lba);
        both_endian32(&mut record, 10, size);
        record[25] = if dir { 2 } else { 0 };
        record[32] = name.len() as u8;
        record[33..33 + name.len()].copy_from_slice(name);
        record
    }

    /// Tiny ISO 9660 image: root holds `SYSTEM.CNF`, `SLUS_205.79`, `ACTION.ELF`,
    /// and directory `DATA` with `A.BIN`. No game bytes.
    fn mini_iso(cnf: &str) -> Vec<u8> {
        let boot = b"boot-stand-in";
        let action = b"action-stand-in";
        let mut img = vec![0u8; 32 * SECTOR_SIZE];
        let pvd = &mut img[16 * SECTOR_SIZE..17 * SECTOR_SIZE];
        pvd[0] = 1;
        pvd[1..6].copy_from_slice(b"CD001");
        pvd[6] = 1;
        pvd[40..72].copy_from_slice(format!("{:<32}", "NIGHTFIRE").as_bytes());
        both_endian32(pvd, 80, 32);
        pvd[128..130].copy_from_slice(&(SECTOR_SIZE as u16).to_le_bytes());
        let root = dir_record(20, SECTOR_SIZE as u32, true, &[0]);
        pvd[156..156 + root.len()].copy_from_slice(&root);

        let cnf_bytes = cnf.as_bytes();
        let mut root_dir = Vec::new();
        root_dir.extend(dir_record(20, SECTOR_SIZE as u32, true, &[0]));
        root_dir.extend(dir_record(20, SECTOR_SIZE as u32, true, &[1]));
        root_dir.extend(dir_record(21, SECTOR_SIZE as u32, true, b"DATA"));
        root_dir.extend(dir_record(23, boot.len() as u32, false, b"SLUS_205.79;1"));
        root_dir.extend(dir_record(24, action.len() as u32, false, b"ACTION.ELF;1"));
        root_dir.extend(dir_record(
            22,
            cnf_bytes.len() as u32,
            false,
            b"SYSTEM.CNF;1",
        ));
        assert!(root_dir.len() <= SECTOR_SIZE);
        img[20 * SECTOR_SIZE..20 * SECTOR_SIZE + root_dir.len()].copy_from_slice(&root_dir);

        let mut data_dir = Vec::new();
        data_dir.extend(dir_record(21, SECTOR_SIZE as u32, true, &[0]));
        data_dir.extend(dir_record(20, SECTOR_SIZE as u32, true, &[1]));
        data_dir.extend(dir_record(25, 5, false, b"A.BIN;1"));
        img[21 * SECTOR_SIZE..21 * SECTOR_SIZE + data_dir.len()].copy_from_slice(&data_dir);
        img[22 * SECTOR_SIZE..22 * SECTOR_SIZE + cnf_bytes.len()].copy_from_slice(cnf_bytes);
        img[23 * SECTOR_SIZE..23 * SECTOR_SIZE + boot.len()].copy_from_slice(boot);
        img[24 * SECTOR_SIZE..24 * SECTOR_SIZE + action.len()].copy_from_slice(action);
        img[25 * SECTOR_SIZE..25 * SECTOR_SIZE + 5].copy_from_slice(b"hello");
        img
    }

    const CNF: &str = "BOOT2 = cdrom0:\\SLUS_205.79;1\r\nVER = 1.00\r\nVMODE = NTSC\r\n";

    #[test]
    fn reports_the_root_and_a_parsed_system_cnf() {
        let img = mini_iso(CNF);
        let iso = IsoImage::new(Cursor::new(img)).unwrap();
        let report = disc_report(&iso);
        let cnf_len = CNF.len();
        assert_eq!(
            report.lines().take(8).collect::<Vec<_>>(),
            vec![
                "ISO 9660",
                "volume NIGHTFIRE",
                "sectors 32",
                "root 4",
                "file /ACTION.ELF 15",
                "dir /DATA",
                "file /SLUS_205.79 13",
                &format!("file /SYSTEM.CNF {cnf_len}"),
            ]
        );
        assert!(report.contains("sample /SYSTEM.CNF"));
        assert!(report.contains("VMODE = NTSC"));
        assert!(report.lines().any(|line| line == "boot SLUS_205.79"));
        // The nested file is on the image and is not a root line.
        assert_eq!(
            iso.read_file(iso.find("/DATA/A.BIN").unwrap()).unwrap(),
            b"hello"
        );
        assert!(!report.contains("A.BIN"));
        // Sister: a one-byte size slip, or listing the nested file, is a different report.
        assert!(!report.contains(&format!("file /SYSTEM.CNF {}", cnf_len + 1)));
        assert!(!report.contains("file /DATA/A.BIN"));

        let other = disc_report(
            &IsoImage::new(Cursor::new(mini_iso(
                "BOOT2 = cdrom0:\\SLES_512.58;1\r\nVER = 1.00\r\nVMODE = PAL\r\n",
            )))
            .unwrap(),
        );
        assert!(other.lines().any(|line| line == "boot SLES_512.58"));
        assert!(!other.lines().any(|line| line == "boot SLUS_205.79"));
        assert_ne!(report, other);

        let mut broken = mini_iso(CNF);
        broken[16 * SECTOR_SIZE + 1] = b'X';
        assert!(IsoImage::new(Cursor::new(broken)).is_err());
    }
}
