//! The one panel: settings, history, downloads and extensions, sliding over the page's right side.
#![forbid(unsafe_code)]

use super::anim::{id, Key};
use super::chrome::{badge, Badge, BUTTON_H};
use super::gfx::{Align, Canvas, Font, FIELD, TITLE};
use super::theme::Theme;
use super::{Act, Rect, Role, Section};
use crate::app_info;
use crate::update::Update;
use crate::storage::settings::{ExtState, Layout, Sidebar, ThemeChoice, UnloadAfter, SEARCH};
use crate::window::app::App;

pub const WIDTH: f32 = 436.0;
const PAD: f32 = 20.0;
const HEAD: f32 = 48.0;

/// Lays things out from top to bottom.
struct Flow<'a, 'b> {
    app: &'a App,
    c: &'a mut Canvas<'b>,
    y: f32,
    texts: u16,
}

impl Flow<'_, '_> {
    fn th(&self) -> Theme {
        self.app.theme
    }
    fn width(&self) -> f32 {
        self.c.w - 2.0 * PAD
    }
    fn say(&mut self, r: Rect, s: &str) {
        self.texts += 1;
        self.c.node(r, Act::Text(self.texts), Role::Text, s, false);
    }

    fn title(&mut self, s: &str) {
        self.y += 14.0;
        let r = Rect::new(PAD, self.y, self.width(), 20.0);
        self.c.text(s, r, FIELD, self.th().text);
        self.say(r, s);
        self.y += 26.0;
    }

    fn note(&mut self, s: &str) {
        let h = self.c.g.measure(s, TITLE.wrap(), self.width()).1;
        let r = Rect::new(PAD, self.y, self.width(), h + 1.0);
        self.c.text(s, r, TITLE.wrap(), self.th().dim);
        self.say(r, s);
        self.y += h + 8.0;
    }

    /// A row of choices that wraps.
    fn choices(&mut self, list: &[(String, Act, bool)]) {
        let mut x = PAD;
        for (label, act, on) in list {
            let w = self.c.g.measure(label, TITLE, 400.0).0 + 22.0;
            if x + w > self.c.w - PAD && x > PAD {
                x = PAD;
                self.y += 34.0;
            }
            let r = Rect::new(x, self.y, w, 28.0);
            let role = if matches!(act, Act::Budget(_) | Act::KeepSite | Act::UnkeepSite(_)) { Role::Button } else { Role::Choice };
            self.chip(r, label, *act, role, *on);
            x += w + 6.0;
        }
        self.y += 40.0;
    }

    fn chip(&mut self, r: Rect, label: &str, act: Act, role: Role, on: bool) {
        let th = self.th();
        let fx = self.c.fx;
        let sel = fx.on(Key::Select, id(act), on);
        let hot = fx.on(Key::Hover, id(act), self.app.hover.is_some_and(|h| h.1 == act));
        let focus = fx.on(Key::Opacity, id(act), self.app.panel_focus == Some(act));
        self.c.round(r, 6.0, th.hover.alpha(hot * (1.0 - sel)));
        self.c.round(r, 6.0, th.accent.alpha(0.22 * sel));
        self.c.outline(r, 6.0, th.line.mix(th.accent, sel), self.c.px);
        if focus > 0.0 {
            self.c.outline(Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0), 8.0, th.accent.alpha(focus), 2.0);
        }
        self.c.text(label, r, TITLE.align(Align::Center), th.text);
        self.c.node(r, act, role, label, on);
    }

    fn button(&mut self, label: &str, act: Act) {
        let w = self.c.g.measure(label, TITLE, 400.0).0 + 28.0;
        self.chip(Rect::new(PAD, self.y, w, 28.0), label, act, Role::Button, false);
        self.y += 40.0;
    }

    /// A two-line row that can be clicked.
    fn row(&mut self, first: &str, second: &str, right: &str, act: Act) {
        let th = self.th();
        let r = Rect::new(PAD - 8.0, self.y, self.width() + 16.0, 42.0);
        // Rows scrolled out of sight still count for the height, but cost nothing.
        if r.bottom() > HEAD && r.y < self.c.h {
            let hot = self.app.hover.is_some_and(|h| h.1 == act) || self.app.panel_focus == Some(act);
            let hot = self.c.fx.on(Key::Hover, id(act), hot);
            self.c.round(r, 6.0, th.hover.alpha(hot));
            self.c.text(first, Rect::new(PAD, self.y + 4.0, self.width() - 60.0, 18.0), TITLE, th.text);
            self.c.text(second, Rect::new(PAD, self.y + 21.0, self.width(), 17.0), Font { size: 11.0, ..TITLE }, th.dim);
            self.c.text(right, Rect::new(PAD, self.y + 4.0, self.width(), 18.0), Font { size: 11.0, ..TITLE }.align(Align::Right), th.dim);
            self.c.node(r, act, Role::Button, format!("{first}, {second} {right}"), false);
        }
        self.y += 44.0;
    }
}

/// Draws the panel and returns how tall its content is.
pub fn draw(app: &App, c: &mut Canvas, section: Section, scroll: f32) -> f32 {
    let th = app.theme;
    // Reaches past the edges it shares with the window; the right corners are the window's own.
    let slides = app.panel_slides();
    if slides {
        let r = if app.maximized { 0.0 } else { 8.0 };
        c.round(Rect::new(-20.0, 0.0, c.w + 20.0, c.h), r, th.panel);
        // Below the tabs, its upper corner isn't one of the window's.
        if app.page.y > 1.0 {
            c.round(Rect::new(0.0, 0.0, c.w, c.h - 20.0), 0.0, th.panel);
        }
    } else {
        c.round(Rect::new(0.0, 0.0, c.w, c.h), 6.0, th.panel);
        c.outline(Rect::new(0.0, 0.0, c.w, c.h), 6.0, th.edge(), c.px);
    }
    // At the window's top the first bit is left free: it moves the window and holds its buttons.
    let head = HEAD + if app.panel_tops() { BUTTON_H } else { 0.0 };
    // A section fades in when it's switched to.
    let show = c.fx.ease_from(Key::Show, id(section), 1.0, 0.0);
    c.clip(Rect::new(0.0, head, c.w, c.h - head));
    let mut end = 0.0;
    c.faded(show.max(0.005), |c| {
        let mut f = Flow { app, c, y: head + 4.0 - scroll, texts: 0 };
        match section {
            Section::Settings => settings(&mut f),
            Section::History => history(&mut f),
            Section::Downloads => downloads(&mut f),
            Section::Extensions => extensions(&mut f),
            Section::Passwords => passwords(&mut f),
        }
        end = f.y + scroll + 16.0;
    });
    c.unclip();
    let mut x = PAD - 8.0;
    for (s, name) in [
        (Section::Settings, "Settings"),
        (Section::History, "History"),
        (Section::Downloads, "Downloads"),
        (Section::Extensions, "Extensions"),
        (Section::Passwords, "Passwords"),
    ] {
        // Closer together where the window is narrow.
        let w = c.g.measure(name, FIELD, 200.0).0 + if c.w < WIDTH { 7.0 } else { 16.0 };
        let r = Rect::new(x, head - 38.0, w, 28.0);
        let act = Act::Section(s);
        let hot = c.fx.on(Key::Hover, id(act), app.hover.is_some_and(|h| h.1 == act) || app.panel_focus == Some(act));
        c.round(r, 6.0, th.hover.alpha(hot));
        let sel = c.fx.on(Key::Select, id(act), s == section);
        c.text(name, r, FIELD.align(Align::Center), th.dim.mix(th.text, sel));
        if s == section {
            // One marker that glides from heading to heading.
            let x = c.fx.ease(Key::X, id("marker"), r.x + 8.0);
            let w = c.fx.ease(Key::W, id("marker"), r.w - 16.0);
            c.round(Rect::new(x, r.bottom() - 2.0, w, 2.0), 1.0, th.accent);
        }
        c.node(r, act, Role::Choice, name, s == section);
        x += w + 2.0;
    }
    if slides {
        c.fill(Rect::new(0.0, 0.0, c.px, c.h), th.edge());
    }
    end
}

fn settings(f: &mut Flow) {
    let s = &f.app.settings;
    f.title("Updates");
    f.button(if matches!(f.app.update, Update::Ready(_)) { "Restart Wisp" } else { "Check for updates" }, Act::Update);
    f.note(&f.app.update.says());
    on_off(f, "Look once a day", Act::AutoUpdate, s.auto_update);
    f.note("Asks GitHub whether there's a newer Wisp and shows an arrow if so. Nothing about you is sent, and nothing is installed until you click it.");

    f.title("When Wisp starts");
    f.choices(&[
        ("Bring my tabs back".into(), Act::RestoreTabs(true), s.restore_tabs),
        ("Start with an empty tab".into(), Act::RestoreTabs(false), !s.restore_tabs),
    ]);
    f.note(if s.restore_tabs {
        "Your tabs are saved when you close Wisp, with their scroll position and the text in plain fields."
    } else {
        "Your tabs aren't saved. They're gone when you close Wisp."
    });

    f.title("Theme");
    let theme = |t, name: &str| (name.to_string(), Act::Theme(t), s.theme == t);
    f.choices(&[theme(ThemeChoice::System, "Like Windows"), theme(ThemeChoice::Light, "Light"), theme(ThemeChoice::Dark, "Dark")]);

    f.title("Tabs");
    f.choices(&[
        ("Across the top".into(), Act::Layout(Layout::Top), s.layout == Layout::Top),
        ("Down the side".into(), Act::Layout(Layout::Side), s.layout == Layout::Side),
    ]);

    f.title("Sidebar");
    let bar = |b, name: &str| (name.to_string(), Act::Sidebar(b), s.sidebar() == b);
    f.choices(&[bar(Sidebar::Full, "Full"), bar(Sidebar::Icons, "Icons only"), bar(Sidebar::Hidden, "Hidden")]);
    f.note("For tabs down the side. Drag its edge to make it wider or narrower, double-click the edge to reset it. Ctrl+B hides it: point at the window's left edge and it slides out, move away and it's gone again.");

    f.title("Unload after");
    f.note("How long a tab you left stays Paused before it's Unloaded.");
    let list: Vec<_> = UnloadAfter::CHOICES
        .iter()
        .enumerate()
        .map(|(i, (u, label))| ((*label).to_string(), Act::Unload(i as u8), s.unload_after == *u))
        .collect();
    f.choices(&list);
    if s.unload_after == UnloadAfter::Never && s.budget_mb.is_none() {
        f.note("With no RAM budget either, up to two paused tabs stay in memory until you close them.");
    }
    legend(f);

    f.title("Never unload");
    let kept = crate::block::rules(|r| r.sites.kept());
    f.note(if kept.is_empty() {
        "Sites on this list keep running in the background. Each costs what a Live tab costs."
    } else {
        "These sites keep running in the background. Click one to take it off the list."
    });
    let mut list: Vec<_> = kept.iter().enumerate().map(|(i, h)| (format!("{h}  \u{d7}"), Act::UnkeepSite(i as u16), false)).collect();
    if let Some(h) = f.app.current_site().filter(|h| !kept.contains(h)) {
        list.push((format!("Add {h}"), Act::KeepSite, false));
    }
    if !list.is_empty() {
        f.choices(&list);
    }

    f.title("RAM budget");
    let label = s.budget_mb.map_or("Off".to_string(), |b| format!("{b} MB"));
    f.choices(&[
        ("\u{2212} 50".into(), Act::Budget(-50), false),
        (label, Act::BudgetOnOff, s.budget_mb.is_some()),
        ("+ 50".into(), Act::Budget(50), false),
    ]);
    f.note("Over the budget, Wisp unloads paused tabs, oldest first. The tab you're looking at is never touched, so one heavy site can go over it. Click the number to switch the budget off or on.");

    f.title("Stay signed in");
    on_off(f, "Keep sign-ins", Act::StaySigned, s.stay_signed);
    f.note("Most sites remember you by themselves. For those that forget you when a browser closes, Wisp keeps the sign-in, encrypted for your Windows account.");

    f.title("Search with");
    let list: Vec<_> = SEARCH.iter().enumerate().map(|(i, (n, u))| ((*n).to_string(), Act::Search(i as u8), s.search == *u)).collect();
    f.choices(&list);

    f.title("New sites open in");
    f.choices(&[
        ("Full".into(), Act::LiteDefault(false), !s.lite_default),
        ("Lite".into(), Act::LiteDefault(true), s.lite_default),
    ]);
    f.note("Lite turns off a site's scripts, web fonts and media. Ctrl+Shift+L switches the site you're on, and Wisp remembers it.");

    f.title("Blocking");
    let (bundled, user) = crate::block::rules(|r| r.counts());
    f.note(&format!("{bundled} ad and tracker domains built in, {user} from your own list. Click the shield in the address field to allow a site."));
    f.button("Open my list", Act::UserList);

    f.title("Default browser");
    f.button("Make Wisp the default browser", Act::DefaultBrowser);

    f.title("Good to know");
    f.note("A heavy page such as YouTube, Discord or Figma still needs about 200 to 300 MB while it's Live. Wisp saves memory on all your other tabs.");
    f.note("An Unloaded tab loads again when you click it. Scroll position and text in plain fields come back; video position and text in rich editors don't, unless the site saves them.");
    f.note("While any page is Live, the browser and GPU processes of WebView2 stay up. That's the floor.");
    f.note(&format!("{} {}, WebView2 {}", app_info::NAME, app_info::VERSION, f.app.runtime));
}

fn on_off(f: &mut Flow, name: &str, act: fn(bool) -> Act, on: bool) {
    f.choices(&[(name.into(), act(true), on), ("Off".into(), act(false), !on)]);
}

fn passwords(f: &mut Flow) {
    let app = f.app;
    f.y += 10.0;
    on_off(f, "Save and fill in", Act::SavePasswords, app.settings.save_passwords);
    f.note("Wisp asks before it saves one. They stay on this PC, encrypted for your Windows account, and go only to the exact site they were saved on. Whoever uses this Windows account can use them.");
    if app.logins.is_empty() {
        return f.note("None saved yet.");
    }
    f.y += 4.0;
    for (i, (site, user)) in app.logins.iter().enumerate() {
        let th = f.th();
        let r = Rect::new(PAD, f.y, f.width() - 196.0, 18.0);
        if r.bottom() + 24.0 > HEAD && r.y < f.c.h {
            let n = i as u16;
            let shown = app.login_shown.as_ref().filter(|s| s.0 == i).map(|s| s.1.as_str());
            f.c.text(site, r, TITLE, th.text);
            let second = shown.unwrap_or(if user.is_empty() { "(no name)" } else { user });
            f.c.text(second, Rect::new(PAD, f.y + 17.0, f.width() - 196.0, 17.0), Font { size: 11.0, ..TITLE }, if shown.is_some() { th.text } else { th.dim });
            // Read out by name only, never the password.
            f.say(r, &format!("{site}, {user}"));
            let y = f.y + 3.0;
            let right = f.c.w - PAD;
            let copied = app.copied.is_some_and(|c| c.0 == i);
            f.chip(Rect::new(right - 190.0, y, 58.0, 28.0), if copied { "Copied" } else { "Copy" }, Act::LoginCopy(n), Role::Button, copied);
            f.chip(Rect::new(right - 126.0, y, 54.0, 28.0), if shown.is_some() { "Hide" } else { "Show" }, Act::LoginShow(n), Role::Button, shown.is_some());
            f.chip(Rect::new(right - 66.0, y, 66.0, 28.0), "Remove", Act::LoginRemove(n), Role::Button, false);
        }
        f.y += 44.0;
    }
    f.y += 6.0;
    f.note("A copied password leaves the clipboard after 30 seconds and stays out of Windows' clipboard history.");
}

/// One line that teaches the badges.
fn legend(f: &mut Flow) {
    let th = f.th();
    let mut x = PAD;
    for (b, name) in [(Badge::Live, "Live"), (Badge::Paused, "Paused"), (Badge::Unloaded, "Unloaded"), (Badge::Crashed, "Crashed")] {
        let at = Rect::new(x - 10.0, f.y - 6.0, 16.0, 16.0);
        badge(f.app, f.c, b, at, 0.0);
        let w = f.c.g.measure(name, TITLE, 200.0).0;
        f.c.text(name, Rect::new(x + 16.0, f.y, w + 4.0, 20.0), TITLE, th.dim);
        x += w + 34.0;
    }
    f.say(Rect::new(PAD, f.y, f.width(), 20.0), "Badges: solid dot is Live, two bars is Paused, dashed ring is Unloaded, exclamation mark is Crashed");
    f.y += 26.0;
}

fn history(f: &mut Flow) {
    if f.app.history.visits.is_empty() {
        f.y += 10.0;
        return f.note("Pages you visit show up here. The list stays on this PC.");
    }
    let now = crate::storage::history::now();
    let n = f.app.history.visits.len();
    f.y += 8.0;
    f.button("Clear history", Act::ClearHistory);
    for (i, v) in f.app.history.visits.iter().enumerate().rev().take(500) {
        let title = if v.title.is_empty() { &v.url } else { &v.title };
        f.row(title, crate::storage::history::short(&v.url), &ago(now.saturating_sub(v.time)), Act::Visit(i as u32));
    }
    if n > 500 {
        f.note("Older pages still work for completing addresses.");
    }
}

fn ago(s: u64) -> String {
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{} min", s / 60),
        3600..=86_399 => format!("{} h", s / 3600),
        _ => format!("{} d", s / 86_400),
    }
}

fn downloads(f: &mut Flow) {
    f.y += 10.0;
    if f.app.downloads.is_empty() {
        return f.note("Files you download while Wisp is open show up here.");
    }
    for (i, d) in f.app.downloads.iter().enumerate().rev() {
        let name = d.path.rsplit('\\').next().unwrap_or(&d.path);
        let state = match (d.done, d.failed) {
            (true, _) => "Done, click to show in folder".into(),
            (_, true) => "Stopped".into(),
            _ if d.total > 0 => format!("Downloading, {} MB", d.total / (1 << 20)),
            _ => "Downloading".into(),
        };
        f.row(name, &state, "", Act::Download(i as u32));
    }
}

fn extensions(f: &mut Flow) {
    f.y += 10.0;
    f.note("Open an extension's page in the Chrome Web Store or Edge Add-ons and Wisp offers to add it. A .crx or .zip file works too.");
    f.choices(&[
        ("Get extensions".into(), Act::ExtStore, false),
        ("Add from a file".into(), Act::ExtFile, false),
        ("Open their folder".into(), Act::ExtensionFolder, false),
    ]);
    for (i, e) in f.app.extensions.iter().enumerate() {
        let th = f.th();
        let n = i as u8;
        let on = e.state == ExtState::On;
        let state = e.error.as_deref().unwrap_or(e.reach);
        let gear = e.options_page().is_some();
        let w = f.width() - 28.0 - if gear { 196.0 } else { 120.0 };
        let at = Rect::new(PAD, f.y + 9.0, 16.0, 16.0);
        match &e.icon {
            Some(p) => f.c.icon(p, at, !on, 1.0),
            None => f.c.glyph('\u{EA86}', at, 14.0, th.dim),
        }
        let r = Rect::new(PAD + 26.0, f.y, w, 18.0);
        f.c.text(&e.name, r, TITLE, th.text);
        f.c.text(state, Rect::new(PAD + 26.0, f.y + 17.0, w, 17.0), Font { size: 11.0, ..TITLE }, th.dim);
        f.say(r, &format!("{}, {}, {state}", e.name, if on { "on" } else { "off" }));
        let y = f.y + 3.0;
        let right = f.c.w - PAD;
        if gear {
            f.chip(Rect::new(right - 188.0, y, 68.0, 28.0), "Options", Act::ExtOptions(n), Role::Button, false);
        }
        super::popups::switch(f.app, f.c, Rect::new(right - 110.0, y, 34.0, 28.0), Act::ExtToggle(n), &format!("{} on", e.name), on);
        f.chip(Rect::new(right - 66.0, y, 66.0, 28.0), "Remove", Act::ExtRemove(n), Role::Button, false);
        f.y += 44.0;
    }
    f.y += 6.0;
    f.note("Good to know: an extension's popup opens as a tab here, because WebView2 gives it no toolbar button or badge. Extensions that need more than that may not work. Wisp doesn't update them; add one again for its newest version.");
}
