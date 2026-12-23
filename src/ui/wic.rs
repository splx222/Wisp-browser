//! Image decoding, scaling and encoding with Windows Imaging Component.

use super::win::Dib;
use windows::core::{Interface, Result, GUID, PCWSTR};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{
    CoCreateInstance, IStream, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STREAM_SEEK_SET,
};
use windows::Win32::UI::Shell::SHCreateMemStream;

pub fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: COM is initialised on every thread that gets here.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// A small bitmap in premultiplied BGRA.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

fn convert(f: &IWICImagingFactory, src: &IWICBitmapSource, format: &GUID) -> Result<IWICBitmapSource> {
    // SAFETY: all interfaces are live; the format is a WIC constant.
    unsafe {
        let c = f.CreateFormatConverter()?;
        c.Initialize(src, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        c.cast()
    }
}

fn scale(f: &IWICImagingFactory, src: &IWICBitmapSource, w: u32, h: u32) -> Result<IWICBitmapSource> {
    // SAFETY: all interfaces are live and the size isn't zero.
    unsafe {
        let s = f.CreateBitmapScaler()?;
        s.Initialize(src, w.max(1), h.max(1), WICBitmapInterpolationModeFant)?;
        s.cast()
    }
}

fn size(src: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    // SAFETY: `w` and `h` are live locals.
    unsafe { src.GetSize(&mut w, &mut h)? };
    Ok((w, h))
}

fn from_bytes(f: &IWICImagingFactory, data: &[u8]) -> Result<IWICBitmapSource> {
    // SAFETY: `data` outlives every use, since callers copy the pixels out before returning.
    unsafe {
        let s = f.CreateStream()?;
        s.InitializeFromMemory(data)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        d.GetFrame(0)?.cast()
    }
}

/// Decodes a favicon, scaled to `side` pixels square.
pub fn icon(f: &IWICImagingFactory, data: &[u8], side: u32) -> Result<Pixels> {
    let src = convert(f, &from_bytes(f, data)?, &GUID_WICPixelFormat32bppPBGRA)?;
    let src = if size(&src)? == (side, side) { src } else { scale(f, &src, side, side)? };
    let mut out = vec![0u8; (side * side * 4) as usize];
    // SAFETY: the buffer is stride * height bytes.
    unsafe { src.CopyPixels(std::ptr::null(), side * 4, &mut out)? };
    Ok(Pixels { w: side, h: side, data: out })
}

/// Decodes a JPEG held in memory.
pub fn picture(f: &IWICImagingFactory, data: &[u8]) -> Result<Pixels> {
    let src = convert(f, &from_bytes(f, data)?, &GUID_WICPixelFormat32bppPBGRA)?;
    let (w, h) = size(&src)?;
    let mut out = vec![0u8; (w * h * 4) as usize];
    // SAFETY: the buffer is stride * height bytes.
    unsafe { src.CopyPixels(std::ptr::null(), w * 4, &mut out)? };
    Ok(Pixels { w, h, data: out })
}

/// Decodes a snapshot file to fill `w` pixels across, darkened or lightened by `dim` (0 to 1).
pub fn snapshot(f: &IWICImagingFactory, path: &str, w: i32, to: u8, dim: f32) -> Option<Dib> {
    let p = super::win::wide(path);
    // SAFETY: `p` is null-terminated and outlives the call.
    let d = unsafe { f.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand) }.ok()?;
    // SAFETY: the decoder is live; every image has a frame 0.
    let mut src: IWICBitmapSource = unsafe { d.GetFrame(0) }.ok()?.cast().ok()?;
    let (sw, sh) = size(&src).ok()?;
    if sw as i32 != w && sw > 0 {
        src = scale(f, &src, w as u32, (sh as u64 * w as u64 / sw as u64) as u32).ok()?;
    }
    let src = convert(f, &src, &GUID_WICPixelFormat32bppBGR).ok()?;
    let (sw, sh) = size(&src).ok()?;
    let mut dib = Dib::new(sw as i32, sh as i32)?;
    let px = dib.pixels();
    // SAFETY: the bitmap is exactly stride * height bytes.
    unsafe { src.CopyPixels(std::ptr::null(), sw * 4, px) }.ok()?;
    let table: Vec<u8> = (0..=255u8).map(|v| (f32::from(v) * (1.0 - dim) + f32::from(to) * dim) as u8).collect();
    px.iter_mut().for_each(|b| *b = table[*b as usize]);
    Some(dib)
}

/// Shrinks a JPEG to at most `max_w` pixels wide and returns it as a JPEG again.
pub fn thumbnail(data: &[u8], max_w: u32) -> Result<Vec<u8>> {
    let f = factory()?;
    let src = from_bytes(&f, data)?;
    let (w, h) = size(&src)?;
    let nw = max_w.min(w).max(1);
    // Tall windows would give tall thumbnails; keep the top part only when drawing.
    let nh = (h as u64 * nw as u64 / w.max(1) as u64) as u32;
    let src = convert(&f, &scale(&f, &src, nw, nh)?, &GUID_WICPixelFormat24bppBGR)?;
    // SAFETY: all interfaces are live; out-pointers are live locals; null rectangle means all.
    unsafe {
        let out = SHCreateMemStream(None).ok_or_else(windows::core::Error::from_thread)?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())?;
        enc.Initialize(&out, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::from_thread)?;
        frame.Initialize(None)?;
        frame.SetSize(nw, nh)?;
        frame.SetPixelFormat(&mut GUID_WICPixelFormat24bppBGR.clone())?;
        frame.WriteSource(&src, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()?;
        read_stream(&out)
    }
}

/// Reads a whole stream from the start.
pub fn read_stream(s: &IStream) -> Result<Vec<u8>> {
    // SAFETY: the stream is live and the buffer is as long as the length passed with it.
    unsafe {
        let mut st = Default::default();
        s.Stat(&mut st, STATFLAG_NONAME)?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = vec![0u8; st.cbSize.min(64 << 20) as usize];
        let mut n = 0u32;
        s.Read(out.as_mut_ptr().cast(), out.len() as u32, Some(&mut n)).ok()?;
        out.truncate(n as usize);
        Ok(out)
    }
}
