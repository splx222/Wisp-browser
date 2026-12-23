//! What stands where the page would be: the snapshot of a tab coming back, a note with a button,
//! or nothing on a new tab. A layered child window above the WebView, so it can fade away.
#![forbid(unsafe_code)]

use super::anim::{id, Key, Spring, Table};
use super::gfx::{Align, Canvas, Gfx, FIELD, TITLE};
use super::theme::Theme;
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
        let r = if self.note.is_some() {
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
