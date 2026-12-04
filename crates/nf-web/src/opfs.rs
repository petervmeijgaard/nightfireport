//! `Read + Seek` over a worker `FileSystemSyncAccessHandle`.
//!
//! The handle is the browser's synchronous random-access file. `IsoImage::new`
//! is the same ISO 9660 reader a native `IsoImage::open` uses; only the byte
//! source changes, and only on `wasm32`.

use crate::disc::disc_report;
use nf_formats::iso9660::IsoImage;
use std::io::{self, Read, Seek, SeekFrom};
use wasm_bindgen::prelude::*;
use web_sys::{FileSystemReadWriteOptions, FileSystemSyncAccessHandle};

/// One open OPFS file. The position is ours; every read passes `{ at }`.
pub struct OpfsFile {
    handle: FileSystemSyncAccessHandle,
    pos: u64,
    len: u64,
}

fn io_other(err: JsValue) -> io::Error {
    let text = err.as_string().unwrap_or_else(|| format!("{err:?}"));
    io::Error::other(text)
}

impl OpfsFile {
    pub fn open(handle: FileSystemSyncAccessHandle) -> io::Result<Self> {
        let len = handle.get_size().map_err(io_other)?;
        Ok(Self {
            handle,
            pos: 0,
            len: length_of(len)?,
        })
    }

    fn read_at(&self, buf: &mut [u8], at: u64) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // `{ at }` is the file offset. wasm-bindgen copies `buf` out and back, so
        // the browser writes the slice it was given. A Promise return is an error:
        // this `Read` impl cannot wait.
        let opts = FileSystemReadWriteOptions::new();
        opts.set_at(at as f64);
        let read = self
            .handle
            .read_with_u8_array_and_options(buf, &opts)
            .map_err(io_other)?;
        byte_count(read, buf.len())
    }
}

/// JS file sizes are floats. A length above 2^53 − 1 is not an exact integer.
fn length_of(len: f64) -> io::Result<u64> {
    if !len.is_finite() || len < 0.0 || len > 9_007_199_254_740_991.0 {
        return Err(io::Error::other("OPFS file size is not a byte length"));
    }
    Ok(len as u64)
}

fn byte_count(read: f64, cap: usize) -> io::Result<usize> {
    if !read.is_finite() || read < 0.0 {
        return Err(io::Error::other(
            "OPFS read did not return a byte count (a Promise means this browser is too old)",
        ));
    }
    let read = read as usize;
    if read > cap {
        return Err(io::Error::other(
            "OPFS read returned more bytes than requested",
        ));
    }
    Ok(read)
}

impl Drop for OpfsFile {
    fn drop(&mut self) {
        // One sync handle locks the file. Closing here lets Replace take it.
        let _ = self.handle.close();
    }
}

impl Read for OpfsFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.len {
            return Ok(0);
        }
        let want = buf.len().min((self.len - self.pos) as usize);
        let read = self.read_at(&mut buf[..want], self.pos)?;
        self.pos += read as u64;
        Ok(read)
    }
}

impl Seek for OpfsFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(offset) => {
                i64::try_from(offset).map_err(|_| io::Error::other("seek offset does not fit"))?
            }
            SeekFrom::End(offset) => self.len as i64 + offset,
            SeekFrom::Current(offset) => self.pos as i64 + offset,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start of disc",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

/// Open the image on `handle` and return the root listing plus `/SYSTEM.CNF`.
/// The caller closes the handle. This does not.
#[wasm_bindgen]
pub fn inspect_iso(handle: FileSystemSyncAccessHandle) -> Result<String, JsValue> {
    console_error_panic_hook::set_once();
    let file = OpfsFile::open(handle).map_err(|err| JsValue::from_str(&err.to_string()))?;
    let iso = IsoImage::new(file).map_err(|err| JsValue::from_str(&err.to_string()))?;
    Ok(disc_report(&iso))
}
