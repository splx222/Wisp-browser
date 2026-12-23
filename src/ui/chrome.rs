//! The browser frame: tab strip, sidebar, address field, state badges and window buttons.
//!
//! Everything asks the canvas' `fx` table for its place and strength, so it moves by itself when
//! the layout behind it changes.
#![forbid(unsafe_code)]

use super::anim::{id, mix, Key, Table};
use super::gfx::{Align, Canvas, Font, Icon, FIELD, TITLE};
use super::theme::Col;
use super::{Act, Rect, Role};
use crate::storage::settings::UnloadAfter;
use crate::tabs::{state::State, Tab};
use crate::update::Update;
use crate::window::app::App;
use crate::window::many::Over;
use std::rc::Rc;

pub const STRIP: f32 = 40.0;
pub const FIELD_ROW: f32 = 36.0;
/// Height of the whole top frame, with the line under it.
pub const TOP: f32 = STRIP + FIELD_ROW + 1.0;
pub const FOLDED: f32 = 48.0;
/// One of the window's buttons. They stand in the window's top right corner in every layout; the
/// page is cut out around them.
const BUTTON: f32 = 44.0;
pub const BUTTON_H: f32 = 32.0;
/// How far down the invisible strip reaches that moves the window when the page goes up to the top.
pub const GRIP: f32 = BUTTON_H;
/// The sidebar's row of buttons at its bottom.
const FOOT: f32 = 40.0;
const NARROWEST: f32 = 36.0;
const WIDEST: f32 = 200.0;
const ROW: f32 = 34.0;
const CORNER: f32 = 6.0;

/// Which frame is being drawn: the strip across the top or the sidebar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Face {
    Top,
    Side,
}

/// A frame and its size. `fold` goes from the full sidebar (0) to the column of icons (1).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub face: Face,
    pub w: f32,
    pub h: f32,
    pub fold: f32,
}

/// Where tabs go within a frame. `fold` is 0 or 1 here. Down the side, the row for a new tab stays
/// free below them.
fn tab_area(s: Shape) -> Rect {
    match (s.face, s.fold > 0.5) {
        (Face::Top, _) => Rect::new(8.0, 4.0, (s.w - 8.0 - 3.0 * BUTTON - 44.0).max(NARROWEST), STRIP - 4.0),
        (Face::Side, false) => Rect::new(8.0, 84.0, (s.w - 16.0).max(0.0), (s.h - 84.0 - ROW - FOOT).max(0.0)),
        (Face::Side, true) => Rect::new(6.0, 44.0, FOLDED - 12.0, (s.h - 44.0 - ROW - 2.0 * FOOT).max(0.0)),
    }
}

/// Every tab's rectangle, before scrolling, and the length of the whole list.
/// `held` caps the width of tabs across the top, while the pointer closes one after another.
fn tab_rects(pinned: &[bool], s: Shape, held: Option<f32>) -> (Vec<Rect>, f32) {
    let area = tab_area(s);
    let n = pinned.len();
    let pins = pinned.iter().filter(|p| **p).count();
    let mut out = Vec::with_capacity(n);
    match (s.face, s.fold > 0.5) {
        (Face::Top, _) => {
            let rest = (n - pins).max(1) as f32;
            let w = ((area.w - pins as f32 * NARROWEST) / rest).min(held.unwrap_or(WIDEST)).clamp(NARROWEST, WIDEST);
            let mut x = area.x;
            for p in pinned {
                let w = if *p { NARROWEST } else { w };
                out.push(Rect::new(x, area.y, w, area.h));
                x += w;
            }
            (out, x - area.x)
        }
        (Face::Side, false) => {
            // Pinned tabs sit in a grid of icons above the list.
            let cols = ((area.w / 40.0) as usize).max(1);
            let rows = pins.div_ceil(cols);
            for i in 0..pins {
                out.push(Rect::new(area.x + (i % cols) as f32 * 40.0, area.y + (i / cols) as f32 * ROW, 36.0, ROW - 2.0));
            }
            let top = area.y + rows as f32 * ROW + if pins > 0 { 6.0 } else { 0.0 };
            for i in 0..n - pins {
                out.push(Rect::new(area.x, top + i as f32 * ROW, area.w, ROW - 2.0));
            }
            (out, top - area.y + (n - pins) as f32 * ROW)
        }
        (Face::Side, true) => {
            for i in 0..n {
                out.push(Rect::new(area.x, area.y + i as f32 * ROW, area.w, ROW - 2.0));
            }
            (out, n as f32 * ROW)
        }
    }
}

/// The tab list of a frame, also halfway between full and folded.
struct List {
    area: Rect,
    rects: Vec<Rect>,
    len: f32,
}

fn list(app: &App, s: Shape) -> List {
    let pinned: Vec<bool> = app.tabs.list.iter().map(|t| t.pinned).collect();
    let at = |fold: f32| {
        let s = Shape { fold, ..s };
        let (rects, len) = tab_rects(&pinned, s, app.held);
        List { area: tab_area(s), rects, len }
    };
    match s.fold {
        0.0 => at(0.0),
        1.0 => at(1.0),
        t => {
            let (a, b) = (at(0.0), at(1.0));
            List {
                area: a.area.mix(b.area, t),
                rects: a.rects.iter().zip(&b.rects).map(|(a, b)| a.mix(*b, t)).collect(),
                len: mix(a.len, b.len, t),
            }
        }
    }
}

/// Keeps the scroll offset in range, and with `show` brings that tab into view.
pub fn clamp_scroll(app: &App, s: Shape, scroll: f32, show: Option<usize>) -> f32 {
    let List { area, rects, len } = list(app, s);
    let room = if s.face == Face::Top { area.w } else { area.h };
    let mut at = scroll;
    if let Some(r) = show.and_then(|i| rects.get(i)) {
        let (a, b) = if s.face == Face::Top { (r.x - area.x, r.right() - area.x) } else { (r.y - area.y, r.bottom() - area.y) };
        at = at.min(a).max(b - room);
    }
    at.clamp(0.0, (len - room).max(0.0))
}

/// The width of a tab across the top that isn't pinned.
pub fn tab_width(app: &App, s: Shape) -> f32 {
    let l = list(app, s);
    app.tabs.list.iter().zip(&l.rects).find(|(t, _)| !t.pinned).map_or(WIDEST, |(_, r)| r.w)
}

/// A tab under the pointer: where it was grabbed and where the pointer is.
pub struct Drag {
    pub id: u64,
    pub grab: (f32, f32),
    pub at: (f32, f32),
    /// Pulled out of its row: what letting go would do.
    pub out: Option<Over>,
}

/// Where a dragged tab is, in the list's coordinates before scrolling.
fn dragged(app: &App, d: &Drag, l: &List, s: Shape) -> Option<Rect> {
    let r = *l.rects.get(app.tabs.index(d.id)?)?;
    let (x, y) = (d.at.0 - d.grab.0, d.at.1 - d.grab.1);
    let end = |a: f32, len: f32, own: f32| a + (len - own).max(0.0);
    Some(match s.face {
        Face::Top => Rect { x: (x + app.scroll.x).clamp(l.area.x, end(l.area.x, l.len, r.w)), ..r },
        Face::Side => {
            let y = (y + app.scroll.x).clamp(l.area.y, end(l.area.y, l.len, r.h));
            // Pinned tabs also move sideways in their grid.
            let x = if r.w < 40.0 && s.fold < 0.5 { x.clamp(l.area.x, end(l.area.x, l.area.w, r.w)) } else { r.x };
            Rect { x, y, ..r }
        }
    })
}

/// The list position a dragged tab is over.
pub fn drop_index(app: &App, s: Shape, d: &Drag) -> Option<usize> {
    let l = list(app, s);
    let at = dragged(app, d, &l, s)?;
    let far = |r: &Rect| (r.x - at.x).powi(2) + (r.y - at.y).powi(2);
    l.rects.iter().enumerate().min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|(i, _)| i)
}

/// How fast the list scrolls under a tab dragged to its end, from -1 to 1.
pub fn drag_pull(app: &App, s: Shape, d: &Drag) -> f32 {
    let l = list(app, s);
    let (at, from, room) = if s.face == Face::Top { (d.at.0, l.area.x, l.area.w) } else { (d.at.1, l.area.y, l.area.h) };
    if l.len <= room {
        return 0.0;
    }
    const ZONE: f32 = 32.0;
    ((at - (from + room - ZONE)).max(0.0) - (from + ZONE - at).max(0.0)).clamp(-ZONE, ZONE) / ZONE
}

/// One whole frame. The peeking sidebar draws the same one into its own window.
pub fn draw(app: &App, c: &mut Canvas, s: Shape) {
    let open = 1.0 - s.fold;
    c.faded(open, |c| draw_field(app, c, field_rect(app, s.face, s.w), s.fold == 0.0));
    draw_tabs(app, c, s);
    tools(app, c, s);
    let line = app.theme.line;
    match s.face {
        Face::Top => c.fill(Rect::new(0.0, TOP - c.px, s.w, c.px), line),
        Face::Side => {
            // The one line between frame and page. It lights up where it can be dragged.
            c.fill(Rect::new(s.w + 1.0 - c.px, 0.0, c.px, s.h), line);
            let on = matches!(app.hover, Some((_, Act::Edge))) || app.press.as_ref().is_some_and(|p| p.act == Act::Edge);
            let hot = c.fx.on(Key::Hover, id(Act::Edge), on);
            if hot > 0.0 {
                c.fill(Rect::new(s.w - 1.0, 0.0, 2.0, s.h), app.theme.accent.alpha(hot));
            }
            c.node(Rect::new(s.w - 4.0, 0.0, 5.0, s.h), Act::Edge, Role::Text, "", false);
        }
    }
}

/// Whether there's a newer Wisp to show the arrow for.
pub fn upgrade(app: &App) -> bool {
    matches!(app.update, Update::Available(_) | Update::Loading(..) | Update::Ready(_))
}

/// The few buttons beside the field, or in the sidebar's first row and its two lower corners.
fn tools(app: &App, c: &mut Canvas, s: Shape) {
    let open = 1.0 - s.fold;
    let settled = s.fold == 0.0 || s.fold == 1.0;
    let at = |x: f32, y: f32| Rect::new(x, y, 28.0, 28.0);
    let arrow = c.fx.on(Key::Show, id(Act::Upgrade), upgrade(app));
    let (exts, split, downloads, arrow_at) = match s.face {
        Face::Top => {
            let (x, y) = (s.w - 8.0, STRIP + 1.0);
            (at(x - 58.0, y), at(x - 88.0, y), at(x - 28.0, y), at(x - 118.0, y))
        }
        Face::Side => {
            let to = |a: Rect, b: Rect| a.mix(b, s.fold);
            let low = s.h - 34.0;
            (to(at(38.0, 5.0), at(10.0, 8.0)), at(68.0, 5.0), to(at(s.w - 36.0, low), at(10.0, low)), to(at(8.0, low), at(10.0, low - 32.0)))
        }
    };
    if s.face == Face::Side {
        let (name, glyph) = if c.peek { ("Keep the sidebar open", '\u{E718}') } else { ("Hide the sidebar", '\u{E89F}') };
        c.faded(open, |c| tool(app, c, at(8.0, 5.0), Act::ToggleSidebar, name, glyph, open == 1.0));
    }
    tool(app, c, exts, Act::ExtMenu, "Extensions", '\u{EA86}', settled);
    let two = app.split_shown().is_some();
    let on = c.fx.on(Key::Select, id(Act::Split), two);
    c.faded(open, |c| {
        c.round(split, CORNER, app.theme.accent.alpha(0.18 * on));
        tool(app, c, split, Act::Split, if two { "Back to one page" } else { "Split screen" }, '\u{E89A}', open == 1.0);
    });
    tool(app, c, downloads, Act::Downloads, "Downloads", '\u{E896}', settled);
    let news = c.fx.on(Key::Show, id("downloads"), app.download_news);
    c.circle(downloads.right() - 5.0, downloads.y + 6.0, 3.0 * news, app.theme.accent);
    if arrow > 0.0 || upgrade(app) {
        c.faded(arrow.max(0.005), |c| {
            let (r, th) = (arrow_at, &app.theme);
            let hot = heat(app, c.fx, Act::Upgrade);
            c.round(r, CORNER, th.accent.alpha(0.16 + 0.12 * hot));
            let (x, y) = (r.x + 14.0, r.y + 14.0);
            let name = match &app.update {
                Update::Loading(v, p) => {
                    c.arc((x, y), 9.0, (0.0, 0.999), th.line, 2.0);
                    let p = c.fx.ease(Key::W, id("update"), (f32::from(*p) / 100.0).max(0.04));
                    c.arc((x, y), 9.0, (-0.25, p.min(0.999)), th.accent, 2.0);
                    format!("Getting Wisp {v}")
                }
                Update::Ready(v) => {
                    c.glyph('\u{E72C}', r, 13.0, th.accent);
                    format!("Restart to use Wisp {v}")
                }
                Update::Available(v) => {
                    c.glyph('\u{E74A}', r, 13.0, th.accent);
                    format!("Update to Wisp {v}")
                }
                _ => String::new(),
            };
            if settled && !name.is_empty() {
                c.node(r, Act::Upgrade, Role::Button, name, false);
            }
        });
    }
}

fn tool(app: &App, c: &mut Canvas, r: Rect, act: Act, name: &str, glyph: char, node: bool) {
    let hot = heat(app, c.fx, act);
    c.round(r, CORNER, app.theme.hover.alpha(hot));
    c.glyph(glyph, r, 13.0, app.theme.dim.mix(app.theme.text, hot));
    if node {
        c.node(r, act, Role::Button, name, false);
    }
}

/// What a tab looks like, also after it's closed and only still leaving.
#[derive(Clone)]
pub struct Look {
    pub id: u64,
    name: String,
    icon: Option<Rc<Icon>>,
    letter: String,
    badge: Badge,
    colour: bool,
    opacity: f32,
    audio: bool,
    pinned: bool,
}

impl Look {
    pub fn of(t: &Tab, selected: bool) -> Look {
        let site = if t.blank() { String::new() } else { crate::window::input::domain(t.url()).to_uppercase() };
        Look {
            id: t.id,
            name: t.name(),
            icon: t.icon.clone(),
            letter: site.chars().take(1).collect(),
            badge: badge_of(t, selected),
            colour: t.state.has_controller() || (selected && t.blank()),
            opacity: match t.state {
                State::Ghost | State::Crashed if !(selected && t.blank()) => 0.5,
                State::Warm => 0.8,
                _ => 1.0,
            },
            audio: t.audio && t.view.is_some(),
            pinned: t.pinned,
        }
    }
}

/// A closed tab on its way out, and the tab it stood behind.
pub struct Closing {
    pub look: Look,
    pub after: Option<u64>,
    pub since: std::time::Instant,
}

fn draw_tabs(app: &App, c: &mut Canvas, s: Shape) {
    let l = list(app, s);
    let top = s.face == Face::Top;
    let clip = if top { Rect { x: l.area.x, y: 0.0, w: l.area.w, h: STRIP } } else { l.area };
    let fx = c.fx;
    c.clip(clip);
    let scroll = app.scroll.x;
    let on_screen = |r: Rect| if top { Rect { x: r.x - scroll, ..r } } else { Rect { y: r.y - scroll, ..r } };
    let seen = |r: &Rect| r.right() > clip.x && r.x < clip.right() && r.bottom() > clip.y && r.y < clip.bottom();
    // Where the next tab starts, now and at the end of the movement. A new tab grows out of the
    // first, a closed one shrinks into the second, and so nothing ever overlaps or gapes.
    let start = if top { l.area.x } else { l.area.y };
    let (mut now, mut then) = (start, start);
    let leave = |c: &mut Canvas, after: Option<u64>, now: &mut f32, then: f32| {
        for x in app.closing.iter().filter(|x| x.after == after) {
            let i = x.look.id;
            let (Some(cx), Some(cy)) = (fx.hold(Key::X, i), fx.hold(Key::Y, i)) else { continue };
            let still = x.look.pinned && !top;
            let r = Rect {
                x: if top { fx.ease(Key::X, i, then) } else { cx },
                y: if top || still { cy } else { fx.ease(Key::Y, i, then) },
                w: if top { fx.ease(Key::W, i, 0.0) } else { fx.hold(Key::W, i).unwrap_or(0.0) },
                h: if top || still { fx.hold(Key::H, i).unwrap_or(0.0) } else { fx.ease(Key::H, i, 0.0) },
            };
            let show = fx.ease(Key::Show, i, 0.0);
            if !still {
                *now = if top { r.right() } else { r.bottom() };
            }
            if seen(&on_screen(r)) {
                c.faded(show, |c| draw_tab(app, c, &x.look, on_screen(r), (r.w, r.h), s, None));
            }
        }
    };
    leave(c, None, &mut now, then);
    let mut lifted = None;
    for (t, to) in app.tabs.list.iter().zip(&l.rects) {
        let grid = t.pinned && !top && s.fold < 0.5;
        let r = Rect {
            x: fx.ease_from(Key::X, t.id, to.x, if top { now } else { to.x }),
            y: fx.ease_from(Key::Y, t.id, to.y, if top || grid { to.y } else { now }),
            w: fx.ease_from(Key::W, t.id, to.w, if top { 0.0 } else { to.w }),
            h: fx.ease_from(Key::H, t.id, to.h, if top || grid { to.h } else { 0.0 }),
        };
        let show = fx.ease_from(Key::Show, t.id, 1.0, 0.0);
        if !grid {
            (now, then) = if top { (r.right(), to.right()) } else { (r.bottom(), to.y + ROW) };
        }
        match app.drag.as_ref().filter(|d| d.id == t.id && d.out.is_none()).and_then(|d| dragged(app, d, &l, s)) {
            Some(at) => {
                // Under the pointer, and from there into its place once let go.
                fx.put(Key::X, t.id, at.x);
                fx.put(Key::Y, t.id, at.y);
                lifted = Some((t, at));
            }
            None if seen(&on_screen(r)) => {
                let look = Look::of(t, app.is_shown(t.id));
                // Carried away, it leaves a faint one behind.
                let away = app.drag.as_ref().is_some_and(|d| d.id == t.id);
                let show = show * fx.ease(Key::Show, id((t.id, "away")), if away { 0.35 } else { 1.0 });
                c.faded(show.max(0.005), |c| draw_tab(app, c, &look, on_screen(r), (to.w, to.h), s, Some(t)));
            }
            None => {}
        }
        leave(c, Some(t.id), &mut now, then);
    }
    if let Some((t, r)) = lifted {
        let r = on_screen(r);
        c.round(c.snap_rect(tab_body(r, s.face)), CORNER, app.theme.frame);
        draw_tab(app, c, &Look::of(t, true), r, (r.w, r.h), s, Some(t));
    }
    c.unclip();
    let r = if top {
        Rect::new(l.area.x + l.len.min(l.area.w) + 4.0, 8.0, 28.0, 28.0)
    } else {
        Rect::new(l.area.x, l.area.y + l.len.min(l.area.h), l.area.w, ROW - 2.0)
    };
    let k = id(Act::NewTab);
    let r = Rect { x: fx.ease(Key::X, k, r.x), y: fx.ease(Key::Y, k, r.y), ..r };
    let hot = heat(app, fx, Act::NewTab);
    let col = app.theme.dim.mix(app.theme.text, hot);
    c.round(r, CORNER, app.theme.hover.alpha(hot));
    let icon = Rect::new(mix(r.x + 10.0, r.x + (r.w - 16.0) / 2.0, if top { 1.0 } else { s.fold }), r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
    c.glyph('\u{E710}', icon, 11.0, col);
    if !top {
        c.faded(1.0 - s.fold, |c| c.text("New tab", Rect::new(icon.right() + 10.0, r.y, (r.w - 44.0).max(0.0), r.h), TITLE, col));
    }
    c.node(r, Act::NewTab, Role::Button, "New tab", false);
}

fn tab_body(r: Rect, f: Face) -> Rect {
    if f == Face::Top {
        Rect { x: r.x + 1.0, w: (r.w - 2.0).max(0.0), h: r.h - 4.0, ..r }
    } else {
        r
    }
}

/// Draws a tab at `r`; `full` is the size it's growing or settling to. A tab that's leaving has no
/// `Tab` any more and can't be clicked.
fn draw_tab(app: &App, c: &mut Canvas, l: &Look, r: Rect, full: (f32, f32), s: Shape, tab: Option<&Tab>) {
    let (th, fx) = (&app.theme, c.fx);
    let selected = tab.is_some_and(|t| t.id == app.tabs.active);
    let hover = tab.is_some() && matches!(app.hover, Some((_, Act::Tab(i) | Act::CloseTab(i))) if i == l.id);
    // Scrolled into view: it was like this all along.
    fx.jump.set(!fx.has(Key::Opacity, l.id));
    let sel = fx.on(Key::Select, l.id, selected);
    let hov = fx.on(Key::Hover, l.id, hover);
    let body = c.snap_rect(tab_body(r, s.face));
    if hov > 0.0 && sel < 1.0 {
        c.round(body, CORNER, th.hover.alpha(hov * (1.0 - sel)));
    }
    // The other of two pages side by side.
    let pair = fx.on(Key::Select, id((l.id, "pair")), !selected && tab.is_some_and(|t| app.is_shown(t.id)));
    c.round(body, CORNER, th.selected.alpha(0.55 * pair * (1.0 - sel)));
    if sel > 0.0 {
        c.round(body, CORNER, th.selected.alpha(sel));
        // The marker sits on the tab's edge, in the accent colour, and grows from its middle.
        let bar = match s.face {
            Face::Top => {
                let w = (body.w - 16.0).max(0.0) * sel;
                Rect::new(body.x + (body.w - w) / 2.0, body.bottom() - 2.0, w, 2.0)
            }
            Face::Side => {
                let h = (body.h - 16.0).max(0.0) * sel;
                Rect::new(body.x, body.y + (body.h - h) / 2.0, 3.0, h)
            }
        };
        c.round(bar, 1.0, th.accent.alpha(sel));
    }
    // While it's smaller than its content, the content is cut off at its edge.
    let cut = r.w < full.0 - 0.5 || r.h < full.1 - 0.5;
    if cut {
        c.clip(body);
    }
    // Icon alone in a narrow tab, icon and title in a wide one.
    let mut wide = fx.ease(Key::Wide, l.id, if full.0 < 60.0 { 0.0 } else { 1.0 });
    if s.fold > 0.0 && s.fold < 1.0 && !l.pinned {
        // Folding has its own pace.
        wide = 1.0 - s.fold;
        fx.put(Key::Wide, l.id, wide);
    }
    let y = body.y + (body.h - 16.0) / 2.0;
    let icon = Rect::new(mix(r.x + (r.w - 18.0) / 2.0, r.x + 10.0, wide), mix(y - 1.0, y, wide), 16.0, 16.0);
    let icon = Rect { x: c.snap(icon.x), y: c.snap(icon.y), ..icon };
    draw_icon(app, c, l, icon);
    badges(app, c, l.id, l.badge, icon);
    let audio = fx.on(Key::Show, id((l.id, "audio")), l.audio);
    c.faded(audio * (1.0 - wide), |c| c.glyph('\u{E767}', Rect::new(icon.right() - 5.0, icon.y - 6.0, 10.0, 10.0), 8.0, th.text));
    // Close button, speaker and title share the rest from the right.
    let mut right = r.right() - 8.0;
    let cross = fx.on(Key::Show, id((l.id, "close")), hover && wide > 0.5);
    let x = Rect::new(right - 18.0, body.y + (body.h - 20.0) / 2.0, 20.0, 20.0);
    if cross > 0.0 {
        let hot = fx.on(Key::Hover, id((l.id, "close")), app.hover.is_some_and(|h| h.1 == Act::CloseTab(l.id)));
        c.faded(cross * wide, |c| {
            c.round(x, 4.0, th.hover.alpha(hot));
            c.glyph('\u{E8BB}', x, 8.0, th.dim.mix(th.text, hot));
        });
        right -= 22.0 * cross;
    }
    c.faded(audio * wide, |c| c.glyph('\u{E767}', Rect::new(right - 14.0, body.y, 14.0, body.h), 11.0, th.dim));
    right -= 18.0 * audio;
    let opacity = fx.ease(Key::Opacity, l.id, l.opacity);
    let left = icon.right() + 10.0;
    let room = Rect::new(left, body.y, (right - left).max(0.0), body.h);
    c.faded(wide * opacity, |c| {
        swapped(c, id((l.id, "name")), &l.name, |c, s| {
            // From normal to bold as it's selected.
            c.faded(1.0 - sel, |c| c.text(s, room, TITLE, th.text));
            c.faded(sel, |c| c.text(s, room, TITLE.bold(true), th.text));
        });
    });
    if cut {
        c.unclip();
    }
    fx.jump.set(false);
    if let Some(t) = tab {
        c.node(r, Act::Tab(t.id), Role::Tab, format!("{}, {}", l.name, describe(app, t)), selected);
        if hover && wide > 0.5 {
            c.node(x, Act::CloseTab(t.id), Role::Button, format!("Close {}", l.name), false);
        }
    }
}

/// Draws a text, fading over from what it said before.
fn swapped(c: &mut Canvas, key: u64, now: &str, mut draw: impl FnMut(&mut Canvas, &str)) {
    match c.fx.swap(key, now) {
        Some((old, t)) => {
            c.faded(1.0 - t, |c| draw(c, &old));
            c.faded(t, |c| draw(c, now));
        }
        None => draw(c, now),
    }
}

pub fn draw_icon(app: &App, c: &mut Canvas, l: &Look, r: Rect) {
    let col = c.fx.ease(Key::Colour, l.id, if l.colour { 1.0 } else { 0.0 });
    let pic = c.fx.ease(Key::Picture, l.id, if l.icon.is_some() { 1.0 } else { 0.0 });
    // A black icon in the dark theme, or a white one in the light theme, gets a tile to stand on.
    let faint = l.icon.as_ref().is_some_and(|i| i.faint[usize::from(app.theme.dark)]);
    let tile = c.fx.ease(Key::Tile, l.id, if faint { 1.0 } else { 0.0 });
    if let Some(i) = &l.icon {
        c.faded(tile * pic * mix(0.6, 0.88, col), |c| c.tile(r, app.theme.text));
        let d = c.snap(1.5) * tile;
        let r = Rect::new(r.x + d, r.y + d, r.w - 2.0 * d, r.h - 2.0 * d);
        for (grey, a) in [(true, 0.75 * (1.0 - col)), (false, col)] {
            if a > 0.004 {
                c.icon(i, r, grey, a * pic);
            }
        }
    }
    // No favicon: the first letter of the site, or the logo on an empty tab.
    c.faded((1.0 - pic) * mix(0.6, 1.0, col), |c| {
        if l.letter.is_empty() {
            return super::stage::logo(c, r, 0.0, app.theme.text);
        }
        c.tile(r, app.theme.line);
        c.text(&l.letter, r, Font { size: 10.0, ..TITLE }.align(Align::Center).bold(true), app.theme.text);
    });
}

/// The badge shapes. Shape and opacity carry the meaning; colour only adds to it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Badge {
    /// Solid disc.
    Live,
    /// Two short bars.
    Paused,
    /// Hollow dashed ring.
    Unloaded,
    /// The same ring, turning.
    Reviving,
    /// Exclamation mark.
    Crashed,
}

pub fn badge_of(t: &Tab, selected: bool) -> Badge {
    match t.state {
        _ if selected && t.blank() => Badge::Live,
        State::Live | State::WarmAudio => Badge::Live,
        State::Warm => Badge::Paused,
        State::Ghost => Badge::Unloaded,
        State::Reviving => Badge::Reviving,
        State::Crashed => Badge::Crashed,
    }
}

/// The badge of a tab, fading over from the one before.
pub fn badges(app: &App, c: &mut Canvas, tab: u64, b: Badge, icon: Rect) {
    for k in [Badge::Live, Badge::Paused, Badge::Unloaded, Badge::Reviving, Badge::Crashed] {
        let a = c.fx.on(Key::Badge(k as u8), tab, k == b);
        c.faded(a, |c| badge(app, c, k, icon, if k == Badge::Reviving { app.spin } else { 0.0 }));
    }
}

/// Draws a badge on the lower-right corner of a favicon.
pub fn badge(app: &App, c: &Canvas, b: Badge, icon: Rect, spin: f32) {
    let th = &app.theme;
    let (x, y) = (icon.right(), icon.bottom());
    match b {
        Badge::Live => c.circle(x, y, 4.0, th.live),
        Badge::Paused => {
            c.fill(Rect::new(x - 3.5, y - 4.0, 2.5, 8.0), th.paused);
            c.fill(Rect::new(x + 1.0, y - 4.0, 2.5, 8.0), th.paused);
        }
        Badge::Unloaded | Badge::Reviving => {
            let col = if b == Badge::Reviving { th.accent } else { th.text.alpha(0.75) };
            for i in 0..5 {
                c.arc((x, y), 3.8, (spin + i as f32 / 5.0, 0.115), col, 1.5);
            }
        }
        Badge::Crashed => {
            c.fill(Rect::new(x - 1.0, y - 4.5, 2.0, 5.5), th.warn);
            c.fill(Rect::new(x - 1.0, y + 2.5, 2.0, 2.0), th.warn);
        }
    }
}

/// The state in words, with its cost. Used by tooltips and screen readers.
pub fn describe(app: &App, t: &Tab) -> String {
    let mb = || match t.memory {
        Some((m, true)) => format!(", {m} MB shared with other tabs of the site"),
        Some((m, false)) => format!(", {m} MB"),
        None => String::new(),
    };
    match t.state {
        _ if t.blank() => "Empty, uses no memory".into(),
        State::Live => format!("Live{}", mb()),
        State::WarmAudio => {
            let why = if t.audio {
                "playing audio"
            } else if t.keep_alive {
                "Keep alive"
            } else if t.site_kept() {
                "never unloads"
            } else {
                "still busy"
            };
            format!("Live in the background ({why}){}", mb())
        }
        State::Warm => match (app.settings.unload_after, t.left) {
            (UnloadAfter::Never, _) | (_, None) => "Paused".into(),
            (u, Some(at)) => format!("Paused, will unload in {} s", u.remaining(at.elapsed()).map_or(0, |d| d.as_secs_f32().ceil() as u64)),
        },
        State::Ghost => "Unloaded, uses no memory, click to reload".into(),
        State::Reviving => "Reviving".into(),
        State::Crashed => "Crashed, uses no memory, click to reload".into(),
    }
}

/// How strongly something is highlighted, on its way in or out.
fn heat(app: &App, fx: &Table, act: Act) -> f32 {
    fx.on(Key::Hover, id(act), app.hover.is_some_and(|h| h.1 == act))
}

/// Where the window's buttons are, in a window `w` wide.
pub fn buttons_rect(w: f32) -> Rect {
    Rect::new(w - 3.0 * BUTTON, 0.0, 3.0 * BUTTON, BUTTON_H)
}

/// The window's buttons, on a canvas of their own. `edge` is how much of the line towards the page
/// shows, for when the page goes up to the top.
pub fn window_buttons(app: &App, c: &mut Canvas, edge: f32) {
    let max = if app.maximized { '\u{E923}' } else { '\u{E922}' };
    let list = [
        (Act::Minimize, '\u{E921}', "Minimize"),
        (Act::Maximize, max, if app.maximized { "Restore" } else { "Maximize" }),
        (Act::CloseWindow, '\u{E8BB}', "Close window"),
    ];
    for (i, (act, glyph, name)) in list.into_iter().enumerate() {
        let r = Rect::new(i as f32 * BUTTON, 0.0, BUTTON, BUTTON_H);
        let hot = heat(app, c.fx, act);
        let red = act == Act::CloseWindow;
        if hot > 0.0 {
            c.fill(c.snap_rect(r), if red { Col(0xc42b1c, hot) } else { app.theme.hover.alpha(hot) });
        }
        c.glyph(glyph, r, 10.0, if red { app.theme.text.mix(Col(0xffffff, 1.0), hot) } else { app.theme.text });
        c.node(r, act, Role::Button, name, false);
    }
    c.fill(Rect::new(0.0, 0.0, c.px, c.h), app.theme.line.alpha(edge));
    c.fill(Rect::new(c.px, c.h - c.px, c.w - c.px, c.px), app.theme.line.alpha(edge));
}

pub fn field_rect(app: &App, f: Face, w: f32) -> Rect {
    match f {
        // Beside it: split, extensions, downloads, and the arrow if there's an update.
        Face::Top => Rect::new(8.0, STRIP, w - 16.0 - if upgrade(app) { 124.0 } else { 94.0 }, FIELD_ROW - 6.0),
        _ => Rect::new(8.0, 40.0, w - 16.0, 32.0),
    }
}

/// What's inside the field, from left to right. Only what's needed right now is there.
pub struct FieldLayout {
    pub back: Option<Rect>,
    pub forward: Option<Rect>,
    pub reload: Option<Rect>,
    pub text: Rect,
    pub shield: Option<Rect>,
    pub key: Option<Rect>,
    pub lite: Option<Rect>,
    pub memory: Rect,
    pub memory_text: String,
}

pub fn field_layout(app: &App, r: Rect) -> FieldLayout {
    let t = app.tabs.current();
    let wide = r.w > 400.0;
    let mut x = r.x + 2.0;
    let mut left = |on: bool| {
        on.then(|| {
            let b = Rect::new(x, r.y + 2.0, 26.0, r.h - 4.0);
            x += 26.0;
            b
        })
    };
    let back = left(t.is_some_and(|t| t.nav.can_back()));
    let forward = left(t.is_some_and(|t| t.nav.can_forward()));
    let reload = left(t.is_some_and(|t| !t.blank()));
    let mut end = r.right() - 3.0;
    let mut right = |w: f32| {
        end -= w;
        Rect::new(end, r.y + 3.0, w - 2.0, r.h - 6.0)
    };
    let total = app.shown_mb;
    let memory_text = match app.settings.budget_mb {
        Some(b) if wide => format!("{total} / {b} MB"),
        _ => format!("{total} MB"),
    };
    let memory = right(app.gfx.measure(&memory_text, SMALL, 400.0).0 + 16.0);
    let lite_on = t.is_some_and(|t| t.lite && !t.blank());
    let over = app.hover.is_some_and(|h| matches!(h.1, Act::Field | Act::Back | Act::Forward | Act::Reload | Act::Shield | Act::Lite | Act::Key | Act::Memory));
    let hovered = over && t.is_some_and(|t| !t.blank()) && !app.editing;
    let lite = (lite_on || hovered).then(|| right(36.0));
    let blocked = t.map_or(0, |t| t.blocked);
    let allowed = app.site_allowed();
    let shield = (blocked > 0 || allowed || hovered).then(|| right(if allowed { 24.0 } else { 24.0 + 7.0 * blocked.to_string().len() as f32 }));
    let key = t.is_some_and(|t| t.keys > 0 && !t.blank()).then(|| right(26.0));
    let text = Rect::new(x + 8.0, r.y + 2.0, (end - x - 12.0).max(10.0), r.h - 4.0);
    FieldLayout { back, forward, reload, text, shield, key, lite, memory, memory_text }
}

const SMALL: Font = Font { size: 11.0, ..TITLE };

/// Something in the field that comes and goes: where it is now, and how much of it shows.
fn slot(fx: &Table, act: Act, r: Option<Rect>) -> Option<(Rect, f32)> {
    let k = id((act, "slot"));
    let show = fx.on(Key::Show, k, r.is_some());
    let (x, w) = match r {
        Some(r) => (fx.ease(Key::X, k, r.x), fx.ease(Key::W, k, r.w)),
        None => (fx.hold(Key::X, k)?, fx.hold(Key::W, k)?),
    };
    let y = r.map_or_else(|| fx.hold(Key::Y, k), |r| Some(fx.ease(Key::Y, k, r.y)))?;
    let h = r.map_or_else(|| fx.hold(Key::H, k), |r| Some(fx.ease(Key::H, k, r.h)))?;
    (show > 0.0 || r.is_some()).then_some((Rect { x, y, w, h }, show.max(0.005)))
}

/// The address field. Without `nodes` it's only a picture, fading while the sidebar folds.
fn draw_field(app: &App, c: &mut Canvas, r: Rect, nodes: bool) {
    let (th, fx) = (&app.theme, c.fx);
    c.round(r, CORNER, th.field);
    let here = app.editing && !app.home;
    let edit = fx.on(Key::Select, id(Act::Field), here);
    if edit > 0.0 {
        c.outline(r, CORNER, th.accent.alpha(edit), 1.5);
    }
    let l = field_layout(app, r);
    let t = app.tabs.current();
    let url = t.map_or("", Tab::url);
    if nodes {
        let name = if url.is_empty() { "Address and search".into() } else { format!("Address and search, {url}") };
        c.node(l.text, Act::Field, Role::Field, name, false);
    }
    let k = id(Act::Field);
    let x = fx.ease(Key::X, k, l.text.x);
    let end = x.max(fx.ease(Key::W, k, l.text.right()));
    let text = Rect { x, w: end - x, ..l.text };
    if here {
        // Under the EDIT, for when that isn't there: while the frame moves, and until Windows shows it.
        c.text(&app.typed, text, FIELD, th.text);
    } else {
        let blank = t.is_none_or(Tab::blank);
        let shown = if blank { "Search or type an address".into() } else { crate::window::input::domain(url) };
        swapped(c, k, &shown, |c, s| c.text(s, text, FIELD, if blank { th.dim } else { th.text }));
    }
    let busy = fx.ease(Key::Swap, id(Act::Reload), if app.busy() { 1.0 } else { 0.0 });
    for (b, act, name, glyph) in [
        (l.back, Act::Back, "Back", '\u{E72B}'),
        (l.forward, Act::Forward, "Forward", '\u{E72A}'),
        (l.reload, Act::Reload, if app.busy() { "Stop" } else { "Reload" }, '\u{E72C}'),
    ] {
        let Some((at, show)) = slot(fx, act, b) else { continue };
        c.faded(show, |c| {
            let hot = heat(app, fx, act);
            c.round(at, CORNER, th.hover.alpha(hot));
            if act == Act::Reload {
                c.glyph('\u{E711}', at, 12.0, th.text.alpha(busy));
                c.glyph(glyph, at, 12.0, th.text.alpha(1.0 - busy));
            } else {
                c.glyph(glyph, at, 12.0, th.text);
            }
            if nodes && b.is_some() {
                c.node(at, act, Role::Button, name, false);
            }
        });
    }
    let chip = |c: &Canvas, r: Rect, act: Act, on: bool| {
        let on = fx.on(Key::Select, id(act), on);
        c.round(r, 4.0, th.accent.alpha(0.18 * on));
        c.round(r, 4.0, th.hover.alpha(heat(app, fx, act)));
    };
    if let Some((s, show)) = slot(fx, Act::Shield, l.shield) {
        c.faded(show, |c| {
            chip(c, s, Act::Shield, false);
            let n = t.map_or(0, |t| t.blocked);
            let allowed = app.site_allowed();
            let off = fx.ease(Key::Opacity, id(Act::Shield), if allowed { 1.0 } else { 0.0 });
            c.glyph('\u{EA18}', Rect::new(s.x + 3.0, s.y, 14.0, s.h), 12.0, th.text.mix(th.dim, off));
            if off > 0.0 {
                // Blocking is off here: strike the shield through.
                c.line(s.x + 4.0, s.y + s.h - 5.0, s.x + 4.0 + 12.0 * off, s.y + s.h - 5.0 - (s.h - 10.0) * off, th.text, 1.5);
            }
            if !allowed {
                c.text(&n.to_string(), Rect::new(s.x + 19.0, s.y, s.w - 19.0, s.h), SMALL, th.text.alpha(1.0 - off));
            }
            if nodes && l.shield.is_some() {
                let name = if allowed {
                    "Blocking is off on this site, click to turn it on".into()
                } else {
                    format!("{n} requests blocked, click to allow everything on this site")
                };
                c.node(s, Act::Shield, Role::Button, name, !allowed);
            }
        });
    }
    if let Some((s, show)) = slot(fx, Act::Key, l.key) {
        c.faded(show, |c| {
            chip(c, s, Act::Key, false);
            c.glyph('\u{E8D7}', s, 12.0, th.text);
            if nodes && l.key.is_some() {
                c.node(s, Act::Key, Role::Button, "Saved sign-ins for this site", false);
            }
        });
    }
    if let Some((s, show)) = slot(fx, Act::Lite, l.lite) {
        c.faded(show, |c| {
            let on = t.is_some_and(|t| t.lite);
            chip(c, s, Act::Lite, on);
            c.text("Lite", s, SMALL.align(Align::Center), if on { th.text } else { th.dim });
            if nodes && l.lite.is_some() {
                c.node(s, Act::Lite, Role::Button, if on { "Lite mode is on, scripts are off on this site" } else { "Turn on Lite mode for this site" }, on);
            }
        });
    }
    let over = crate::budget::policy::over_budget(app.sample.total_mb(), app.settings.budget_mb);
    chip(c, l.memory, Act::Memory, false);
    c.text(&l.memory_text, l.memory, SMALL.align(Align::Center), if over { th.warn } else { th.dim });
    if nodes {
        c.node(l.memory, Act::Memory, Role::Button, format!("Wisp uses {} MB, click for details", app.shown_mb), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_tabs_shrink_evenly_down_to_the_icon() {
        let s = Shape { face: Face::Top, w: 990.0, h: TOP, fold: 0.0 };
        assert_eq!(tab_area(s).w, 806.0);
        let rects = |p: &[bool]| tab_rects(p, s, None);
        let (r, len) = rects(&[false; 2]);
        assert_eq!((r[0].w, len), (WIDEST, 2.0 * WIDEST));
        let (r, len) = rects(&[false; 10]);
        assert!((r[9].w - 80.6).abs() < 0.01 && (len - 806.0).abs() < 0.01);
        let (r, len) = rects(&[false; 50]);
        assert_eq!((r[0].w, len), (NARROWEST, 50.0 * NARROWEST));
        let (r, _) = rects(&[true, false, false]);
        assert_eq!((r[0].w, r[1].x), (NARROWEST, 8.0 + NARROWEST));
        // Held while the pointer closes tabs, so the next close button lands under it.
        assert_eq!(tab_rects(&[false; 9], s, Some(80.0)).0[0].w, 80.0);
    }

    #[test]
    fn side_tabs_stack_below_the_pinned_grid() {
        let s = Shape { face: Face::Side, w: 240.0, h: 600.0, fold: 0.0 };
        let (r, len) = tab_rects(&[true, true, false, false], s, None);
        assert_eq!(r[0].y, r[1].y);
        assert!(r[2].y > r[0].bottom() && r[3].y > r[2].bottom());
        assert!(len > 3.0 * ROW);
        assert_eq!(r[2].w, 224.0);
        let (r, _) = tab_rects(&[true, false], Shape { fold: 1.0, ..s }, None);
        assert_eq!((r[0].w, r[1].y - r[0].y), (36.0, ROW));
    }
}
