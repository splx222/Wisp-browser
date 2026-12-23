//! Drawing: Direct2D and DirectWrite on a shared off-screen bitmap. The software rasteriser is
//! used on purpose; a GPU device would add tens of MB to Wisp's own process to draw a few tabs.

use super::anim::Table;
use super::theme::Col;
use super::win::{self, Dib};
use super::{Act, Node, Rect, Role};
use std::cell::{Cell, RefCell};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::Graphics::Imaging::IWICImagingFactory;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Font {
    pub size: f32,
    pub bold: bool,
    pub align: Align,
    pub icon: bool,
    pub wrap: bool,
}

/// The size of every tab title.
pub const TITLE: Font = Font { size: 12.0, bold: false, align: Align::Left, icon: false, wrap: false };
/// The size of the address field.
pub const FIELD: Font = Font { size: 13.0, ..TITLE };

impl Font {
    pub const fn bold(self, bold: bool) -> Font {
        Font { bold, ..self }
    }
    pub const fn align(self, align: Align) -> Font {
        Font { align, ..self }
    }
    pub const fn wrap(self) -> Font {
        Font { wrap: true, ..self }
    }
}

/// The size of a favicon, and the radius of the notch in its lower-right corner.
pub const ICON: f32 = 16.0;
const NOTCH: f32 = 6.0;

/// A favicon in colour and in grey. Device bitmaps are made on first use.
pub struct Icon {
    px: super::wic::Pixels,
    bmp: RefCell<[Option<ID2D1Bitmap>; 2]>,
    epoch: Cell<u32>,
    /// Too close to the frame's grey to be seen, in the light and in the dark theme.
    pub faint: [bool; 2],
}

/// The share of a picture's ink that stands out from a grey background. Judged by brightness
/// alone, because an Unloaded tab's icon is grey.
fn stands_out(px: &super::wic::Pixels, back: u32) -> f32 {
    let (mut ink, mut seen) = (0u32, 0u32);
    for p in px.data.as_chunks::<4>().0 {
        let a = u32::from(p[3]);
        ink += a;
        // The colours are premultiplied, so this is the step between background and result.
        if luma(p).abs_diff(back * a / 255) >= 48 {
            seen += a;
        }
    }
    seen as f32 / ink.max(1) as f32
}

fn luma(p: &[u8; 4]) -> u32 {
    (u32::from(p[0]) * 29 + u32::from(p[1]) * 150 + u32::from(p[2]) * 77) >> 8
}

impl Icon {
    /// Cuts the notch the badge sits in, so the badge stands clear of the picture.
    pub fn new(mut px: super::wic::Pixels) -> Icon {
        // Tried on 98 real icons. In the light theme the lost ones score 0, and black lettering on
        // white reads well from 0.18. In the dark theme a dark icon with light lettering keeps
        // only the lettering, up to 0.38 (NASA 0.33), and the next one scores 0.53.
        let faint = [(0xf0, 0.15), (0x20, 0.45)].map(|(back, least)| stands_out(&px, back) < least);
        let (w, h) = (px.w as f32, px.h as f32);
        for (i, p) in px.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i as u32 % px.w) as f32 + 0.5, (i as u32 / px.w) as f32 + 0.5);
            // In units of a 16-unit icon.
            let (dx, dy) = ((w - x) * ICON / w, (h - y) * ICON / h);
            let keep = ((dx.hypot(dy) - NOTCH) * w / ICON + 0.5).clamp(0.0, 1.0);
            if keep < 1.0 {
                p.iter_mut().for_each(|v| *v = (f32::from(*v) * keep) as u8);
            }
        }
        Icon { px, bmp: RefCell::default(), epoch: Cell::new(0), faint }
    }
}

pub struct Gfx {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    pub wic: IWICImagingFactory,
    rt: RefCell<Option<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)>>,
    epoch: Cell<u32>,
    tile: RefCell<Option<ID2D1PathGeometry>>,
    fonts: RefCell<Vec<(Font, IDWriteTextFormat)>>,
    /// One for the top strip, one for the sidebar, one for the stage, one for the window's buttons.
    dibs: [RefCell<Option<Dib>>; 6],
    pub family: &'static str,
    icons: &'static str,
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        // SAFETY: plain factory creation on the UI thread; out-pointers are live locals.
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = None;
            dw.GetSystemFontCollection(&mut fonts, false)?;
            let has = |name: PCWSTR| {
                let (mut i, mut found) = (0, Default::default());
                fonts.as_ref().is_some_and(|f: &IDWriteFontCollection| f.FindFamilyName(name, &mut i, &mut found).is_ok() && found.as_bool())
            };
            let family = if has(w!("Segoe UI Variable Text")) { "Segoe UI Variable Text" } else { "Segoe UI" };
            let icons = if has(w!("Segoe Fluent Icons")) { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
            Ok(Gfx {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                dw,
                wic: super::wic::factory()?,
                rt: RefCell::default(),
                epoch: Cell::new(1),
                tile: RefCell::default(),
                fonts: RefCell::default(),
                dibs: Default::default(),
                family,
                icons,
            })
        }
    }

    fn target(&self) -> Result<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)> {
        if let Some(t) = &*self.rt.borrow() {
            return Ok(t.clone());
        }
        let p = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            ..Default::default()
        };
        // SAFETY: `p` and the colour are live locals.
        let t = unsafe {
            let rt = self.d2d.CreateDCRenderTarget(&p)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let b = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            (rt, b)
        };
        *self.rt.borrow_mut() = Some(t.clone());
        Ok(t)
    }

    fn make_tile(&self) -> Result<ID2D1PathGeometry> {
        let square = D2D1_ROUNDED_RECT { rect: rf(Rect::new(0.0, 0.0, ICON, ICON)), radiusX: 4.0, radiusY: 4.0 };
        // SAFETY: plain factory calls; the sink is closed before the geometry is used.
        unsafe {
            let square = self.d2d.CreateRoundedRectangleGeometry(&square)?;
            let hole = self.d2d.CreateEllipseGeometry(&ellipse(ICON, ICON, NOTCH))?;
            let path = self.d2d.CreatePathGeometry()?;
            let sink = path.Open()?;
            square.CombineWithGeometry(&hole, D2D1_COMBINE_MODE_EXCLUDE, None, 0.1, &sink)?;
            sink.Close()?;
            Ok(path)
        }
    }

    /// Lets go of buffers a panel or snapshot needed, when they're much bigger than `area` pixels.
    pub fn trim(&self, area: i32) {
        let total: i32 = self.dibs.iter().map(|d| d.borrow().as_ref().map_or(0, |d| d.size.cx * d.size.cy)).sum();
        if total > area * 2 + 100_000 {
            self.dibs.iter().for_each(|d| *d.borrow_mut() = None);
            *self.rt.borrow_mut() = None;
            self.epoch.set(self.epoch.get() + 1);
        }
    }

    fn format(&self, f: Font) -> Result<IDWriteTextFormat> {
        if let Some((_, t)) = self.fonts.borrow().iter().find(|(k, _)| *k == f) {
            return Ok(t.clone());
        }
        let name = win::wide(if f.icon { self.icons } else { self.family });
        // SAFETY: strings are null-terminated and outlive the calls.
        let t = unsafe {
            let t = self.dw.CreateTextFormat(
                PCWSTR(name.as_ptr()),
                None,
                if f.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                f.size,
                w!(""),
            )?;
            t.SetTextAlignment(match f.align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if f.wrap {
                t.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            } else {
                t.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                t.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let dots = self.dw.CreateEllipsisTrimmingSign(&t)?;
                let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                t.SetTrimming(&trim, &dots)?;
            }
            t
        };
        self.fonts.borrow_mut().push((f, t.clone()));
        Ok(t)
    }

    /// Width and height of a text laid out in `width`.
    pub fn measure(&self, s: &str, f: Font, width: f32) -> (f32, f32) {
        let Ok(format) = self.format(f) else { return (0.0, 0.0) };
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: `m` is a live local.
        unsafe {
            if let Ok(l) = self.dw.CreateTextLayout(&s, &format, width, 4096.0) {
                let _ = l.GetMetrics(&mut m);
            }
        }
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    /// Draws `area` of a window through a shared bitmap and copies it there. Coordinates count from
    /// the area's corner. `behind` may put pixels into the bitmap first, to draw on a picture.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        slot: usize,
        dc: HDC,
        h: HWND,
        area: RECT,
        back: Option<Col>,
        fx: &Table,
        behind: impl FnOnce(&Dib),
        draw: impl FnOnce(&mut Canvas),
    ) -> Vec<Node> {
        let (w, ht) = (area.right - area.left, area.bottom - area.top);
        let mut slot = self.dibs[slot].borrow_mut();
        let fits = slot.as_ref().is_some_and(|d| {
            // Reuse unless it's too small, or far too big to keep around.
            d.size.cx >= w && d.size.cy >= ht && d.size.cx * d.size.cy <= (w * ht) * 6 + 400_000
        });
        if !fits {
            *slot = None;
            *slot = Dib::new((w + 63) & !63, (ht + 31) & !31);
        }
        let Some(dib) = &*slot else { return Vec::new() };
        behind(dib);
        match self.render(dib, (w, ht), win::dpi(h) as f32 / 96.0, back, fx, draw) {
            Some(n) => {
                dib.blit_to(dc, area, (0, 0));
                n
            }
            None => {
                win::invalidate(h, None);
                Vec::new()
            }
        }
    }

    /// Draws into the top left `size` pixels of a bitmap. Returns the nodes `draw` declared, or
    /// `None` if the device went away and it has to be drawn again.
    pub fn render(&self, dib: &Dib, size: (i32, i32), scale: f32, back: Option<Col>, fx: &Table, draw: impl FnOnce(&mut Canvas)) -> Option<Vec<Node>> {
        let (w, ht) = size;
        if w <= 0 || ht <= 0 {
            return Some(Vec::new());
        }
        let (rt, brush) = self.target().ok()?;
        let r = RECT { left: 0, top: 0, right: w, bottom: ht };
        let mut c = Canvas {
            g: self,
            rt: &rt,
            brush: &brush,
            fx,
            alpha: Cell::new(1.0),
            off: (0.0, 0.0),
            px: 1.0 / scale,
            w: w as f32 / scale,
            h: ht as f32 / scale,
            peek: false,
            nodes: Vec::new(),
        };
        // SAFETY: the bitmap's context is valid and at least `r` big; Begin/EndDraw are paired.
        let ok = unsafe {
            rt.BindDC(dib.dc, &r).is_ok() && {
                rt.SetDpi(96.0 * scale, 96.0 * scale);
                rt.BeginDraw();
                c.shift(0.0, 0.0);
                if let Some(b) = back {
                    rt.Clear(Some(&color(b)));
                }
                draw(&mut c);
                rt.EndDraw(None, None).is_ok()
            }
        };
        fx.sweep();
        if !ok {
            // Rebuild the target, and with it the icon bitmaps, next time.
            *self.rt.borrow_mut() = None;
            self.epoch.set(self.epoch.get() + 1);
            return None;
        }
        Some(c.nodes)
    }
}

fn color(c: Col) -> D2D1_COLOR_F {
    let ch = |s: u32| (c.0 >> s & 0xff) as f32 / 255.0;
    D2D1_COLOR_F { r: ch(16), g: ch(8), b: ch(0), a: c.1 }
}

/// What the draw functions paint on. Coordinates are in 96-DPI units.
pub struct Canvas<'a> {
    pub g: &'a Gfx,
    rt: &'a ID2D1DCRenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    pub fx: &'a Table,
    /// Multiplies the opacity of everything drawn.
    alpha: Cell<f32>,
    off: (f32, f32),
    /// One physical pixel.
    pub px: f32,
    pub w: f32,
    pub h: f32,
    /// Drawing the peeking sidebar.
    pub peek: bool,
    nodes: Vec<Node>,
}

fn rf(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.x + r.w, bottom: r.y + r.h }
}
fn ellipse(x: f32, y: f32, r: f32) -> D2D1_ELLIPSE {
    let mut e = D2D1_ELLIPSE { radiusX: r, radiusY: r, ..Default::default() };
    e.point.X = x;
    e.point.Y = y;
    e
}

impl Canvas<'_> {
    fn brush(&self, c: Col) -> &ID2D1SolidColorBrush {
        // SAFETY: the brush belongs to the current target.
        unsafe { self.brush.SetColor(&color(c.alpha(self.alpha.get()))) };
        self.brush
    }

    /// Moves everything drawn from here on, nodes included, by whole pixels.
    pub fn shift(&mut self, x: f32, y: f32) {
        self.off = (self.snap(self.off.0 + x), self.snap(self.off.1 + y));
        let mut m = Default::default();
        // SAFETY: as above; `m` outlives the calls.
        unsafe {
            self.rt.GetTransform(&mut m);
            (m.M11, m.M12, m.M21, m.M22) = (1.0, 0.0, 0.0, 1.0);
            (m.M31, m.M32) = self.off;
            self.rt.SetTransform(&m);
        }
    }
    /// Runs `f` with everything faded by `a`.
    pub fn faded(&mut self, a: f32, f: impl FnOnce(&mut Self)) {
        if a > 0.004 {
            let was = self.alpha.replace(self.alpha.get() * a.min(1.0));
            f(self);
            self.alpha.set(was);
        }
    }
    /// Rounds to a physical pixel, so moving things stay crisp.
    pub fn snap(&self, v: f32) -> f32 {
        (v / self.px).round() * self.px
    }
    pub fn snap_rect(&self, r: Rect) -> Rect {
        let (x, y) = (self.snap(r.x), self.snap(r.y));
        Rect { x, y, w: self.snap(r.right()) - x, h: self.snap(r.bottom()) - y }
    }

    /// Declares something the user can click, and a screen reader can read.
    pub fn node(&mut self, rect: Rect, act: Act, role: Role, name: impl Into<String>, selected: bool) {
        let rect = Rect { x: rect.x + self.off.0, y: rect.y + self.off.1, ..rect };
        self.nodes.push(Node { rect, act, role, name: name.into(), selected });
    }

    pub fn fill(&self, r: Rect, c: Col) {
        // SAFETY: between BeginDraw and EndDraw, with a live brush and rectangle.
        unsafe { self.rt.FillRectangle(&rf(r), self.brush(c)) };
    }
    /// Makes a part see-through again, whatever was drawn there.
    pub fn erase(&self, r: Rect) {
        self.clip(r);
        // SAFETY: as above; the clip keeps it to `r`.
        unsafe { self.rt.Clear(Some(&color(Col(0, 0.0)))) };
        self.unclip();
    }
    pub fn round(&self, r: Rect, radius: f32, c: Col) {
        let rr = D2D1_ROUNDED_RECT { rect: rf(r), radiusX: radius, radiusY: radius };
        // SAFETY: as above.
        unsafe { self.rt.FillRoundedRectangle(&rr, self.brush(c)) };
    }
    pub fn outline(&self, r: Rect, radius: f32, c: Col, width: f32) {
        let i = width / 2.0;
        let r = Rect { x: r.x + i, y: r.y + i, w: r.w - width, h: r.h - width };
        let rr = D2D1_ROUNDED_RECT { rect: rf(r), radiusX: radius, radiusY: radius };
        // SAFETY: as above; no stroke style means a solid line.
        unsafe { self.rt.DrawRoundedRectangle(&rr, self.brush(c), width, None) };
    }
    pub fn circle(&self, x: f32, y: f32, r: f32, c: Col) {
        // SAFETY: as above.
        unsafe { self.rt.FillEllipse(&ellipse(x, y, r), self.brush(c)) };
    }
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Col, width: f32) {
        // SAFETY: as above.
        unsafe { self.rt.DrawLine(ellipse(x0, y0, 0.0).point, ellipse(x1, y1, 0.0).point, self.brush(c), width, None) };
    }
    /// Part of a circle outline, angles in turns.
    pub fn arc(&self, (x, y): (f32, f32), r: f32, (from, len): (f32, f32), c: Col, width: f32) {
        let at = |t: f32| {
            let a = t * std::f32::consts::TAU;
            (x + r * a.sin(), y - r * a.cos())
        };
        let n = (len * 24.0).ceil().max(2.0) as i32;
        for i in 0..n {
            let (a, b) = (at(from + len * i as f32 / n as f32), at(from + len * (i + 1) as f32 / n as f32));
            self.line(a.0, a.1, b.0, b.1, c, width);
        }
    }
    /// The tile behind a site's first letter or a faint favicon, with the same notch as the favicons.
    pub fn tile(&self, r: Rect, c: Col) {
        let mut slot = self.g.tile.borrow_mut();
        if slot.is_none() {
            *slot = self.g.make_tile().ok();
        }
        // SAFETY: as above; the transform is put back right after.
        unsafe {
            if let Some(t) = &*slot {
                let mut m = Default::default();
                self.rt.GetTransform(&mut m);
                let old = m;
                (m.M31, m.M32) = (self.off.0 + r.x, self.off.1 + r.y);
                self.rt.SetTransform(&m);
                self.rt.FillGeometry(t, self.brush(c), None);
                self.rt.SetTransform(&old);
            }
        }
    }

    pub fn clip(&self, r: Rect) {
        // SAFETY: as above; every `clip` is followed by an `unclip`.
        unsafe { self.rt.PushAxisAlignedClip(&rf(r), D2D1_ANTIALIAS_MODE_ALIASED) };
    }
    pub fn unclip(&self) {
        // SAFETY: matches a previous `clip`.
        unsafe { self.rt.PopAxisAlignedClip() };
    }

    pub fn text(&self, s: &str, r: Rect, f: Font, c: Col) {
        let Ok(format) = self.g.format(f) else { return };
        if r.w <= 0.0 {
            return;
        }
        let s: Vec<u16> = s.encode_utf16().take(4000).collect();
        // Clipping and colour fonts cost Direct2D several MB of buffers, so only where they show.
        let mut options = if f.wrap { D2D1_DRAW_TEXT_OPTIONS_CLIP } else { D2D1_DRAW_TEXT_OPTIONS_NONE };
        if s.iter().any(|c| (0xd800..0xdc00).contains(c)) {
            options |= D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        }
        // SAFETY: as above.
        unsafe {
            self.rt.DrawText(
                &s,
                &format,
                &rf(r),
                self.brush(c),
                options,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    /// A glyph of the system icon font, centred.
    pub fn glyph(&self, code: char, r: Rect, size: f32, c: Col) {
        let f = Font { size, bold: false, align: Align::Center, icon: true, wrap: false };
        self.text(code.encode_utf8(&mut [0; 4]), Rect { x: r.x - 8.0, w: r.w + 16.0, ..r }, f, c);
    }

    pub fn icon(&self, i: &Icon, r: Rect, grey: bool, opacity: f32) {
        if i.epoch.replace(self.g.epoch.get()) != self.g.epoch.get() {
            *i.bmp.borrow_mut() = [None, None];
        }
        let mut slots = i.bmp.borrow_mut();
        let slot = &mut slots[usize::from(grey)];
        if slot.is_none() {
            *slot = if grey {
                let mut d = i.px.data.clone();
                for p in d.as_chunks_mut::<4>().0 {
                    let g = luma(p) as u8;
                    p[..3].fill(g);
                }
                self.bitmap(i.px.w, i.px.h, &d)
            } else {
                self.bitmap(i.px.w, i.px.h, &i.px.data)
            };
        }
        if let Some(b) = slot {
            self.draw_bitmap(b, r, None, opacity);
        }
    }

    /// Draws the top part of a picture, filling `r` across.
    pub fn picture(&self, p: &super::wic::Pixels, r: Rect) {
        if let Some(b) = self.bitmap(p.w, p.h, &p.data) {
            let src = Rect { x: 0.0, y: 0.0, w: p.w as f32, h: (p.w as f32 * r.h / r.w).min(p.h as f32) };
            let r = Rect { h: r.w * src.h / src.w, ..r };
            self.draw_bitmap(&b, r, Some(src), 1.0);
        }
    }

    fn bitmap(&self, w: u32, h: u32, data: &[u8]) -> Option<ID2D1Bitmap> {
        let p = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        assert!(data.len() >= (w * h * 4) as usize);
        // SAFETY: `data` holds h rows of w*4 bytes, as asserted.
        unsafe { self.rt.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(data.as_ptr().cast()), w * 4, &p) }.ok()
    }
    fn draw_bitmap(&self, b: &ID2D1Bitmap, to: Rect, from: Option<Rect>, opacity: f32) {
        let from = from.map(rf);
        // SAFETY: as above; the source rectangle outlives the call.
        unsafe {
            self.rt.DrawBitmap(
                b,
                Some(&rf(to)),
                opacity * self.alpha.get(),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                from.as_ref().map(|r| r as *const _),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An icon whose left `ink` columns of 32 have a premultiplied BGRA colour.
    fn icon(rest: [u8; 4], ink: usize, col: [u8; 4]) -> Icon {
        let data = (0..32 * 32).flat_map(|i| if i % 32 < ink { col } else { rest }).collect();
        Icon::new(super::super::wic::Pixels { w: 32, h: 32, data })
    }

    #[test]
    fn faint_icons_are_found() {
        let (clear, black, white) = ([0; 4], [0, 0, 0, 255], [255; 4]);
        assert_eq!(icon(clear, 10, black).faint, [false, true]);
        assert_eq!(icon(clear, 10, white).faint, [true, false]);
        // Red and mid-grey show on both; a red as dark as the frame is lost once it's grey.
        assert_eq!(icon(clear, 10, [30, 60, 255, 255]).faint, [false, false]);
        assert_eq!(icon(clear, 10, [128, 128, 128, 255]).faint, [false, false]);
        assert_eq!(icon(clear, 10, [0, 0, 200, 255]).faint, [false, true]);
        // White lettering on black loses its shape on dark; black lettering on white is fine on light.
        assert_eq!(icon(black, 8, white).faint, [false, true]);
        assert_eq!(icon(white, 8, black).faint, [false, false]);
        assert_eq!(icon(black, 16, white).faint, [false, false]);
        // Nearly clear pixels don't count as ink that shows.
        assert_eq!(icon(clear, 10, [0, 0, 0, 30]).faint, [true, true]);
    }
}
