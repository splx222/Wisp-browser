//! The small windows over the page: hover card, tab finder and debug overlay. Each is an owned
//! popup, because the WebView covers anything the main window draws in its area.
#![forbid(unsafe_code)]

use super::anim::{id, Key};
use super::chrome::{badge_of, badges, describe, draw_icon, Look};
use super::gfx::{Align, Canvas, Font, TITLE};
use super::theme::Col;
use super::{Act, Rect, Role};
use crate::tabs::Tab;
use crate::window::app::App;

pub const CARD_W: f32 = 260.0;
const PAD: f32 = 10.0;
pub const FINDER_W: f32 = 480.0;
const FINDER_ROW: f32 = 34.0;
pub const FINDER_MAX: usize = 9;
pub const DEBUG_W: f32 = 420.0;
const LINE: f32 = 18.0;

/// What the hover card says about something.
pub struct CardText {
    pub title: String,
    pub detail: String,
    pub thumb: Option<super::wic::Pixels>,
}

pub fn card_height(app: &App, t: &CardText) -> f32 {
    let w = CARD_W - 2.0 * PAD;
    let mut h = PAD * 2.0 + app.gfx.measure(&t.detail, TITLE.wrap(), w).1;
    if !t.title.is_empty() {
        h += 18.0;
    }
    if t.thumb.is_some() {
        h += thumb_h() + 8.0;
    }
    h.ceil()
}
fn thumb_h() -> f32 {
    ((CARD_W - 2.0 * PAD) * 0.6).round()
}

pub fn draw_card(app: &App, c: &mut Canvas, t: &CardText) {
    let th = &app.theme;
    frame(app, c, c.h);
    let w = c.w - 2.0 * PAD;
    let mut y = PAD;
    if let Some(p) = &t.thumb {
        let r = Rect::new(PAD, y, w, thumb_h());
        c.fill(r, th.line);
        c.picture(p, r);
        y += thumb_h() + 8.0;
    }
    if !t.title.is_empty() {
        c.text(&t.title, Rect::new(PAD, y - 2.0, w, 18.0), TITLE.bold(true), th.text);
        y += 18.0;
    }
    c.text(&t.detail, Rect::new(PAD, y, w, c.h - y), TITLE.wrap(), th.dim);
    c.node(Rect::new(0.0, 0.0, c.w, c.h), Act::Text(0), Role::Text, format!("{} {}", t.title, t.detail), false);
}

/// The body of a popup and the hairline round it. Outside of it the window is see-through.
fn frame(app: &App, c: &Canvas, h: f32) {
    let r = Rect::new(0.0, 0.0, c.w, c.snap(h));
    c.round(r, 6.0, app.theme.panel);
    c.outline(r, 6.0, app.theme.edge(), c.px);
}

/// Tabs matching the finder's text, by title or domain. Most recently used first.
pub fn find<'a>(app: &'a App, typed: &str) -> Vec<&'a Tab> {
    let words: Vec<String> = typed.to_lowercase().split_whitespace().map(str::to_string).collect();
    let mut v: Vec<&Tab> = app
        .tabs
        .list
        .iter()
        .filter(|t| {
            let hay = format!("{} {}", t.name().to_lowercase(), crate::window::input::domain(t.url()).to_lowercase());
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.last_used));
    // The current tab is where you already are, so it goes last.
    v.sort_by_key(|t| t.id == app.tabs.active);
    v
}

pub fn finder_height(rows: usize) -> f32 {
    52.0 + rows.clamp(1, FINDER_MAX) as f32 * FINDER_ROW + 6.0
}
pub fn finder_edit(w: f32) -> Rect {
    Rect::new(16.0, 14.0, w - 32.0, 22.0)
}

pub fn draw_finder(app: &App, c: &mut Canvas, typed: &str, picked: usize) {
    let (th, fx) = (&app.theme, c.fx);
    let found = find(app, typed);
    let tall = fx.ease(Key::H, id("finder"), finder_height(found.len()));
    frame(app, c, tall);
    c.round(Rect::new(8.0, 8.0, c.w - 16.0, 34.0), 6.0, th.field);
    c.clip(Rect::new(0.0, 0.0, c.w, tall - 1.0));
    // Under the EDIT, for when that isn't there: while the finder fades in and out.
    c.text(typed, finder_edit(c.w), super::gfx::FIELD, th.text);
    if found.is_empty() {
        c.text("No open tab matches", Rect::new(16.0, 52.0, c.w - 32.0, FINDER_ROW), TITLE, th.dim);
    }
    for (i, t) in found.iter().take(FINDER_MAX).enumerate() {
        let y = 50.0 + i as f32 * FINDER_ROW;
        let r = Rect::new(8.0, fx.ease(Key::Y, t.id, y), c.w - 16.0, FINDER_ROW - 2.0);
        let show = fx.ease_from(Key::Show, t.id, 1.0, 0.0);
        let hot = fx.on(Key::Hover, t.id, i != picked && app.hover.is_some_and(|h| h.1 == Act::Tab(t.id)));
        c.round(r, 6.0, th.hover.alpha(hot));
        if i == picked {
            // One highlight that glides from row to row.
            let r = Rect { y: fx.ease(Key::Y, id("picked"), y), ..r };
            c.round(r, 6.0, th.selected);
            c.round(Rect::new(r.x, r.y + 8.0, 3.0, r.h - 16.0), 1.0, th.accent);
        }
        c.faded(show.max(0.005), |c| {
        let icon = Rect::new(r.x + 12.0, r.y + 7.0, 16.0, 16.0);
        draw_icon(app, c, &Look::of(t, t.id == app.tabs.active), icon);
        badges(app, c, t.id, badge_of(t, t.id == app.tabs.active), icon);
        let site = crate::window::input::domain(t.url());
        c.text(&t.name(), Rect::new(r.x + 42.0, r.y, r.w * 0.6 - 42.0, r.h), TITLE.bold(i == picked), th.text);
        c.text(&site, Rect::new(r.x + r.w * 0.6 + 8.0, r.y, r.w * 0.4 - 18.0, r.h), TITLE.align(Align::Right), th.dim);
        c.node(r, Act::Tab(t.id), Role::Choice, format!("{}, {site}, {}", t.name(), describe(app, t)), i == picked);
        });
    }
    c.unclip();
}

pub fn debug_height(app: &App) -> f32 {
    let rows = app.sample.web.len() + app.tabs.list.len().min(24) + 3;
    (rows as f32 * LINE + 2.0 * PAD).min(app.page.h - 16.0)
}

/// Every process and every tab, with the numbers the acceptance checks are read from.
pub fn draw_debug(app: &App, c: &mut Canvas) {
    let th = &app.theme;
    frame(app, c, c.h);
    let mono = Font { size: 11.0, ..TITLE };
    let mut y = PAD;
    let mut n = 0;
    let mut row = |c: &mut Canvas, a: &str, b: &str, v: &str, bold: bool| {
        let f = mono.bold(bold);
        let col = if bold { th.text } else { th.dim };
        c.text(a, Rect::new(PAD, y, 90.0, LINE), f, col);
        c.text(b, Rect::new(PAD + 94.0, y, c.w - 2.0 * PAD - 94.0 - 80.0, LINE), f, col);
        c.text(v, Rect::new(c.w - PAD - 80.0, y, 80.0, LINE), f.align(Align::Right), col);
        c.node(Rect::new(PAD, y, c.w - 2.0 * PAD, LINE), Act::Text(n), Role::Text, format!("{a} {b} {v}"), false);
        y += LINE;
        n += 1;
    };
    let mb = |kb: u64| format!("{:.1} MB", kb as f64 / 1024.0);
    let budget = app.settings.budget_mb.map_or("Off".into(), |b| format!("{b} MB"));
    row(c, "Total", &format!("budget {budget}"), &format!("{} MB", app.sample.total_mb()), true);
    row(c, "Wisp", "this process", &mb(app.sample.own_kb), false);
    for p in &app.sample.web {
        let pages: Vec<String> = app
            .tabs
            .list
            .iter()
            .filter(|t| t.view.is_some() && t.frame.is_some_and(|f| p.info.frames.contains(&f)))
            .map(|t| crate::window::input::domain(t.url()))
            .collect();
        let what = match (p.info.kind, pages.is_empty()) {
            ("Renderer", true) if p.info.frames.is_empty() => "serves no page".into(),
            ("Renderer", true) => "another window".into(),
            _ => pages.join(", "),
        };
        row(c, p.info.kind, &format!("{} {what}", p.info.pid), &mb(p.kb), false);
    }
    let live = app.tabs.list.iter().filter(|t| t.state.has_controller()).count();
    row(c, "Tabs", &format!("{} open, {live} with a page in memory", app.tabs.list.len()), "", true);
    for t in &app.tabs.list {
        let v = t.memory.map_or(String::new(), |(m, shared)| format!("{m} MB{}", if shared { " shared" } else { "" }));
        row(c, t.state.label(), &t.name(), &v, false);
    }
}

// ---- a tab that's being carried ----

pub const CARRY: (f32, f32) = (220.0, 46.0);

pub fn draw_carry(app: &App, c: &mut Canvas) {
    frame(app, c, c.h);
    let Some((d, t)) = app.drag.as_ref().and_then(|d| Some((d, app.tabs.get(d.id)?))) else { return };
    let says = d.out.map_or("", |o| o.says());
    let icon = Rect::new(14.0, (c.h - 16.0) / 2.0, 16.0, 16.0);
    let seen = app.is_shown(t.id);
    draw_icon(app, c, &Look::of(t, seen), icon);
    badges(app, c, t.id, badge_of(t, seen), icon);
    let y = if says.is_empty() { (c.h - 18.0) / 2.0 } else { 5.0 };
    let y = c.fx.ease(Key::Y, id("title"), y);
    c.text(&t.name(), Rect::new(42.0, y, c.w - 54.0, 18.0), TITLE, app.theme.text);
    c.text(says, Rect::new(42.0, 23.0, c.w - 54.0, 17.0), Font { size: 11.0, ..TITLE }, app.theme.dim);
}

// ---- the list of extensions ----

pub const EXTS_W: f32 = 320.0;
const EXT_ROW: f32 = 46.0;

pub fn exts_height(app: &App) -> f32 {
    let n = app.extensions.len();
    44.0 + if n == 0 { 44.0 } else { n.min(9) as f32 * EXT_ROW } + 48.0
}

/// A switch, its knob gliding from one side to the other.
pub fn switch(app: &App, c: &mut Canvas, r: Rect, act: Act, name: &str, on: bool) {
    let th = &app.theme;
    let k = c.fx.on(Key::Select, id(act), on);
    let hot = c.fx.on(Key::Hover, id(act), app.hover.is_some_and(|h| h.1 == act));
    let b = Rect::new(r.x, r.y + (r.h - 18.0) / 2.0, 34.0, 18.0);
    c.round(b, 9.0, th.text.alpha(0.14 + 0.06 * hot).mix(th.accent, k));
    c.circle(b.x + 9.0 + 16.0 * k, b.y + 9.0, 5.5 + 0.5 * hot, th.dim.mix(th.panel, k));
    c.node(b, act, Role::Choice, name, on);
}

pub fn draw_exts(app: &App, c: &mut Canvas) {
    let th = &app.theme;
    let tall = c.fx.ease(Key::H, id("exts"), exts_height(app));
    frame(app, c, tall);
    c.clip(Rect::new(0.0, 0.0, c.w, tall - 1.0));
    c.text("Extensions", Rect::new(16.0, 12.0, 200.0, 22.0), super::gfx::FIELD, th.text);
    let small = Font { size: 11.0, ..TITLE };
    if app.extensions.is_empty() {
        c.text("None yet. The Chrome Web Store has them, and Wisp adds them from there.", Rect::new(16.0, 40.0, c.w - 32.0, 36.0), TITLE.wrap(), th.dim);
    }
    for (i, e) in app.extensions.iter().take(9).enumerate() {
        let i8 = i as u8;
        let r = Rect::new(8.0, 42.0 + i as f32 * EXT_ROW, c.w - 16.0, EXT_ROW - 2.0);
        let hot = c.fx.on(Key::Hover, id(Act::ExtOpen(i8)), e.main_page().is_some() && app.hover.is_some_and(|h| h.1 == Act::ExtOpen(i8)));
        c.round(r, 6.0, th.hover.alpha(hot));
        let on = e.state == crate::storage::settings::ExtState::On;
        let lit = c.fx.on(Key::Opacity, id((&e.folder, "lit")), on && e.error.is_none());
        c.faded(0.5 + 0.5 * lit, |c| {
            let at = Rect::new(r.x + 10.0, r.y + 14.0, 16.0, 16.0);
            match &e.icon {
                Some(p) => c.icon(p, at, !on, 1.0),
                None => c.glyph('\u{EA86}', at, 14.0, th.dim),
            }
            let w = r.w - 44.0 - 86.0;
            c.text(&e.name, Rect::new(r.x + 36.0, r.y + 5.0, w, 18.0), TITLE, th.text);
            c.text(e.error.as_deref().unwrap_or(e.reach), Rect::new(r.x + 36.0, r.y + 22.0, w, 17.0), small, th.dim);
        });
        if e.main_page().is_some() {
            c.node(r, Act::ExtOpen(i8), Role::Button, format!("Open {}", e.name), false);
        }
        if e.options_page().is_some() {
            small_button(app, c, Rect::new(r.right() - 78.0, r.y + 8.0, 28.0, 28.0), Act::ExtOptions(i8), '\u{E713}', &format!("Settings of {}", e.name));
        }
        switch(app, c, Rect::new(r.right() - 44.0, r.y, 34.0, r.h), Act::ExtToggle(i8), &format!("{} on", e.name), on);
    }
    c.unclip();
    let y = tall - 44.0;
    c.fill(Rect::new(0.0, y - 2.0, c.w, c.px), th.line);
    let mut x = 10.0;
    for (name, act) in [("Get extensions", Act::ExtStore), ("From a file", Act::ExtFile), ("Manage", Act::Section(super::Section::Extensions))] {
        let w = c.g.measure(name, TITLE, 200.0).0 + 20.0;
        text_button(app, c, Rect::new(x, y + 6.0, w, 28.0), act, name, false);
        x += w + 2.0;
    }
}

fn small_button(app: &App, c: &mut Canvas, r: Rect, act: Act, glyph: char, name: &str) {
    let hot = c.fx.on(Key::Hover, id(act), app.hover.is_some_and(|h| h.1 == act));
    c.round(r, 6.0, app.theme.hover.alpha(hot));
    c.glyph(glyph, r, 13.0, app.theme.dim.mix(app.theme.text, hot));
    c.node(r, act, Role::Button, name, false);
}

fn text_button(app: &App, c: &mut Canvas, r: Rect, act: Act, name: &str, main: bool) {
    let th = &app.theme;
    let hot = c.fx.on(Key::Hover, id(act), app.hover.is_some_and(|h| h.1 == act));
    if main {
        c.round(r, 6.0, th.accent.alpha(0.22 + 0.12 * hot));
        c.outline(r, 6.0, th.accent, c.px);
    } else {
        c.round(r, 6.0, th.hover.alpha(hot));
    }
    c.text(name, r, TITLE.align(Align::Center), th.text);
    c.node(r, act, Role::Button, name, false);
}

// ---- the small question ----

pub const ASK_W: f32 = 330.0;

/// Something Wisp asks or says in the page's upper right corner, without getting in the way.
pub struct Ask {
    pub title: String,
    pub detail: String,
    /// The first one is the one that's meant.
    pub buttons: Vec<(&'static str, Act)>,
}

fn ask_texts(app: &App, a: &Ask) -> (f32, f32) {
    let h = |s: &str, f: Font| if s.is_empty() { 0.0 } else { app.gfx.measure(s, f.wrap(), ASK_W - 32.0).1.ceil() };
    (h(&a.title, super::gfx::FIELD), h(&a.detail, TITLE))
}
pub fn ask_height(app: &App, a: &Ask) -> f32 {
    let (t, d) = ask_texts(app, a);
    14.0 + t + if d > 0.0 { d + 4.0 } else { 0.0 } + if a.buttons.is_empty() { 14.0 } else { 54.0 }
}

pub fn draw_ask(app: &App, c: &mut Canvas, a: &Ask) {
    let th = &app.theme;
    frame(app, c, c.h);
    let (t, d) = ask_texts(app, a);
    let r = Rect::new(16.0, 14.0, c.w - 32.0, t);
    c.text(&a.title, r, super::gfx::FIELD.wrap(), th.text);
    c.text(&a.detail, Rect::new(16.0, 18.0 + t, c.w - 32.0, d), TITLE.wrap(), th.dim);
    c.node(r, Act::Text(0), Role::Text, format!("{} {}", a.title, a.detail), false);
    let mut x = 16.0;
    for (i, (name, act)) in a.buttons.iter().enumerate() {
        let w = c.g.measure(name, TITLE, 200.0).0 + 24.0;
        text_button(app, c, Rect::new(x, c.h - 42.0, w, 28.0), *act, name, i == 0 && a.buttons.len() > 1);
        x += w + 6.0;
    }
}

/// How far down the strip reaches that moves the window, where the page goes up to the top.
pub fn draw_line(c: &Canvas) {
    let y = c.h - c.px;
    // Light and dark side by side, so it can be made out on any page.
    c.fill(Rect::new(0.0, y - c.px, c.w, c.px), Col(0xffffff, 0.28));
    c.fill(Rect::new(0.0, y, c.w, c.px), Col(0x000000, 0.28));
}
