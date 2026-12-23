//! The small windows over the page: hover card, tab finder and debug overlay. Each is an owned
//! popup, because the WebView covers anything the main window draws in its area.
#![forbid(unsafe_code)]

use super::anim::{id, Key};
use super::chrome::{badge_of, badges, describe, draw_icon, Look};
use super::gfx::{Align, Canvas, Font, TITLE};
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
            ("Renderer", true) => "serves no page".into(),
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
