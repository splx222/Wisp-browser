//! Unpacks the bundled blocklist with the decompressor built into Windows.

use windows::Win32::Storage::Compression::*;

pub fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    // SAFETY: pointers and lengths describe `data` and `out`, both alive throughout; the first
    // call only asks for the size.
    unsafe {
        let mut h = DECOMPRESSOR_HANDLE::default();
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut h).ok()?;
        let src = Some(data.as_ptr().cast());
        let mut size = 0usize;
        let _ = Decompress(h, src, data.len(), None, 0, Some(&mut size));
        let mut out = vec![0u8; size.min(64 << 20)];
        let r = Decompress(h, src, data.len(), Some(out.as_mut_ptr().cast()), out.len(), Some(&mut size));
        let _ = CloseDecompressor(h);
        r.ok()?;
        out.truncate(size);
        Some(out)
    }
}
