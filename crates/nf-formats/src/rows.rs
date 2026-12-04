//! Row stride for a GPU texture upload.
//!
//! WebGPU's `writeTexture` requires `bytesPerRow` to be a multiple of 256. A
//! tightly packed RGBA row (4 × width) is not, for any width that is not a
//! multiple of 64. The texels themselves do not change.

/// Copy `height` rows of `bytes_per_row` into a buffer whose stride is a
/// multiple of 256. Short input is padded with zeroes; a row that is already
/// aligned is copied unchanged.
pub fn pad_rows_256(data: &[u8], bytes_per_row: u32, height: u32) -> (Vec<u8>, u32) {
    let stride = bytes_per_row.next_multiple_of(256);
    if bytes_per_row == 0 || height == 0 {
        return (Vec::new(), stride);
    }
    let src = bytes_per_row as usize;
    let rows = height as usize;
    let mut out = vec![0u8; stride as usize * rows];
    let have = data.len() / src;
    for y in 0..rows.min(have) {
        let from = y * src;
        let to = y * stride as usize;
        out[to..to + src].copy_from_slice(&data[from..from + src]);
    }
    (out, stride)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_rows_grow_to_256_and_aligned_rows_do_not() {
        let tight = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let (padded, stride) = pad_rows_256(&tight, 4, 2);
        assert_eq!(stride, 256);
        assert_eq!(padded.len(), 512);
        assert_eq!(&padded[..4], &[1, 2, 3, 4]);
        assert_eq!(&padded[256..260], &[5, 6, 7, 8]);
        assert!(padded[4..256].iter().all(|&b| b == 0));
        // Sister: forgetting the pad would keep the tightly packed length.
        assert_ne!(padded.len(), tight.len());

        let aligned = vec![9u8; 256];
        let (same, stride) = pad_rows_256(&aligned, 256, 1);
        assert_eq!(stride, 256);
        assert_eq!(same, aligned);
        // Sister: this row was not the short one.
        assert_ne!(same.len(), padded.len());
    }
}
