//! The Nightfire disc: build identity, the directory-tree manifest, and sectors no directory entry covers.
//! Spec: docs/formats/disc.md, docs/build-identity.md.
//!
//! Measured (WORKLOG 0001): the boot loader `SLUS_205.79` (byte-identical to `BASE.ELF`) loads `ACTION.ELF`
//! (Eurocom on-foot engine) or `DRIVING.ELF` (EA driving engine, LBA 1153); both are ordinary root-directory files.

use crate::bigf::Bigf;
use crate::buf::Buf;
use crate::iso9660::{IsoEntry, IsoImage, Result, SECTOR_SIZE};
use crate::sha1::{hex, Sha1};
use std::io::{Read, Seek};

pub const BOOT_ELF: &str = "/SLUS_205.79";
pub const BOOT_ELF_SHA1: &str = "d5a9bd3ee0e9f1faf519fbd27138a2cdf4e82efe";
pub const ACTION_ELF_SHA1: &str = "e7ffdcb38ccd309388046ab864ebde5e3414eaab";
pub const DRIVING_ELF_SHA1: &str = "d7b8a57f3b8e17e980a6d9228b2ad02ed8eebc5c";

/// A run of sectors no directory entry covers, as `(first_lba, end_lba)` (end exclusive).
pub fn unlisted_ranges<R: Read + Seek>(iso: &IsoImage<R>) -> Vec<(u32, u32)> {
    let mut spans: Vec<(u32, u32)> = iso.entries().iter()
        .map(|e| (e.lba, e.lba + (e.size as usize).div_ceil(SECTOR_SIZE).max(1) as u32)).collect();
    spans.sort();
    let mut out = Vec::new();
    let mut cur = 0u32;
    for (a, b) in spans {
        if a > cur { out.push((cur, a)); }
        cur = cur.max(b);
    }
    if iso.sector_count() > cur { out.push((cur, iso.sector_count())); }
    out
}

/// One manifest line per directory entry: `path \t lba \t size \t sha1` (directories: sha1 `-`). Numbers and hashes
/// only, so it can be committed (`golden/disc_files.tsv`).
pub fn manifest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let mut s = String::from("path\tlba\tsize\tsha1\n");
    let mut entries: Vec<_> = iso.entries().iter().collect();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    for e in entries {
        let h = if e.is_directory { "-".to_string() } else { hash_extent(iso, e.lba, e.size as u64)? };
        s.push_str(&format!("{}\t{}\t{}\t{}\n", e.path, e.lba, e.size, h));
    }
    Ok(s)
}

/// SHA-1 of `size` bytes from `lba`.
pub fn hash_extent<R: Read + Seek>(iso: &IsoImage<R>, lba: u32, size: u64) -> Result<String> {
    hash_extent_at(iso, lba as u64 * SECTOR_SIZE as u64, size)
}

/// SHA-1 of `size` bytes from logical byte `offset`, read in 16 MiB chunks.
pub fn hash_extent_at<R: Read + Seek>(iso: &IsoImage<R>, offset: u64, size: u64) -> Result<String> {
    let mut h = Sha1::new();
    let mut done = 0u64;
    const CHUNK: u64 = 16 << 20;
    while done < size {
        let n = CHUNK.min(size - done);
        h.update(&iso.read_bytes(offset + done, n)?);
        done += n;
    }
    Ok(hex(&h.finish()))
}

/// Reads the header and entry table of the BIGF archive stored as directory entry `e`.
pub fn read_bigf<R: Read + Seek>(iso: &IsoImage<R>, e: &IsoEntry) -> Result<Bigf> {
    let base = e.lba as u64 * SECTOR_SIZE as u64;
    let head = iso.read_bytes(base, 16.min(e.size as u64))?;
    if head.len() < 16 { return crate::iso9660::bad(format!("{}: too small for a BIGF header", e.path)); }
    let hs = u32::from_be_bytes(head[12..16].try_into().unwrap()) as u64;
    Ok(Bigf::parse(&iso.read_bytes(base, hs.min(e.size as u64))?, e.size as u64)?)
}

/// Every entry of every BIGF archive on the disc (found by magic): `archive#index \t name \t offset \t size \t sha1`.
/// Entry names are kept as identifiers (CLAUDE.md: identifiers allowed in goldens, content never).
pub fn bigf_manifest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let mut s = String::from("key\tname\toffset\tsize\tsha1\n");
    let mut files: Vec<_> = iso.entries().iter().filter(|e| !e.is_directory && e.size >= 16).collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for e in files {
        if iso.read_bytes(e.lba as u64 * SECTOR_SIZE as u64, 4)? != b"BIGF" { continue; }
        let g = read_bigf(iso, e)?;
        for (i, x) in g.entries.iter().enumerate() {
            let h = hash_extent_at(iso, e.lba as u64 * SECTOR_SIZE as u64 + x.offset as u64, x.size as u64)?;
            s.push_str(&format!("{}#{i}\t{}\t{}\t{}\t{h}\n", e.path, x.name, x.offset, x.size));
        }
    }
    Ok(s)
}

/// The `FileList` index read from the disc's ACTION.ELF, checked against FILES.BIN.
///
/// Replaces the game's boot-time disc-FS init (unported-misc-1, docs/systems/boot-fs-cache.md):
/// `FS_Init` 0x10bc48 retries `sceCdSearchFile("\FILES.BIN;1")` until it succeeds and its
/// `DVDfp.lsn` becomes the base of every psiFile* sector read — the job done here by
/// `iso.find` + the FileList lba math.
pub fn files_bin_entries<R: Read + Seek>(iso: &IsoImage<R>) -> Result<(Vec<crate::filelist::FileEntry>, &IsoEntry)> {
    let action = iso.find("/ACTION.ELF").ok_or_else(|| crate::buf::FormatError::Invalid("no ACTION.ELF".into()))?;
    let bin = iso.find("/FILES.BIN").ok_or_else(|| crate::buf::FormatError::Invalid("no FILES.BIN".into()))?;
    let entries = crate::filelist::from_action_elf(&iso.read_file(action)?)?;
    crate::filelist::validate(&entries, bin.size as u64)?;
    Ok((entries, bin))
}

/// `07000005` and `07000005.bin` are the same FILES.BIN name.
pub fn files_bin_name(name: &str) -> String {
    let t = name.trim();
    if t.len() >= 4 && t[t.len() - 4..].eq_ignore_ascii_case(".bin") {
        t.to_string()
    } else {
        format!("{t}.bin")
    }
}

/// One FILES.BIN entry, read by the `FileList` index in ACTION.ELF.
///
/// The index file is read whole (it is the ELF, a few megabytes). The archive
/// is read at its own offset and size. No other FILES.BIN entry is read.
pub struct FilesBinNamed {
    pub name: String,
    pub bytes: Vec<u8>,
    /// ACTION.ELF directory size. That file holds `FileList`.
    pub index_bytes: u64,
    pub entry_bytes: u64,
    /// FILES.BIN's directory size. This read does not load the archive.
    pub files_bin_bytes: u64,
}

pub fn read_files_bin_named<R: Read + Seek>(iso: &IsoImage<R>, name: &str) -> Result<FilesBinNamed> {
    let want = files_bin_name(name);
    let (entries, bin) = files_bin_entries(iso)?;
    let index_bytes = iso.find("/ACTION.ELF").map(|e| e.size as u64).unwrap_or(0);
    let files_bin_bytes = bin.size as u64;
    let bin_lba = bin.lba;
    let found = entries.iter().find(|e| e.name.eq_ignore_ascii_case(&want));
    let Some(fe) = found else { return crate::iso9660::bad(format!("no {want} in FILES.BIN")); };
    let (found_name, offset, entry_bytes) = (fe.name.clone(), fe.offset, fe.size as u64);
    let bytes = iso.read_bytes(bin_lba as u64 * SECTOR_SIZE as u64 + offset as u64, entry_bytes)?;
    Ok(FilesBinNamed { name: found_name, bytes, index_bytes, entry_bytes, files_bin_bytes })
}

/// `name \t offset \t size \t sha1` for every `FileList` entry (FILES.BIN contents hashed, never stored).
pub fn files_bin_manifest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let (entries, bin) = files_bin_entries(iso)?;
    let mut s = String::from("name\toffset\tsize\tsha1\n");
    for e in &entries {
        let h = hash_extent_at(iso, bin.lba as u64 * SECTOR_SIZE as u64 + e.offset as u64, e.size as u64)?;
        s.push_str(&format!("{}\t{}\t{}\t{h}\n", e.name, e.offset, e.size));
    }
    Ok(s)
}

/// Every entry of every level `.bin` in FILES.BIN: `archive \t index \t type \t name \t offset \t length \t sha1`.
/// Too large to commit (≈44k rows); `level_bin_digest` condenses it per archive.
pub fn level_bin_entries<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let (entries, bin) = files_bin_entries(iso)?;
    let mut s = String::from("archive\tindex\ttype\tname\toffset\tlength\tsha1\n");
    for f in entries.iter().filter(|f| f.name.to_ascii_lowercase().ends_with(".bin")) {
        let data = iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + f.offset as u64, f.size as u64)?;
        let lb = crate::levelbin::LevelBin::parse(&data)?;
        lb.validate(data.len())?;
        for (i, e) in lb.entries.iter().enumerate() {
            s.push_str(&format!("{}\t{i}\t{}\t{}\t{}\t{}\t{}\n", f.name, e.kind, e.name, e.offset, e.length,
                hex(&crate::sha1::sha1(lb.data(&data, e)))));
        }
    }
    Ok(s)
}

/// Per archive: `archive \t entries \t types (type:count,…) \t bytes \t sha1 of its rows in level_bin_entries`.
pub fn level_bin_digest(entries_tsv: &str) -> String {
    use std::collections::BTreeMap;
    let mut per: BTreeMap<&str, (u32, BTreeMap<u32, u32>, u64, Sha1)> = BTreeMap::new();
    for line in entries_tsv.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        let e = per.entry(c[0]).or_insert_with(|| (0, BTreeMap::new(), 0, Sha1::new()));
        e.0 += 1;
        *e.1.entry(c[2].parse().unwrap_or(u32::MAX)).or_default() += 1;
        e.2 += c[5].parse::<u64>().unwrap_or(0);
        e.3.update(line.as_bytes());
        e.3.update(b"\n");
    }
    let mut s = String::from("archive\tentries\ttypes\tbytes\trows_sha1\n");
    for (a, (n, types, bytes, h)) in per {
        let t: Vec<String> = types.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        s.push_str(&format!("{a}\t{n}\t{}\t{bytes}\t{}\n", t.join(","), hex(&h.finish())));
    }
    s
}

/// Calls `f(archive, entry index, entry, entry bytes)` for every map entry (level `.bin` types 0/1/2/11).
pub fn for_each_map<R: Read + Seek>(iso: &IsoImage<R>, mut f: impl FnMut(&str, usize, &crate::levelbin::BinEntry, &[u8]) -> Result<()>) -> Result<()> {
    let (entries, bin) = files_bin_entries(iso)?;
    for fe in entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".bin")) {
        let data = iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64)?;
        let lb = crate::levelbin::LevelBin::parse(&data)?;
        for (i, e) in lb.entries.iter().enumerate().filter(|(_, e)| matches!(e.kind, 0 | 1 | 2 | 11)) {
            f(&fe.name, i, e, lb.data(&data, e))?;
        }
    }
    Ok(())
}

/// Every map texture: `archive \t entry \t tex \t flags \t w \t h \t frames \t rate \t hashcode \t sha1(indices)
/// \t sha1(palette, linear order, PS2 alpha)`; textures the header over-states are listed with `short` hashes.
pub fn texture_entries<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let mut s = String::from("archive\tentry\ttex\tflags\tw\th\tframes\trate\thashcode\tindices_sha1\tpalette_sha1\n");
    for_each_map(iso, |archive, i, _e, map| {
        let mf = crate::map::MapFile::parse(map)?;
        let (texs, bad) = crate::texture::textures(map, &mf)?;
        let mut t = texs.iter();
        let n = texs.len() + bad.len();
        for k in 0..n {
            if let Some((_, msg)) = bad.iter().find(|(j, _)| *j == k) {
                s.push_str(&format!("{archive}\t{i}\t{k}\t-\t-\t-\t-\t-\t-\tshort\t{msg}\n"));
                continue;
            }
            let x = t.next().unwrap();
            let pal: Vec<u8> = x.palette.iter().flatten().copied().collect();
            s.push_str(&format!("{archive}\t{i}\t{k}\t{:#04x}\t{}\t{}\t{}\t{}\t{:08x}\t{}\t{}\n", x.flags, x.width, x.height,
                x.frames, x.rate, x.hashcode, hex(&crate::sha1::sha1(&x.indices)), hex(&crate::sha1::sha1(&pal))));
        }
        Ok(())
    })?;
    Ok(s)
}

/// Per archive digest of `texture_entries`: `archive \t textures \t 8bpp \t short \t rows_sha1`.
pub fn texture_digest(entries_tsv: &str) -> String {
    use std::collections::BTreeMap;
    let mut per: BTreeMap<&str, (u32, u32, u32, Sha1)> = BTreeMap::new();
    for line in entries_tsv.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        let e = per.entry(c[0]).or_insert_with(|| (0, 0, 0, Sha1::new()));
        e.0 += 1;
        if c[3] != "-" && u8::from_str_radix(c[3].trim_start_matches("0x"), 16).is_ok_and(|f| f & 1 != 0) { e.1 += 1; }
        if c[9] == "short" { e.2 += 1; }
        e.3.update(line.as_bytes());
        e.3.update(b"\n");
    }
    let mut s = String::from("archive\ttextures\teight_bpp\tshort\trows_sha1\n");
    for (a, (n, e8, short, h)) in per { s.push_str(&format!("{a}\t{n}\t{e8}\t{short}\t{}\n", hex(&h.finish()))); }
    s
}

/// Calls `f(archive, entry, object index, entity hashcode, entity name, decoded object)` for every PS2_GFX block,
/// pairing it with the entity-params block (0x04) that *follows* it in parse order: `parsemap_block_PS2_GFX` stores
/// the gfx in the current cel, then `parsemap_block_entity_params` builds it (`psiCreateEntityGfx`) and advances to
/// the next cel (WORKLOG 0009). Every PS2_GFX must be followed by exactly one 0x04 before the next PS2_GFX.
pub fn for_each_gfx<R: Read + Seek>(iso: &IsoImage<R>,
    mut f: impl FnMut(&str, usize, usize, u32, &str, &crate::ps2gfx::GfxObject) -> Result<()>) -> Result<()> {
    use crate::map::{id, MapFile};
    for_each_map(iso, |archive, entry, _e, map| {
        let mf = MapFile::parse(map)?;
        let mut pending: Option<crate::ps2gfx::GfxObject> = None;
        let mut n = 0usize;
        for blk in &mf.blocks {
            match blk.id {
                id::PS2_GFX => {
                    if pending.is_some() { return crate::iso9660::bad(format!("{archive} entry {entry}: two PS2_GFX blocks without entity params")); }
                    let raw = &map[blk.offset as usize..][..blk.size as usize];
                    pending = Some(crate::ps2gfx::GfxObject::parse(raw)
                        .map_err(|e| crate::buf::FormatError::Invalid(format!("{archive} entry {entry} object {n}: {e}")))?);
                }
                id::ENTITY_PARAMS => {
                    let Some(obj) = pending.take() else { return crate::iso9660::bad(format!("{archive} entry {entry}: entity params without PS2_GFX")) };
                    let p = Buf(blk.payload(map));
                    let hash = p.u32(0)?;
                    let tail = p.tail(0x30, "entity name")?.bytes();
                    let name = String::from_utf8_lossy(&tail[..tail.iter().position(|&c| c == 0).unwrap_or(tail.len())]).into_owned();
                    f(archive, entry, n, hash, &name, &obj)?;
                    n += 1;
                }
                _ => {}
            }
        }
        if pending.is_some() { return crate::iso9660::bad(format!("{archive} entry {entry}: PS2_GFX at the end without entity params")); }
        Ok(())
    })
}

/// One row per PS2_GFX object: counts, the box vertex-count check, and a SHA-1 over the decoded geometry
/// (per batch: texture, prim, nloop; per vertex: position/uv f32 bits, rgba, normal, w).
pub fn geometry_entries<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let mut s = String::from("archive\tentry\tobject\thashcode\tname\tskinned\tboxes\tleaves\tbatches\tvertices\ttriangles\tkicks\tsetup_kicks\tbox_count_sum\tgeometry_sha1\n");
    for_each_gfx(iso, |archive, entry, n, hash, name, obj| {
        let mut h = Sha1::new();
        let (mut batches, mut verts, mut tris, mut kicks, mut setup, mut box_vsum) = (0, 0, 0, 0, 0, 0u64);
        for leaf in &obj.leaves {
            setup += leaf.setup_kicks;
            for b in &leaf.batches {
                batches += 1;
                verts += b.verts.len();
                tris += b.triangles().len();
                kicks += b.verts.iter().filter(|v| v.w == 0).count();
                h.update(&b.texture.unwrap_or(u32::MAX).to_le_bytes());
                h.update(&b.prim.to_le_bytes());
                h.update(&b.nloop.to_le_bytes());
                for v in &b.verts {
                    for x in v.pos.iter().chain(&v.uv) { h.update(&x.to_bits().to_le_bytes()); }
                    h.update(&v.rgba);
                    h.update(&v.normal.map(|c| c as u8));
                    h.update(&v.w.to_le_bytes());
                }
            }
            box_vsum += obj.boxes[leaf.box_index].vertex_count as u64;
        }
        let leaves = obj.boxes.iter().filter(|b| b.packet != 0).count();
        s.push_str(&format!("{archive}\t{entry}\t{n}\t{hash:08x}\t{name}\t{}\t{}\t{leaves}\t{batches}\t{verts}\t{tris}\t{kicks}\t{setup}\t{box_vsum}\t{}\n",
            obj.is_skinned() as u8, obj.boxes.len(), hex(&h.finish())));
        Ok(())
    })?;
    Ok(s)
}

/// Per archive: `archive \t objects \t skinned \t vertices \t triangles \t rows_sha1`.
pub fn geometry_digest(entries_tsv: &str) -> String {
    use std::collections::BTreeMap;
    let mut per: BTreeMap<&str, (u32, u32, u64, u64, Sha1)> = BTreeMap::new();
    for line in entries_tsv.lines().skip(1) {
        let c: Vec<&str> = line.split('\t').collect();
        let e = per.entry(c[0]).or_insert_with(|| (0, 0, 0, 0, Sha1::new()));
        e.0 += 1;
        e.1 += c[5].parse::<u32>().unwrap_or(0);
        e.2 += c[9].parse::<u64>().unwrap_or(0);
        e.3 += c[10].parse::<u64>().unwrap_or(0);
        e.4.update(line.as_bytes());
        e.4.update(b"\n");
    }
    let mut s = String::from("archive\tobjects\tskinned\tvertices\ttriangles\trows_sha1\n");
    for (a, (n, sk, v, t, h)) in per { s.push_str(&format!("{a}\t{n}\t{sk}\t{v}\t{t}\t{}\n", hex(&h.finish()))); }
    s
}

/// Per level archive with a main map: `archive \t maps \t main map \t placements \t cels \t resolved \t unresolved \t
/// triangles (all placements)`.
pub fn level_summary<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let (entries, bin) = files_bin_entries(iso)?;
    let mut s = String::from("archive\tmaps\tmain_map\tplacements\tcels\tresolved\tunresolved\ttriangles\n");
    for fe in entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".bin")) {
        let data = iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64)?;
        let level = crate::level::Level::parse(&data)?;
        let Some(m) = level.main_map() else { continue };
        let (inst, missing) = level.instances(false);
        let tris: usize = inst.iter().map(|i| level.maps[i.map].objects[i.object].gfx.leaves.iter()
            .flat_map(|l| &l.batches).map(|b| b.triangles().len()).sum::<usize>()).sum();
        let pl = &level.maps[m].placements;
        s.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{missing}\t{tris}\n", fe.name, level.maps.len(), level.maps[m].name,
            pl.len(), pl.iter().filter(|p| p.creates_cel()).count(), inst.len()));
    }
    Ok(s)
}

/// Per archive with animation sequences: `archive \t sequences \t frames \t channels \t rows_sha1` over
/// (hash, frames, skeleton, channel count, every segment's end and coefficient bits) of each sequence, parsed with
/// `anim::Sequence::parse` (which itself requires exact channel byte lengths and segment sums).
pub fn sequence_digest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let (entries, bin) = files_bin_entries(iso)?;
    let mut s = String::from("archive\tsequences\tframes\tchannels\trows_sha1\n");
    for fe in entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".bin")) {
        let data = iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64)?;
        let lb = crate::levelbin::LevelBin::parse(&data)?;
        let (mut n, mut frames, mut chans) = (0u64, 0u64, 0u64);
        let mut h = Sha1::new();
        for e in lb.entries.iter().filter(|e| e.kind == 4 && e.length >= 0x40) {
            let q = crate::anim::Sequence::parse(lb.data(&data, e))
                .map_err(|err| crate::buf::FormatError::Invalid(format!("{} {}: {err}", fe.name, e.name)))?;
            n += 1;
            frames += q.frames as u64;
            chans += q.channels.len() as u64;
            h.update(&q.hashcode.to_le_bytes());
            h.update(&q.frames.to_le_bytes());
            h.update(&[q.skeleton]);
            for ch in &q.channels {
                h.update(&(ch.len() as u32).to_le_bytes());
                for seg in ch { h.update(&seg.end.to_le_bytes()); for c in seg.c { h.update(&c.to_bits().to_le_bytes()); } }
            }
        }
        if n > 0 { s.push_str(&format!("{}\t{n}\t{frames}\t{chans}\t{}\n", fe.name, hex(&h.finish()))); }
    }
    Ok(s)
}

/// A level's animation sequences by hashcode, from its animation archive (`070000NN` → `07F000NN`).
pub fn level_sequences<R: Read + Seek>(iso: &IsoImage<R>, level: &str) -> Result<std::collections::HashMap<u32, crate::anim::Sequence>> {
    let (entries, bin) = files_bin_entries(iso)?;
    let name = format!("{}F{}", &level[..2], &level[3..]);
    let Some(fe) = entries.iter().find(|e| e.name.eq_ignore_ascii_case(&name)) else { return Ok(Default::default()) };
    let data = iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64)?;
    let lb = crate::levelbin::LevelBin::parse(&data)?;
    Ok(lb.entries.iter().filter(|e| e.kind == 4 && e.length >= 0x40)
        .filter_map(|e| crate::anim::Sequence::parse(lb.data(&data, e)).ok()).map(|s| (s.hashcode, s)).collect())
}

/// Per archive with animation scripts (type 5): scripts, looping, commands, opcode-0 sequences, how many of those are
/// in the matching animation archive (`07F…` for `070…`), and a SHA-1 over every parsed script.
pub fn script_digest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    use std::collections::{BTreeMap, HashSet};
    let (entries, bin) = files_bin_entries(iso)?;
    let mut archives: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for fe in entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".bin")) {
        archives.insert(fe.name.clone(), iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64)?);
    }
    let mut s = String::from("archive\tscripts\tlooping\tcommands\tsequences\tin_anim_archive\trows_sha1\n");
    for (name, data) in &archives {
        let lb = crate::levelbin::LevelBin::parse(data)?;
        let anim_name = format!("{}F{}", &name[..2], &name[3..]);
        let anim_seqs: HashSet<u32> = match archives.iter().find(|(k, _)| k.eq_ignore_ascii_case(&anim_name)) {
            Some((_, a)) => { let al = crate::levelbin::LevelBin::parse(a)?; al.entries.iter().filter(|e| e.kind == 4).filter_map(|e| u32::from_str_radix(&e.name, 16).ok()).collect() }
            None => HashSet::new(),
        };
        let (mut n, mut looping, mut cmds, mut seqs, mut found) = (0u64, 0u64, 0u64, 0u64, 0u64);
        let mut h = Sha1::new();
        for e in lb.entries.iter().filter(|e| e.kind == 5) {
            let sc = crate::anim::Script::parse(lb.data(data, e))
                .map_err(|err| crate::buf::FormatError::Invalid(format!("{name} {}: {err}", e.name)))?;
            n += 1;
            looping += sc.looping as u64;
            cmds += sc.commands.len() as u64;
            h.update(&sc.hashcode.to_le_bytes());
            h.update(&sc.length.to_le_bytes());
            h.update(&[sc.looping as u8]);
            for c in &sc.commands { h.update(&[c.op, c.args.len() as u8]); for a in &c.args { h.update(&a.to_le_bytes()); } }
            for (_, _, q) in sc.sequences() { seqs += 1; found += anim_seqs.contains(&q) as u64; }
        }
        if n > 0 { s.push_str(&format!("{name}\t{n}\t{looping}\t{cmds}\t{seqs}\t{found}\t{}\n", hex(&h.finish()))); }
    }
    Ok(s)
}

/// Every AI path block (map block 0x05) on the disc, one row per record: `archive:map entry:index`, kind,
/// node and link count, extra-area length, links whose ends are out of range, name, SHA-1 over (kind, parameters,
/// extra, node positions and raw words, links). Parsing must consume each block exactly (`AiNetwork::parse`).
pub fn ai_path_digest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    let (entries, bin) = files_bin_entries(iso)?;
    let mut s = String::from("record\tkind\tnodes\tlinks\textra\tbad_links\tname\tsha1\n");
    let mut names: Vec<&crate::filelist::FileEntry> = entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".bin")).collect();
    names.sort_by(|a, b| a.name.cmp(&b.name));
    for fe in names {
        let data = iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64)?;
        let Ok(lb) = crate::levelbin::LevelBin::parse(&data) else { continue };
        for e in lb.entries.iter().filter(|e| matches!(e.kind, 0 | 1 | 2 | 11)) {
            let raw = lb.data(&data, e);
            let Ok(map) = crate::map::MapFile::parse(raw) else { continue };
            for blk in map.all(0x05) {
                let net = crate::aipath::AiNetwork::parse(blk.payload(raw))
                    .map_err(|err| crate::buf::FormatError::Invalid(format!("{} {}: {err}", fe.name, e.name)))?;
                for (k, p) in net.paths.iter().enumerate() {
                    let mut h = Sha1::new();
                    h.update(&p.kind.to_le_bytes());
                    for v in p.params { h.update(&v.to_le_bytes()); }
                    h.update(&p.extra);
                    for n in &p.nodes {
                        for v in n.pos { h.update(&v.to_le_bytes()); }
                        for v in &n.raw { h.update(&v.to_le_bytes()); }
                    }
                    for l in &p.links { h.update(&l.a.to_le_bytes()); h.update(&l.b.to_le_bytes()); }
                    let bad = p.links.iter().filter(|l| l.a as usize >= p.nodes.len() || l.b as usize >= p.nodes.len()).count();
                    s.push_str(&format!("{}:{}:{k}\t{}\t{}\t{}\t{}\t{bad}\t{}\t{}\n", fe.name, e.name, p.kind, p.nodes.len(), p.links.len(), p.extra.len(),
                        p.name.replace(['\t', '\n'], " ").trim(), hex(&h.finish())));
                }
            }
        }
    }
    Ok(s)
}

/// Per level: drone placements (object type 0x0F in the main map), how many get a start script from
/// `drone::start_danim` (or placement parameter 1) that exists in the level, and how many of those scripts' first
/// sequence exists in the animation archive; SHA-1 over (skin, script, sequence) in placement order.
pub fn drone_start_digest<R: Read + Seek>(iso: &IsoImage<R>) -> Result<String> {
    use std::collections::{HashMap, HashSet};
    let elf = iso.read_file(iso.find("/ACTION.ELF").ok_or_else(|| crate::buf::FormatError::Invalid("no /ACTION.ELF".into()))?)?;
    let tables = crate::drone::DroneAnimData::from_action_elf(&elf)?;
    let (entries, bin) = files_bin_entries(iso)?;
    let read = |fe: &crate::filelist::FileEntry| iso.read_bytes(bin.lba as u64 * SECTOR_SIZE as u64 + fe.offset as u64, fe.size as u64);
    let mut s = String::from("level\tdrones\twith_script\twith_sequence\tat_start\tspawners\trows_sha1\n");
    for fe in entries.iter().filter(|e| e.name.len() == 12 && e.name.starts_with("070") && e.name.to_ascii_lowercase().ends_with(".bin")) {
        let data = read(fe)?;
        let level = crate::level::Level::parse(&data)?;
        let Some(m) = level.main_map() else { continue };
        let lb = crate::levelbin::LevelBin::parse(&data)?;
        let scripts: HashMap<u32, crate::anim::Script> = lb.entries.iter().filter(|e| e.kind == 5)
            .filter_map(|e| crate::anim::Script::parse(lb.data(&data, e)).ok()).map(|x| (x.hashcode, x)).collect();
        let anim_name = format!("{}F{}", &fe.name[..2], &fe.name[3..]);
        let anim_seqs: HashSet<u32> = match entries.iter().find(|e| e.name.eq_ignore_ascii_case(&anim_name)) {
            Some(a) => { let ad = read(a)?; let al = crate::levelbin::LevelBin::parse(&ad)?; al.entries.iter().filter(|e| e.kind == 4).filter_map(|e| u32::from_str_radix(&e.name, 16).ok()).collect() }
            None => HashSet::new(),
        };
        let level_id = u32::from_str_radix(&fe.name[..8], 16).unwrap_or(0);
        let (mut n, mut with_script, mut with_seq) = (0u64, 0u64, 0u64);
        let mut h = Sha1::new();
        let list: Vec<(u32, Vec<(u32, u32)>)> = level.maps[m].placements.iter().map(|p| (p.flags & 0xff, p.params.clone())).collect();
        let at_start = crate::drone::spawn_roles(&list).iter().filter(|r| !matches!(r, crate::drone::SpawnRole::Reinforcement { .. })).count();
        let spawners = list.iter().filter(|(t, _)| *t == 0xf1).count();
        for p in level.maps[m].placements.iter().filter(|p| p.flags & 0xff == 0x0f) {
            let param = |k: u32| p.params.iter().find(|(i, _)| *i == k).map(|&(_, v)| v).unwrap_or(0);
            n += 1;
            let hash = crate::drone::start_script(&tables, param, level_id).script();
            let sc = hash.and_then(|x| scripts.get(&x));
            let q = sc.and_then(|x| x.sequences().next()).map(|x| x.2);
            with_script += sc.is_some() as u64;
            with_seq += q.is_some_and(|q| anim_seqs.contains(&q)) as u64;
            for v in [param(0), hash.unwrap_or(0), q.unwrap_or(0)] { h.update(&v.to_le_bytes()); }
        }
        if n > 0 { s.push_str(&format!("{}\t{n}\t{with_script}\t{with_seq}\t{at_start}\t{spawners}\t{}\n", fe.name, hex(&h.finish()))); }
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iso9660::tests::mini_iso;
    use std::io::Cursor;

    #[test]
    fn unlisted_ranges_are_the_gaps_between_entries() {
        // mini_iso: PVD at 16, root directory at 20 (the root is not itself an entry), entries at 21..=25 (the
        // 3000-byte ELF spans 23..=24). The system area, the PVD and the root's own sector are unlisted.
        let (img, _) = mini_iso(40);
        let iso = IsoImage::new(Cursor::new(img)).unwrap();
        assert_eq!(unlisted_ranges(&iso), [(0, 21), (26, 40)]);
    }

    #[test]
    fn manifest_lists_every_entry_with_hashes() {
        let (img, elf) = mini_iso(32);
        let iso = IsoImage::new(Cursor::new(img)).unwrap();
        let m = manifest(&iso).unwrap();
        let lines: Vec<&str> = m.lines().collect();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[1], "/DATA\t21\t2048\t-");
        assert_eq!(lines[3], format!("/SCUS_971.99\t23\t3000\t{}", hex(&crate::sha1::sha1(&elf))));
    }

    fn w16(d: &mut [u8], o: usize, v: u16) { d[o..o + 2].copy_from_slice(&v.to_le_bytes()); }
    fn w32(d: &mut [u8], o: usize, v: u32) { d[o..o + 4].copy_from_slice(&v.to_le_bytes()); }

    /// A MIPS ELF whose `FileList` symbol is `table`. No other payload.
    fn filelist_elf(table: &[u8]) -> Vec<u8> {
        let table_off = 0x80usize;
        let sym_off = table_off + table.len();
        let str_off = sym_off + 32;
        let strtab = b"\0FileList\0";
        let shstr_off = str_off + strtab.len();
        let shstr = b"\0.data\0.symtab\0.strtab\0.shstrtab\0";
        let shoff = shstr_off + shstr.len();
        let mut d = vec![0u8; shoff + 5 * 40];
        d[..4].copy_from_slice(b"\x7fELF");
        d[4] = 1; d[5] = 1; d[6] = 1;
        w16(&mut d, 16, 2); w16(&mut d, 18, 8);
        w32(&mut d, 24, 0x100000); w32(&mut d, 28, 52); w32(&mut d, 32, shoff as u32);
        w16(&mut d, 42, 32); w16(&mut d, 44, 1); w16(&mut d, 46, 40); w16(&mut d, 48, 5); w16(&mut d, 50, 4);
        for (i, v) in [1u32, table_off as u32, 0x100000, 0x100000, table.len() as u32, table.len() as u32, 6, 4].iter().enumerate() {
            w32(&mut d, 52 + i * 4, *v);
        }
        d[table_off..table_off + table.len()].copy_from_slice(table);
        w32(&mut d, sym_off + 16, 1);
        w32(&mut d, sym_off + 20, 0x100000);
        w32(&mut d, sym_off + 24, table.len() as u32);
        d[sym_off + 28] = 0x11;
        w16(&mut d, sym_off + 30, 1);
        d[str_off..str_off + strtab.len()].copy_from_slice(strtab);
        d[shstr_off..shstr_off + shstr.len()].copy_from_slice(shstr);
        let sh = |d: &mut [u8], i: usize, f: [u32; 10]| {
            for (k, v) in f.iter().enumerate() {
                let o = shoff + i * 40 + k * 4;
                d[o..o + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        sh(&mut d, 1, [1, 1, 3, 0x100000, table_off as u32, table.len() as u32, 0, 0, 4, 0]);
        sh(&mut d, 2, [7, 2, 0, 0, sym_off as u32, 32, 3, 1, 4, 16]);
        sh(&mut d, 3, [15, 3, 0, 0, str_off as u32, strtab.len() as u32, 0, 0, 1, 0]);
        sh(&mut d, 4, [23, 3, 0, 0, shstr_off as u32, shstr.len() as u32, 0, 0, 1, 0]);
        d
    }

    fn list_entry(name: &str, offset: u32, size: u32) -> Vec<u8> {
        let mut e = vec![0u8; 32];
        e[..name.len()].copy_from_slice(name.as_bytes());
        e[16..20].copy_from_slice(&offset.to_le_bytes());
        e[20..24].copy_from_slice(&size.to_le_bytes());
        e
    }

    fn both_endian32(b: &mut [u8], o: usize, v: u32) {
        b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        b[o + 4..o + 8].copy_from_slice(&v.to_be_bytes());
    }

    fn dir_record(lba: u32, size: u32, dir: bool, name: &[u8]) -> Vec<u8> {
        let len = (33 + name.len() + 1) & !1;
        let mut r = vec![0u8; len];
        r[0] = len as u8;
        both_endian32(&mut r, 2, lba);
        both_endian32(&mut r, 10, size);
        r[25] = if dir { 2 } else { 0 };
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name);
        r
    }

    /// Reader that records every byte range `read` actually pulled.
    struct Trace { inner: Cursor<Vec<u8>>, hits: Vec<(u64, u64)> }
    impl std::io::Read for Trace {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let at = self.inner.position();
            let n = self.inner.read(buf)?;
            if n > 0 { self.hits.push((at, at + n as u64)); }
            Ok(n)
        }
    }
    impl std::io::Seek for Trace {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> { self.inner.seek(pos) }
    }
    fn overlaps(hits: &[(u64, u64)], start: u64, end: u64) -> bool {
        hits.iter().any(|&(a, b)| a < end && b > start)
    }

    #[test]
    fn read_one_files_bin_entry_leaves_the_rest() {
        let table = [list_entry("07000005.bin", 0, 16), list_entry("HUGE.BIN", 2048, 8192)].concat();
        let elf = filelist_elf(&table);
        let mut files = vec![0u8; 10240];
        files[..16].copy_from_slice(b"LEVEL-BYTES!!!!!");
        files[2048..].fill(0xEE);
        let elf_lba = 30u64;
        let bin_lba = 40u64;
        let total = 48usize;
        let mut img = vec![0u8; total * SECTOR_SIZE];
        let pvd = &mut img[16 * SECTOR_SIZE..17 * SECTOR_SIZE];
        pvd[0] = 1;
        pvd[1..6].copy_from_slice(b"CD001");
        pvd[6] = 1;
        both_endian32(pvd, 80, total as u32);
        pvd[128..130].copy_from_slice(&(SECTOR_SIZE as u16).to_le_bytes());
        let root = dir_record(20, SECTOR_SIZE as u32, true, &[0]);
        pvd[156..156 + root.len()].copy_from_slice(&root);
        let mut root_dir = Vec::new();
        root_dir.extend(dir_record(20, SECTOR_SIZE as u32, true, &[0]));
        root_dir.extend(dir_record(20, SECTOR_SIZE as u32, true, &[1]));
        root_dir.extend(dir_record(elf_lba as u32, elf.len() as u32, false, b"ACTION.ELF;1"));
        root_dir.extend(dir_record(bin_lba as u32, files.len() as u32, false, b"FILES.BIN;1"));
        img[20 * SECTOR_SIZE..20 * SECTOR_SIZE + root_dir.len()].copy_from_slice(&root_dir);
        img[elf_lba as usize * SECTOR_SIZE..elf_lba as usize * SECTOR_SIZE + elf.len()].copy_from_slice(&elf);
        img[bin_lba as usize * SECTOR_SIZE..bin_lba as usize * SECTOR_SIZE + files.len()].copy_from_slice(&files);

        let huge_at = bin_lba * SECTOR_SIZE as u64 + 2048;
        let mut trace = Trace { inner: Cursor::new(img), hits: Vec::new() };
        {
            let iso = IsoImage::new(&mut trace).unwrap();
            let got = read_files_bin_named(&iso, "07000005").unwrap();
            assert_eq!(got.name, "07000005.bin");
            assert_eq!(got.bytes, b"LEVEL-BYTES!!!!!");
            assert_eq!(got.entry_bytes, 16);
            assert_eq!(got.files_bin_bytes, 10240);
            assert_eq!(got.index_bytes, elf.len() as u64);
            assert!(got.entry_bytes < got.files_bin_bytes);
            // Sister: the entry is not the whole archive, and a missing name is not this entry.
            assert_ne!(got.entry_bytes, got.files_bin_bytes);
            assert!(read_files_bin_named(&iso, "nope").is_err());
        }
        assert!(!overlaps(&trace.hits, huge_at, huge_at + 8192), "HUGE.BIN was read");
        {
            let iso = IsoImage::new(&mut trace).unwrap();
            let huge = read_files_bin_named(&iso, "HUGE.BIN").unwrap();
            assert_eq!(huge.entry_bytes, 8192);
            assert!(huge.bytes.iter().all(|&b| b == 0xEE));
        }
        // Sister: the same tracer does see a range when that entry is the one requested.
        assert!(overlaps(&trace.hits, huge_at, huge_at + 8192));
    }
}
