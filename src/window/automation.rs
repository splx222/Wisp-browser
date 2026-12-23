//! Test commands, only accepted with `--automation`. A script sends them over WM_COPYDATA and
//! reads the state back from a file, so checks run without touching the user's mouse or focus.

use super::app::{App, Press};
use super::keys::Action;
use super::{later, post, Event};
use crate::app_info;
use crate::block;
use crate::storage::settings::{Sidebar, ThemeChoice, UnloadAfter};
use crate::ui::anim::STILL;
use crate::ui::{win, Act, Section};
use serde_json::json;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::*;

impl App {
    pub fn command(&mut self, line: &str) {
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let num = || rest.split(' ').filter_map(|s| s.parse::<i64>().ok()).collect::<Vec<_>>();
        let id = |i: usize| self.tabs.list.get(i).map_or(0, |t| t.id);
        let first = num().first().map(|n| id(*n as usize));
        match cmd {
            "newtab" => self.new_tab((!rest.is_empty()).then_some(rest), None, true),
            "bgtab" => self.new_tab(Some(rest), None, false),
            "go" => self.navigate(rest),
            "type" => {
                self.start_edit();
                self.commit_edit(rest);
            }
            "select" => first.into_iter().for_each(|i| self.activate(i)),
            "close" => first.into_iter().for_each(|i| self.close_tab(i)),
            "keepalive" => first.into_iter().for_each(|i| self.toggle_keep_alive(i)),
            "unload" => first.into_iter().for_each(|i| self.unload_now(i)),
            "pin" => first.into_iter().for_each(|i| self.menu_chosen(i, 4)),
            "act" => {
                let a = match rest {
                    "layout" => Action::ToggleLayout,
                    "sidebar" => Action::ToggleSidebar,
                    "lite" => Action::ToggleLite,
                    "debug" => Action::DebugOverlay,
                    "finder" => Action::Finder,
                    "back" => Action::Back,
                    "forward" => Action::Forward,
                    "reload" => Action::Reload,
                    "reopen" => Action::ReopenTab,
                    "escape" => Action::Escape,
                    "field" => Action::FocusField,
                    "split" => Action::Split,
                    "downloads" => Action::Downloads,
                    _ => return,
                };
                self.action(a);
            }
            "allow" => self.toggle_allow(),
            "revive" => self.act(Act::Revive, self.stage().hwnd),
            "panel" => self.open_panel(match rest {
                "history" => Section::History,
                "downloads" => Section::Downloads,
                "extensions" => Section::Extensions,
                "passwords" => Section::Passwords,
                _ => Section::Settings,
            }),
            "peek" => self.open_peek(),
            "newtabs" => self.new_tabs(rest.parse().unwrap_or(5)),
            "many" => {
                let here = self.tabs.current().is_some_and(|t| t.blank());
                self.end_edit();
                let list = super::input::many(&rest.replace(' ', "\n")).unwrap_or_default();
                self.open_many(&list, here);
            }
            "split" => first.into_iter().for_each(|i| self.split_with(i)),
            "divide" => {
                self.divider_to = rest.parse().ok();
                self.kick();
            }
            "exts" => self.toggle_exts(),
            "strip" => self.strip_hover(rest == "on"),
            "extfile" => self.add_extension(crate::ext::Source::File(rest.into())),
            "extstore" => self.add_extension(crate::ext::Source::Chrome(rest.into())),
            "extopen" => num().first().into_iter().for_each(|i| self.act(Act::ExtOpen(*i as u8), self.main)),
            "extoptions" => num().first().into_iter().for_each(|i| self.act(Act::ExtOptions(*i as u8), self.main)),
            "ask" => {
                let a = match rest {
                    "add" => Act::AskAdd,
                    "save" => Act::AskSave,
                    "never" => Act::AskNever,
                    _ => Act::AskClose,
                };
                self.act(a, self.main);
            }
            "note" => self.note("Extension added", rest),
            "keepsite" => self.act(Act::KeepSite, self.main),
            "unkeepsite" => self.act(Act::UnkeepSite(0), self.main),
            "loginshow" => num().first().into_iter().for_each(|i| self.act(Act::LoginShow(*i as u16), self.main)),
            "loginremove" => num().first().into_iter().for_each(|i| self.act(Act::LoginRemove(*i as u16), self.main)),
            "account" => num().first().into_iter().for_each(|i| self.fill_account(self.tabs.active, *i as usize)),
            "staysigned" => self.act(Act::StaySigned(rest == "on"), self.main),
            "savepasswords" => self.act(Act::SavePasswords(rest == "on"), self.main),
            "autoupdate" => self.act(Act::AutoUpdate(rest == "on"), self.main),
            "lookupdate" => self.look_for_update(),
            "upgrade" => self.act(Act::Upgrade, self.main),
            "signins" => self.save_signins(),
            "draft" => {
                if self.editing {
                    let (e, t) = (self.edit, rest.to_string());
                    later(move || win::set_text(e, &t));
                }
            }
            "restoretabs" => self.act(Act::RestoreTabs(rest == "on"), self.main),
            "update" => self.act(Act::Update, self.main),
            "exttoggle" => num().first().into_iter().for_each(|i| self.act(Act::ExtToggle(*i as u8), self.main)),
            "extremove" => num().first().into_iter().for_each(|i| self.act(Act::ExtRemove(*i as u8), self.main)),
            "budget" => {
                self.settings.budget_mb = rest.parse().ok();
                self.save_settings();
                self.enforce_budget();
            }
            "unloadafter" => {
                let i = UnloadAfter::CHOICES.iter().position(|c| c.1 == rest);
                i.into_iter().for_each(|i| self.act(Act::Unload(i as u8), self.main));
            }
            "blocker" => block::rules(|r| r.off = rest == "off"),
            "size" => {
                if let [w, h] = num()[..] {
                    let main = self.main;
                    let r = RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
                    later(move || win::set_pos(main, None, r, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE));
                }
            }
            // The pointer, in window units, as far as Wisp is concerned. "off" lets go of it.
            "cursor" => {
                let at = match num()[..] {
                    [x, y] => {
                        let p = win::to_screen(self.main, (x as f32 * self.scale) as i32, (y as f32 * self.scale) as i32);
                        Some((p.x, p.y))
                    }
                    _ => None,
                };
                *win::TEST_CURSOR.lock().unwrap_or_else(|e| e.into_inner()) = at;
            }
            "sidebar" => self.set_sidebar(match rest {
                "icons" => Sidebar::Icons,
                "hidden" => Sidebar::Hidden,
                _ => Sidebar::Full,
            }),
            "colours" => self.act(
                Act::Theme(match rest {
                    "light" => ThemeChoice::Light,
                    "dark" => ThemeChoice::Dark,
                    _ => ThemeChoice::System,
                }),
                self.main,
            ),
            // Stops the clock, so that `step` can look at a movement in slices of time.
            "clock" => {
                self.manual = rest == "stop";
                if self.manual {
                    win::clock_stop();
                } else {
                    self.kick();
                }
            }
            "step" => {
                self.advance(rest.parse::<f32>().unwrap_or(16.0) / 1000.0);
            }
            "layers" => {
                let mut list = Vec::new();
                for (i, (v, px)) in self.layers().into_iter().enumerate() {
                    let _ = std::fs::write(format!("{rest}.{i}"), px);
                    list.push(v);
                }
                let _ = std::fs::write(rest, serde_json::Value::from(list).to_string());
            }
            "loud" => {
                self.loud = true;
                let main = self.main;
                later(move || win::set_foreground(main));
            }
            "focus" => self.focus_page(),
            "still" => STILL.store(rest == "on", Relaxed),
            "frames" => self.frames = Default::default(),
            "hover" => {
                if let [x, y] = num()[..] {
                    let s = self.scale;
                    let h = self.peek.as_ref().map_or(self.main, |p| p.hwnd);
                    self.hover_corner(h, (x as f32 * s) as i32, (y as f32 * s) as i32);
                    self.hover_at(h, (x as f32 * s) as i32, (y as f32 * s) as i32);
                }
            }
            "peak" => self.peak_mb = 0,
            "theme" => {
                win::TEST_THEME.store(if rest == "dark" { 2 } else { 1 }, Relaxed);
                // Windows tells every window by itself.
                later(|| _ = super::each(App::retheme));
            }
            "dpi" => {
                win::TEST_DPI.store(rest.parse().unwrap_or(0), Relaxed);
                self.rescaled();
            }
            "script" => {
                self.script_result = None;
                if let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) {
                    let js = rest.to_string();
                    later(move || v.script(&js, |r| post(Event::Script(r.unwrap_or_default()))));
                }
            }
            "cdp" => {
                let (method, args) = rest.split_once(' ').unwrap_or((rest, "{}"));
                if let Some(v) = self.tabs.current().and_then(|t| t.view.clone()) {
                    let (method, args) = (method.to_string(), args.to_string());
                    later(move || v.cdp(&method, &args));
                }
            }
            "dump" => self.dump(rest),
            "quit" => later(|| _ = super::each(App::leave_for_good)),
            "newwindow" => later(super::many::open_empty),
            "tonewwindow" => first.into_iter().for_each(|i| self.own_window(i)),
            // Where the pointer carries a tab, in window units: "drag 1 500 300", then "drop".
            "drag" => {
                if let [_, x, y] = num()[..] {
                    let (was, i) = (self.tabs.active, first.unwrap_or(0));
                    if self.drag.is_none() {
                        self.press = Some(Press { hwnd: HWND::default(), act: Act::Tab(i), x: 0.0, y: 0.0, grab: (20.0, 12.0), dragging: true, was });
                        self.activate(i);
                    }
                    self.drag_tab(i, (20.0, 12.0), (x as f32, y as f32));
                }
            }
            "drop" => {
                self.press = None;
                self.drop_carried();
                (self.drag, self.press) = (None, None);
                self.redraw();
                self.kick();
            }
            _ => app_info::log(&format!("unknown command {cmd}")),
        }
    }

    fn dump(&self, path: &str) {
        let tabs: Vec<_> = self
            .tabs
            .list
            .iter()
            .map(|t| {
                json!({
                    "id": t.id, "url": t.url(), "title": t.name(), "state": t.state.label(), "internal": format!("{:?}", t.state),
                    "says": crate::ui::chrome::describe(self, t), "gen": t.gen, "view": t.view.is_some(), "suspended": t.suspended,
                    "audio": t.audio, "keep": t.keep_alive, "lite": t.lite, "blocked": t.blocked, "busy": t.busy, "memory": t.memory,
                    "y": t.page.y, "fields": t.page.fields.len(), "snapshot": t.snap_url, "active": t.id == self.tabs.active,
                    "keys": t.keys, "draft": t.draft, "history": t.nav.entries.iter().map(|e| &e.url).collect::<Vec<_>>(), "at": t.nav.index, "pinned": t.pinned,
                    "icon": t.icon.is_some(), "capturing": t.capture.is_some(), "post": t.nav.current().is_some_and(|e| e.post),
                })
            })
            .collect();
        let nodes = |h: HWND| -> Vec<_> {
            self.nodes(h)
                .iter()
                .map(|n| json!({"act": format!("{:?}", n.act), "name": n.name, "selected": n.selected, "r": [n.rect.x, n.rect.y, n.rect.w, n.rect.h]}))
                .collect()
        };
        let p = self.page_px();
        let page = [p.left, p.top, p.right, p.bottom];
        let more = json!({
            "split": self.split.as_ref().map(|s| json!({"left": s.left, "right": s.right, "ratio": s.ratio, "ending": s.keep.is_some()})),
            "shown": self.shown(), "panes": self.shown().iter().map(|i| { let r = self.tab_px(*i); [r.left, r.top, r.right, r.bottom] }).collect::<Vec<_>>(),
            "ask": self.ask.as_ref().and(self.asked.as_ref()).map(|a| json!({"title": a.0.title, "detail": a.0.detail, "buttons": a.0.buttons.iter().map(|b| b.0).collect::<Vec<_>>()})),
            "exts": self.exts.as_ref().map(|p| nodes(p.hwnd)), "line": self.line.is_some(), "over": self.drag.as_ref().and_then(|d| d.out).map(|o| o.says()), "glow": self.glow.is_some(), "windows_open": super::count(), "editing": self.editing, "home": self.home, "typed": self.typed,
            "download_news": self.download_news, "upgrade": crate::ui::chrome::upgrade(self), "logins": self.logins.len(), "kept_sites": block::rules(|r| r.sites.kept()),
        });
        let mut v = json!({
            "tabs": tabs,
            "total_mb": self.sample.total_mb(), "own_mb": self.sample.own_kb as f64 / 1024.0, "peak_mb": self.peak_mb,
            "processes": self.sample.web.iter().map(|p| json!({"pid": p.info.pid, "kind": p.info.kind, "mb": p.kb as f64 / 1024.0, "pages": self.tabs.list.iter().filter(|t| t.view.is_some() && t.frame.is_some_and(|f| p.info.frames.contains(&f))).map(|t| t.id).collect::<Vec<_>>(), "frames": p.info.frames.len()})).collect::<Vec<_>>(),
            "budget": self.settings.budget_mb, "layout": self.settings.layout, "folded": self.settings.sidebar_folded,
            "unload_after": self.settings.unload_after, "switch_ms": self.switch_ms, "controllers_made": self.controllers_made,
            "stage": {"visible": self.stage().visible, "picture": self.stage().image.is_some(), "note": self.stage().note.as_ref().map(|n| &n.0), "home": self.stage().home},
            "script": self.script_result, "mica": self.mica, "scale": self.scale,
            "update": self.update.says(), "version": app_info::VERSION, "restore_tabs": self.settings.restore_tabs, "panel_nodes": self.panel.as_ref().map(|p| nodes(p.hwnd)),
            "nodes": nodes(self.main), "peek_nodes": self.peek.as_ref().map(|p| nodes(p.hwnd)),
            "hidden": self.settings.sidebar_hidden, "sidebar_width": self.settings.sidebar_width, "theme": self.settings.theme,
            "peek": self.peek.is_some(), "edge": self.edge.0 as usize, "moving": self.is_moving(), "dark": self.theme.dark,
            "windows": self.windows(), "page": page, "scroll": self.scroll.x,
            "frames": {
                "count": self.frames.count, "avg_ms": self.frames.paint_ms / f64::from(self.frames.count.max(1)),
                "worst_ms": self.frames.worst_ms, "gaps": self.frames.gaps,
            },
            "extensions": self.extensions.iter().map(|e| json!([e.name, e.id, e.error])).collect::<Vec<_>>(),
        });
        if let (Some(v), serde_json::Value::Object(m)) = (v.as_object_mut(), more) {
            v.extend(m);
        }
        let tmp = format!("{path}.tmp");
        if std::fs::write(&tmp, v.to_string()).is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}
