//! Browser entry for NightfirePort. It clears a canvas and, on wasm, reads a disc
//! image the page has stored in origin-private file storage.
//!
//! The host build of this crate is the clear color, the readback unpack (`unpad_rows`),
//! and the disc listing (`disc_report`). The wgpu loop (`gpu`) and the OPFS reader
//! (`opfs`) are compiled only for `wasm32-unknown-unknown`. How to build and serve
//! it, and what is still native-only, is `docs/web-port.md`.

mod disc;
mod fly;

#[cfg(target_arch = "wasm32")]
mod opfs;

/// The clear color as unorm bytes. Every frame paints this, on the swapchain and
/// on the readback texture.
pub const CLEAR_BYTES: [u8; 4] = [32, 64, 96, 255];

/// The same color as wgpu's 0..1 clear channels.
pub fn clear_channels() -> (f64, f64, f64, f64) {
    (
        CLEAR_BYTES[0] as f64 / 255.0,
        CLEAR_BYTES[1] as f64 / 255.0,
        CLEAR_BYTES[2] as f64 / 255.0,
        CLEAR_BYTES[3] as f64 / 255.0,
    )
}

/// Bytes per row wgpu accepts for a copy (`COPY_BYTES_PER_ROW_ALIGNMENT` is 256).
pub fn row_stride(width: u32) -> usize {
    (width as usize * 4).next_multiple_of(256)
}

/// Drop the per-row padding a texture copy inserts, leaving tightly packed RGBA.
pub fn unpad_rows(padded: &[u8], width: u32, height: u32, stride: usize) -> Vec<u8> {
    let row = width as usize * 4;
    let mut out = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        let start = y * stride;
        out.extend_from_slice(&padded[start..start + row]);
    }
    out
}

#[cfg(target_arch = "wasm32")]
mod gpu;
#[cfg(target_arch = "wasm32")]
mod session;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_bytes_round_trip_and_a_wrong_byte_does_not() {
        let (r, g, b, a) = clear_channels();
        assert_eq!((r * 255.0).round() as u8, CLEAR_BYTES[0]);
        assert_eq!((g * 255.0).round() as u8, CLEAR_BYTES[1]);
        assert_eq!((b * 255.0).round() as u8, CLEAR_BYTES[2]);
        assert_eq!((a * 255.0).round() as u8, CLEAR_BYTES[3]);
        // Sister: black would not be this clear. Guards a test that compares a byte to itself.
        assert_ne!((r * 255.0).round() as u8, 0);
    }

    #[test]
    fn unpad_rows_drops_the_alignment_gap() {
        let width = 2u32;
        let stride = row_stride(width);
        assert!(stride > width as usize * 4);
        let mut padded = vec![0u8; stride * 2];
        padded[..8].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        padded[stride..stride + 8].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        let out = unpad_rows(&padded, width, 2, stride);
        assert_eq!(
            out,
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
        );
        // Sister: forgetting to strip the gap would keep the padded length.
        assert_ne!(out.len(), padded.len());
    }
}
