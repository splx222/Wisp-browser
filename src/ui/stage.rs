//! What stands where the page would be: the snapshot of a tab coming back, a note with a button,
//! or nothing on a new tab. A layered child window above the WebView, so it can fade away.
#![forbid(unsafe_code)]

use super::anim::{id, Key, Spring, Table};
use super::gfx::{Align, Canvas, Gfx, FIELD, TITLE};
use super::theme::{Col, Theme};
use super::win::{self, Dib};
use super::{Act, Node, Rect, Role};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Stage {
    pub hwnd: HWND,
    pub image: Option<Dib>,
    /// A line of text and the label of its button.
    pub note: Option<(String, &'static str)>,
    pub spinner: bool,
    /// An empty tab: the logo and the search field.
    pub home: bool,
    /// What's typed there; drawn under the EDIT.
    pub typed: String,
    pub editing: bool,
    /// When it was covered; the spinner only shows if the page takes a moment.
    pub since: Instant,
    pub visible: bool,
    /// Opacity; it only ever fades out.
    pub show: Spring,
    pub fx: Table,
    pub nodes: Vec<Node>,
}

const SPIN: f32 = 44.0;
const SPIN_AFTER: Duration = Duration::from_millis(200);

impl Stage {
    pub fn new(main: HWND) -> Stage {
        let hwnd = win::create(crate::window::STAGE, "", WS_CHILD | WS_CLIPSIBLINGS, WS_EX_LAYERED, RECT::default(), Some(main));
        win::set_alpha(hwnd, 255);
        Stage {
            hwnd,
            image: None,
            note: None,
            spinner: false,
            home: false,
            typed: String::new(),
            editing: false,
            since: Instant::now(),
            visible: false,
            show: Spring::part(1.0).speed(24.0),
            fx: Table::default(),
            nodes: Vec::new(),
        }
    }

    /// The part that isn't just the picture, in pixels.
    pub fn island(&self, scale: f32) -> RECT {
        let c = win::client(self.hwnd);
        let (w, h) = (c.right as f32 / scale, c.bottom as f32 / scale);
        let r = if self.home {
            home_island(w, h)
        } else if self.note.is_some() {
            Rect::new((w - 420.0_f32.min(w - 16.0)) / 2.0, h / 2.0 - 34.0, 420.0_f32.min(w - 16.0), 68.0)
        } else if self.spinner {
            Rect::new((w - SPIN) / 2.0, (h - SPIN) / 2.0, SPIN, SPIN)
        } else {
            Rect::default()
        };
        r.px(scale)
    }

    pub fn paint(&mut self, g: &Gfx, th: &Theme, spin: f32, hover: Option<Act>) {
        let scale = win::dpi(self.hwnd) as f32 / 96.0;
        let (area, hole) = (win::client(self.hwnd), self.island(scale));
        win::paint(self.hwnd, |dc| {
            win::blit_around(dc, self.image.as_ref(), area, hole, th.page.0);
            let behind = |d: &Dib| {
                let r = RECT { left: 0, top: 0, right: hole.right - hole.left, bottom: hole.bottom - hole.top };
                win::fill(windows::Win32::Foundation::WPARAM(d.dc.0 as usize), r, th.page.0);
                if let Some(i) = &self.image {
                    let to = RECT { left: 0, top: 0, right: r.right.min(i.size.cx), bottom: r.bottom.min((i.size.cy - hole.top).max(0)) };
                    i.blit_to(d.dc, to, (hole.left, hole.top));
                }
            };
            let off = (hole.left as f32 / scale, hole.top as f32 / scale);
            let spin_now = self.spinner && self.since.elapsed() > SPIN_AFTER;
            self.nodes = g.draw(2, dc, self.hwnd, hole, None, &self.fx, behind, |c| match &self.note {
                Some((text, button)) => note(c, th, text, button, hover),
                None if self.home => home(c, th, (area.right as f32 / scale, area.bottom as f32 / scale), off, (&self.typed, self.editing), hover),
                None => {
                    let a = c.fx.on(Key::Show, id("spinner"), spin_now);
                    c.faded(a, |c| {
                        c.circle(SPIN / 2.0, SPIN / 2.0, SPIN / 2.0, th.panel.alpha(0.9));
                        for i in 0..5 {
                            c.arc((SPIN / 2.0, SPIN / 2.0), 10.0, (spin + i as f32 / 5.0, 0.115), th.accent, 2.5);
                        }
                    });
                }
            });
            for n in &mut self.nodes {
                n.rect.x += off.0;
                n.rect.y += off.1;
            }
        });
    }
}

const LOGO: f32 = 92.0;

/// The search field of an empty tab, in a stage of this size. The logo stands above it.
pub fn home_field(w: f32, h: f32) -> Rect {
    let fw = 580.0_f32.min(w - 48.0).max(120.0);
    let all = LOGO + 36.0 + 50.0;
    let top = if h > 260.0 { (h - all) * 0.42 + LOGO + 36.0 } else { (h - 50.0) / 2.0 };
    Rect::new(((w - fw) / 2.0).round(), top.round(), fw, 50.0)
}
/// The part of the field that takes text.
pub fn home_text(f: Rect) -> Rect {
    Rect::new(f.x + 50.0, f.y + (f.h - 18.0) / 2.0, (f.w - 74.0).max(10.0), 18.0)
}
fn home_island(w: f32, h: f32) -> Rect {
    let f = home_field(w, h);
    let up = if h > 260.0 { LOGO + 40.0 } else { 4.0 };
    Rect::new(f.x - 4.0, f.y - up, f.w + 8.0, f.h + up + 4.0)
}

fn home(c: &mut Canvas, th: &Theme, (w, h): (f32, f32), off: (f32, f32), (typed, editing): (&str, bool), hover: Option<Act>) {
    let show = c.fx.ease_from(Key::Show, id("home"), 1.0, 0.0);
    let f = home_field(w, h);
    let f = Rect { x: f.x - off.0, y: f.y - off.1, ..f };
    c.faded(show.max(0.005), |c| {
        if h > 260.0 {
            logo(c, Rect::new(f.x + (f.w - LOGO) / 2.0, f.y - 36.0 - LOGO, LOGO, LOGO), (1.0 - show) * 0.125, if th.dark { Col(0xd0d0d0, 1.0) } else { Col(0x000000, 1.0) });
        }
        let on = c.fx.on(Key::Select, id(Act::Home), editing);
        let hot = c.fx.on(Key::Hover, id(Act::Home), hover == Some(Act::Home));
        c.round(f, f.h / 2.0, th.field);
        c.outline(f, f.h / 2.0, th.line.mix(th.text.alpha(0.3), hot).mix(th.accent, on), 1.0 + 0.5 * on);
        c.glyph('\u{E721}', Rect::new(f.x + 16.0, f.y, 24.0, f.h), 15.0, th.dim);
        let t = home_text(f);
        let empty = typed.is_empty();
        c.text(if empty { "Search or type an address" } else { typed }, t, FIELD, if empty { th.dim } else { th.text });
        c.node(f, Act::Home, Role::Field, "Search or type an address", editing);
    });
}

/// Wisp's logo, a ring of dots. Drawn, so it's sharp at any size and needs no picture in memory:
/// black in the light theme, a soft white in the dark one, where pure white glares.
pub fn logo(c: &Canvas, r: Rect, turn: f32, ink: Col) {
    // One quarter of the ring, as in assets/make_logo.py; the others mirror it.
    const QUARTER: [(f32, f32, f32); 5] = [(0.0, 0.415, 0.0745), (0.187, 0.370, 0.0565), (0.323, 0.278, 0.0495), (0.400, 0.158, 0.0435), (0.428, 0.0, 0.0735)];
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    // Small ones get bigger dots, or they'd be a grey haze.
    let fat = if r.w < 32.0 { 1.18 } else { 1.0 };
    for (x, y, d) in QUARTER {
        for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            if (x == 0.0 && sx < 0.0) || (y == 0.0 && sy < 0.0) {
                continue;
            }
            let (x, y) = (x * sx, y * sy);
            c.circle(r.x + r.w * (0.5 + x * cos - y * sin), r.y + r.h * (0.5 + x * sin + y * cos), r.w * d * fat, ink);
        }
    }
}

fn note(c: &mut Canvas, th: &Theme, text: &str, button: &str, hover: Option<Act>) {
    let r = Rect::new(0.0, 0.0, c.w, c.h);
    c.round(r, 6.0, th.panel);
    c.outline(r, 6.0, th.line, c.px);
    let bw = c.g.measure(button, FIELD, 300.0).0 + 28.0;
    let b = Rect::new(c.w - bw - 16.0, (c.h - 32.0) / 2.0, bw, 32.0);
    let t = Rect::new(16.0, 0.0, b.x - 28.0, c.h);
    c.text(text, t, FIELD, th.text);
    c.node(t, Act::Text(0), Role::Text, text, false);
    let hot = c.fx.on(Key::Hover, id(Act::Revive), hover == Some(Act::Revive));
    c.round(b, 6.0, th.hover.mix(th.selected, hot));
    c.outline(b, 6.0, th.line, c.px);
    c.text(button, b, TITLE.align(Align::Center), th.text);
    c.node(b, Act::Revive, Role::Button, button, false);
}
