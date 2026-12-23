//! Everything that touches WebView2: the shared environment, and one `View` per live or paused tab.
//!
//! WebView2 can fire events re-entrantly inside a call, so handlers here never touch the app.
//! They read their own small `Shared` state and post a `WebEvent`, handled later from the
//! message loop. The app in turn only calls into this module while it isn't borrowed.

pub mod http;
pub mod pack;

use crate::app_info;
use crate::block::{self, matcher, Page, Request};
use crate::storage::settings::ThemeChoice;
use crate::tabs::history::Native;
use crate::window::keys::{self, Action};
use crate::window::later;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{CoTaskMemFree, IStream};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::SHCreateMemStream;

/// What a page or its processes did. Delivered through the message loop.
pub enum WebEvent {
    NavStarting(String),
    ContentLoading,
    DomLoaded,
    NavCompleted { ok: bool, canceled: bool, status: String },
    /// The controller's own history: entries and the current one.
    History(Vec<Native>, usize),
    Title(String),
    Favicon(Vec<u8>),
    Audio(bool),
    Fullscreen(bool),
    NewWindow { url: String, popup: Option<Popup>, background: bool, allowed: bool },
    Failed(Failure),
    Download(DownloadInfo),
    Zoom(f64),
    Shortcut(Action),
    Blocked,
    CloseRequested,
    /// The page was clicked, or took the keyboard some other way.
    Focused,
    /// The pointer came to the strip along the page's top, or left it.
    Strip(bool),
    /// The strip is being dragged, from this many pixels below the page's top.
    Drag(f32),
    /// A password field showed up on this site.
    Form(String),
    /// A sign-in was sent off: site, user name, password. Never logged.
    Login(String, String, String),
}

/// What the script `PAGE` reports. A page could send this itself, so it's only ever a hint.
#[derive(serde::Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
enum Said {
    Strip { on: bool },
    Drag { y: f32 },
    Form,
    Login { u: String, p: String },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    Renderer,
    Browser,
}

#[derive(Clone, Debug)]
pub struct DownloadInfo {
    pub path: String,
    pub done: bool,
    pub failed: bool,
    pub total: i64,
}

/// A `window.open` waiting for its new tab, so the opener relationship (logins) keeps working.
pub struct Popup {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

impl Popup {
    /// Connects the waiting page to the new view.
    pub fn attach(self, v: &View) {
        // SAFETY: the deferral keeps `args` valid until Complete.
        unsafe {
            let _ = self.args.SetNewWindow(&v.core);
            let _ = self.args.SetHandled(true);
            let _ = self.deferral.Complete();
        }
    }
    /// Gives up: `window.open` returns null in the page.
    pub fn refuse(self) {
        // SAFETY: as above.
        unsafe {
            let _ = self.args.SetHandled(true);
            let _ = self.deferral.Complete();
        }
    }
}

fn string(f: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut p = PWSTR::null();
    let _ = f(&mut p);
    take_pwstr(p)
}
fn flag(f: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut b = BOOL(0);
    f(&mut b).is_ok() && b.as_bool()
}

/// The installed WebView2 Runtime, or `None` if there isn't one.
pub fn runtime_version() -> Option<String> {
    if app_info::options().simulate_missing {
        return None;
    }
    // SAFETY: null asks for the shared runtime; the out-string is freed by `string`.
    let v = string(|p| unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), p) });
    (!v.is_empty()).then_some(v)
}

/// One process of the WebView2 Runtime.
#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub kind: &'static str,
    /// Main-frame ids of the pages it serves. Empty when unknown, or when it serves none.
    pub frames: Vec<u32>,
}

/// The one environment all tabs share.
#[derive(Clone)]
pub struct Env(ICoreWebView2Environment);

impl Env {
    pub fn create(done: impl FnOnce(Option<Env>) + 'static) {
        let o = CoreWebView2EnvironmentOptions::default();
        // Media engagement would let a built-in list of sites (YouTube among them) skip the autoplay rule.
        let mut args = String::from(
            "--autoplay-policy=document-user-activation-required \
             --disable-features=PreloadMediaEngagementData,MediaEngagementBypassAutoplayPolicies",
        );
        if app_info::options().automation {
            // Test windows sit behind other windows; keep them drawing.
            args.push_str(",CalculateNativeWinOcclusion");
        }
        let dir = HSTRING::from(app_info::profile_dir().as_os_str());
        // SAFETY: the options object and strings live through the calls; `done` runs on this thread.
        unsafe {
            o.set_additional_browser_arguments(args);
            o.set_are_browser_extensions_enabled(true);
            let done = Rc::new(Cell::new(Some(done)));
            let d = done.clone();
            let h = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
                if let Some(f) = d.take() {
                    f(hr.ok().and(env).map(Env));
                }
                Ok(())
            }));
            let o: ICoreWebView2EnvironmentOptions = o.into();
            if CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &dir, &o, &h).is_err() {
                if let Some(f) = done.take() {
                    f(None);
                }
            }
        }
    }

    /// Makes a controller in `host`. `done` runs later, on this thread.
    pub fn create_view(&self, host: HWND, id: u64, gen: u32, done: impl FnOnce(Option<View>) + 'static) {
        let env = self.clone();
        let done = Rc::new(Cell::new(Some(done)));
        let d = done.clone();
        // SAFETY: `host` is a live window of this thread.
        let r = unsafe {
            let h = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, c| {
                if let Some(f) = d.take() {
                    f(hr.ok().and(c).and_then(|c| View::new(env, c, id, gen).ok()));
                }
                Ok(())
            }));
            self.0.CreateCoreWebView2Controller(host, &h)
        };
        if r.is_err() {
            if let Some(f) = done.take() {
                f(None);
            }
        }
    }

    /// Every process of this environment, without frame details.
    pub fn processes(&self) -> Vec<ProcessInfo> {
        // SAFETY: plain property reads on live interfaces; out-pointers are live locals.
        unsafe {
            let read = || -> Result<Vec<ProcessInfo>> {
                let list = self.0.cast::<ICoreWebView2Environment8>()?.GetProcessInfos()?;
                let mut n = 0;
                list.Count(&mut n)?;
                (0..n).map(|i| process(&list.GetValueAtIndex(i)?)).collect()
            };
            read().unwrap_or_default()
        }
    }

    /// The same, with the pages each renderer serves. Asynchronous.
    pub fn processes_with_frames(&self, done: impl FnOnce(Vec<ProcessInfo>) + 'static) {
        // SAFETY: as above; the callback runs on this thread.
        unsafe {
            let Ok(e) = self.0.cast::<ICoreWebView2Environment13>() else { return };
            let h = GetProcessExtendedInfosCompletedHandler::create(Box::new(move |_, list| {
                let mut out = Vec::new();
                if let Some(list) = list {
                    let mut n = 0;
                    list.Count(&mut n)?;
                    for i in 0..n {
                        let x = list.GetValueAtIndex(i)?;
                        let mut p = process(&x.ProcessInfo()?)?;
                        p.frames = main_frames(&x).unwrap_or_default();
                        out.push(p);
                    }
                }
                done(out);
                Ok(())
            }));
            let _ = e.GetProcessExtendedInfos(&h);
        }
    }
}

fn process(p: &ICoreWebView2ProcessInfo) -> Result<ProcessInfo> {
    let (mut pid, mut kind) = (0, COREWEBVIEW2_PROCESS_KIND::default());
    // SAFETY: out-pointers are live locals.
    unsafe {
        p.ProcessId(&mut pid)?;
        p.Kind(&mut kind)?;
    }
    let kind = match kind {
        COREWEBVIEW2_PROCESS_KIND_BROWSER => "Browser",
        COREWEBVIEW2_PROCESS_KIND_RENDERER => "Renderer",
        COREWEBVIEW2_PROCESS_KIND_UTILITY => "Utility",
        COREWEBVIEW2_PROCESS_KIND_GPU => "GPU",
        _ => "Helper",
    };
    Ok(ProcessInfo { pid: pid as u32, kind, frames: Vec::new() })
}

/// Follows every frame of a process up to its page's main frame.
fn main_frames(x: &ICoreWebView2ProcessExtendedInfo) -> Result<Vec<u32>> {
    let mut out = Vec::new();
    // SAFETY: plain property reads on live interfaces; out-pointers are live locals.
    unsafe {
        let it = x.AssociatedFrameInfos()?.GetIterator()?;
        let mut more = BOOL(0);
        it.HasCurrent(&mut more)?;
        while more.as_bool() {
            let mut f: ICoreWebView2FrameInfo2 = it.GetCurrent()?.cast()?;
            while let Ok(parent) = f.ParentFrameInfo() {
                f = parent.cast()?;
            }
            let mut id = 0;
            f.FrameId(&mut id)?;
            if !out.contains(&id) {
                out.push(id);
            }
            it.MoveNext(&mut more)?;
        }
    }
    Ok(out)
}

/// State the event handlers of one view share. Only ever borrowed for a moment.
pub struct Shared {
    id: u64,
    gen: u32,
    /// The page's own top-level URL without the fragment, as WebView2 spells it.
    document: RefCell<Vec<u16>>,
    page: RefCell<Page>,
    pub blocked: Cell<u32>,
    /// The current page came from a form submission.
    pub post: Cell<bool>,
    /// ContentLoading has fired for the current page, so a snapshot shows the right one.
    pub loaded: Cell<bool>,
    downloads: Cell<u32>,
}

impl Shared {
    fn send(&self, e: WebEvent) {
        crate::window::post_web(self.id, self.gen, e);
    }
    pub fn downloading(&self) -> bool {
        self.downloads.get() > 0
    }
}

type Unhook = Box<dyn FnOnce()>;

/// A controller and its page. Must be closed with `close`.
pub struct View {
    env: Env,
    ctl: ICoreWebView2Controller,
    core: ICoreWebView2,
    pub shared: Rc<Shared>,
    unhook: RefCell<Vec<Unhook>>,
    /// The script that puts the session storage back, until the first page is there.
    first: Rc<RefCell<Option<String>>>,
    /// How many pixels at the page's top move the window, and the script that knows it.
    grip: Rc<RefCell<(Option<i32>, Option<String>)>>,
    open: Rc<Open>,
}

/// Adds a handler and remembers how to take it off again before `Close`.
macro_rules! hook {
    ($list:ident, $obj:expr, $add:ident, $remove:ident, $handler:ident, $f:expr) => {{
        let o = $obj.clone();
        let handler = $handler::create(Box::new($f));
        let mut token = 0i64;
        // SAFETY: the handler owns everything it captures and runs on this thread; the token
        // is only used to remove this same handler.
        if unsafe { o.$add(&handler, &mut token) }.is_ok() {
            // SAFETY: as above.
            $list.push(Box::new(move || drop(unsafe { o.$remove(token) })));
        }
    }};
}

fn fetch_icon(core: &ICoreWebView2_15, shared: &Rc<Shared>) -> windows::core::Result<()> {
    let s = shared.clone();
    let done = GetFaviconCompletedHandler::create(Box::new(move |_, stream| {
        let png = stream.and_then(|x| crate::ui::wic::read_stream(&x).ok()).unwrap_or_default();
        s.send(WebEvent::Favicon(png));
        Ok(())
    }));
    // SAFETY: `core` is live for the call, which keeps its own reference to the handler.
    unsafe { core.GetFavicon(COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG, &done) }
}

/// The page scripts Edge hasn't confirmed yet, and what waits for that.
#[derive(Default)]
struct Open {
    count: Cell<u32>,
    last: Cell<Option<Box<dyn FnOnce()>>>,
}
/// One of them. Edge lets go of it with its answer, or when its process is gone.
struct Asked(Rc<Open>);
impl Drop for Asked {
    fn drop(&mut self) {
        self.0.count.update(|n| n - 1);
        if self.0.count.get() == 0 {
            self.0.last.take().into_iter().for_each(later);
        }
    }
}

impl View {
    fn new(env: Env, ctl: ICoreWebView2Controller, id: u64, gen: u32) -> Result<View> {
        // SAFETY: the controller was just handed to us and is live.
        let core = unsafe { ctl.CoreWebView2()? };
        let shared = Rc::new(Shared {
            id,
            gen,
            document: RefCell::default(),
            page: RefCell::new(Page { lite: false, allowed: false }),
            blocked: Cell::new(0),
            post: Cell::new(false),
            loaded: Cell::new(false),
            downloads: Cell::new(0),
        });
        let v = View { env, ctl, core, shared, unhook: RefCell::default(), first: Rc::default(), grip: Rc::default(), open: Rc::default() };
        v.configure();
        let mut list = Vec::new();
        v.hook_page(&mut list);
        v.hook_requests(&mut list);
        v.hook_window(&mut list);
        *v.unhook.borrow_mut() = list;
        Ok(v)
    }

    fn configure(&self) {
        // SAFETY: plain property writes on live interfaces. Failures leave the default in place.
        unsafe {
            if let Ok(s) = self.core.Settings() {
                let _ = s.SetIsStatusBarEnabled(false);
                let _ = s.SetIsWebMessageEnabled(true);
                let _ = s.SetAreHostObjectsAllowed(false);
                if let Ok(s) = s.cast::<ICoreWebView2Settings6>() {
                    let _ = s.SetIsSwipeNavigationEnabled(false);
                }
            }
            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new({
                let asked = self.asked();
                move |_, _| {
                    let _ = &asked;
                    Ok(())
                }
            }));
            let _ = self.core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(crate::ghost::scripts::NO_MUTED_AUTOPLAY), &done);
            if app_info::options().automation {
                if let Ok(p) = self.profile() {
                    let _ = p.SetDefaultDownloadFolderPath(&HSTRING::from(app_info::data_dir().join("Downloads").as_os_str()));
                }
                if let Ok(c) = self.core.cast::<ICoreWebView2_8>() {
                    let _ = c.SetIsMuted(true);
                }
            }
        }
    }

    fn profile(&self) -> Result<ICoreWebView2Profile> {
        // SAFETY: plain property read.
        unsafe { self.core.cast::<ICoreWebView2_13>()?.Profile() }
    }

    fn hook_page(&self, list: &mut Vec<Unhook>) {
        let core = &self.core;
        let s = self.shared.clone();
        hook!(list, core, add_NavigationStarting, remove_NavigationStarting, NavigationStartingEventHandler, move |w, a| {
            let (Some(w), Some(a)) = (w, a) else { return Ok(()) };
            // SAFETY: event arguments are valid during the event.
            let url = string(|p| unsafe { a.Uri(p) });
            let host = matcher::host(&url).unwrap_or_default();
            let page = block::rules(|r| r.page(&host));
            // SAFETY: as above. Set here, so it already counts for the navigation that's starting.
            unsafe { w.Settings()?.SetIsScriptEnabled(!page.lite)? };
            *s.page.borrow_mut() = page;
            *s.document.borrow_mut() = url.split('#').next().unwrap_or("").encode_utf16().collect();
            s.blocked.set(0);
            s.post.set(false);
            s.loaded.set(false);
            s.send(WebEvent::NavStarting(url));
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_ContentLoading, remove_ContentLoading, ContentLoadingEventHandler, move |_, _| {
            s.loaded.set(true);
            s.send(WebEvent::ContentLoading);
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_SourceChanged, remove_SourceChanged, SourceChangedEventHandler, move |w, _| {
            read_history(w, &s);
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_HistoryChanged, remove_HistoryChanged, HistoryChangedEventHandler, move |w, _| {
            read_history(w, &s);
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_NavigationCompleted, remove_NavigationCompleted, NavigationCompletedEventHandler, move |w, a| {
            let Some(a) = a else { return Ok(()) };
            let mut e = COREWEBVIEW2_WEB_ERROR_STATUS::default();
            // SAFETY: event arguments are valid during the event.
            let ok = unsafe {
                a.WebErrorStatus(&mut e)?;
                flag(|b| a.IsSuccess(b))
            };
            let canceled = e == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED;
            read_history(w, &s);
            s.send(WebEvent::NavCompleted { ok, canceled, status: error_text(e).into() });
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_DocumentTitleChanged, remove_DocumentTitleChanged, DocumentTitleChangedEventHandler, move |w, _| {
            if let Some(w) = w {
                // SAFETY: the sender is live during the event.
                s.send(WebEvent::Title(string(|p| unsafe { w.DocumentTitle(p) })));
            }
            Ok(())
        });
        if let Ok(core) = core.cast::<ICoreWebView2_2>() {
            let s = self.shared.clone();
            hook!(list, core, add_DOMContentLoaded, remove_DOMContentLoaded, DOMContentLoadedEventHandler, move |_, _| {
                s.send(WebEvent::DomLoaded);
                Ok(())
            });
        }
        if let Ok(core) = core.cast::<ICoreWebView2_15>() {
            let s = self.shared.clone();
            let c = core.clone();
            hook!(list, core, add_FaviconChanged, remove_FaviconChanged, FaviconChangedEventHandler, move |_, _| fetch_icon(&c, &s));
        }
        if let Ok(core) = core.cast::<ICoreWebView2_8>() {
            let s = self.shared.clone();
            let c = core.clone();
            hook!(list, core, add_IsDocumentPlayingAudioChanged, remove_IsDocumentPlayingAudioChanged, IsDocumentPlayingAudioChangedEventHandler, move |_, _| {
                // SAFETY: as above.
                s.send(WebEvent::Audio(flag(|b| unsafe { c.IsDocumentPlayingAudio(b) })));
                Ok(())
            });
        }
    }

    /// The blocker. Every request of every frame and worker passes through here.
    fn hook_requests(&self, list: &mut Vec<Unhook>) {
        // SAFETY: registers a filter on a live view; the older call is the fallback.
        unsafe {
            let all = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
            let star = windows::core::w!("*");
            let r = self.core.cast::<ICoreWebView2_22>().and_then(|c| {
                c.AddWebResourceRequestedFilterWithRequestSourceKinds(star, all, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL)
            });
            if r.is_err() {
                #[allow(deprecated)]
                let _ = self.core.AddWebResourceRequestedFilter(star, all);
            }
        }
        let s = self.shared.clone();
        let env = self.env.0.clone();
        hook!(list, self.core, add_WebResourceRequested, remove_WebResourceRequested, WebResourceRequestedEventHandler, move |_, a| {
            let Some(a) = a else { return Ok(()) };
            // SAFETY: event arguments are valid during the event; the URI is freed below.
            unsafe {
                let req = a.Request()?;
                let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                a.ResourceContext(&mut ctx)?;
                let mut uri = PWSTR::null();
                req.Uri(&mut uri)?;
                let url = uri.as_wide();
                let url = &url[..url.iter().position(|c| *c == u16::from(b'#')).unwrap_or(url.len())];
                let mut buf = [0u8; 256];
                let host = matcher::host_utf16(url, &mut buf);
                let main_document = ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT && *s.document.borrow() == url;
                let blocked = host.is_some_and(|host| {
                    let font_or_media = ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT || ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA;
                    let page = s.page.borrow();
                    block::rules(|r| r.blocks(&Request { host, main_document, font_or_media }, &page))
                });
                CoTaskMemFree(Some(uri.0.cast()));
                if main_document && string(|p| req.Method(p)) == "POST" {
                    s.post.set(true);
                }
                if blocked {
                    a.SetResponse(&env.CreateWebResourceResponse(None, 403, windows::core::w!("Blocked"), windows::core::w!(""))?)?;
                    s.blocked.set(s.blocked.get() + 1);
                    s.send(WebEvent::Blocked);
                }
            }
            Ok(())
        });
    }

    fn hook_window(&self, list: &mut Vec<Unhook>) {
        let core = &self.core;
        let s = self.shared.clone();
        hook!(list, self.ctl, add_AcceleratorKeyPressed, remove_AcceleratorKeyPressed, AcceleratorKeyPressedEventHandler, move |_, a| {
            let Some(a) = a else { return Ok(()) };
            let (mut kind, mut vk) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
            // SAFETY: event arguments are valid during the event.
            unsafe {
                a.KeyEventKind(&mut kind)?;
                a.VirtualKey(&mut vk)?;
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN {
                    if let Some(act) = keys::shortcut(vk as u16, keys::Mods::now()) {
                        a.SetHandled(true)?;
                        s.send(WebEvent::Shortcut(act));
                    } else if vk == u32::from(VK_ESCAPE.0) && crate::ui::win::mouse_down() {
                        // A tab may be under way.
                        s.send(WebEvent::Shortcut(keys::Action::Escape));
                    }
                }
            }
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, self.ctl, add_ZoomFactorChanged, remove_ZoomFactorChanged, ZoomFactorChangedEventHandler, move |c, _| {
            let mut z = 1.0;
            if let Some(c) = c {
                // SAFETY: the sender is live during the event.
                unsafe { c.ZoomFactor(&mut z)? };
                s.send(WebEvent::Zoom(z));
            }
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, self.ctl, add_GotFocus, remove_GotFocus, FocusChangedEventHandler, move |_, _| {
            s.send(WebEvent::Focused);
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_WebMessageReceived, remove_WebMessageReceived, WebMessageReceivedEventHandler, move |_, a| {
            let Some(a) = a else { return Ok(()) };
            // SAFETY: event arguments are valid during the event.
            let (json, url) = (string(|p| unsafe { a.WebMessageAsJson(p) }), string(|p| unsafe { a.Source(p) }));
            // The address comes from the engine, not from the page.
            let site = || crate::storage::vault::site(&url);
            match serde_json::from_str(&json) {
                Ok(Said::Strip { on }) => s.send(WebEvent::Strip(on)),
                Ok(Said::Drag { y }) => s.send(WebEvent::Drag(y)),
                Ok(Said::Form) => site().into_iter().for_each(|h| s.send(WebEvent::Form(h))),
                Ok(Said::Login { u, p }) if !p.is_empty() => site().into_iter().for_each(|h| s.send(WebEvent::Login(h, u.clone(), p.clone()))),
                _ => {}
            }
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_NewWindowRequested, remove_NewWindowRequested, NewWindowRequestedEventHandler, move |_, a| {
            let Some(a) = a else { return Ok(()) };
            // SAFETY: event arguments are valid during the event, and after it through the deferral.
            unsafe {
                let url = string(|p| a.Uri(p));
                let allowed = flag(|b| a.IsUserInitiated(b));
                let background = crate::ui::win::background_click();
                a.SetHandled(true)?;
                let popup = if allowed && !background {
                    a.GetDeferral().ok().map(|deferral| Popup { args: a.clone(), deferral })
                } else {
                    None
                };
                s.send(WebEvent::NewWindow { url, popup, background, allowed });
            }
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_ContainsFullScreenElementChanged, remove_ContainsFullScreenElementChanged, ContainsFullScreenElementChangedEventHandler, move |w, _| {
            if let Some(w) = w {
                // SAFETY: the sender is live during the event.
                s.send(WebEvent::Fullscreen(flag(|b| unsafe { w.ContainsFullScreenElement(b) })));
            }
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_WindowCloseRequested, remove_WindowCloseRequested, WindowCloseRequestedEventHandler, move |_, _| {
            s.send(WebEvent::CloseRequested);
            Ok(())
        });
        let s = self.shared.clone();
        hook!(list, core, add_ProcessFailed, remove_ProcessFailed, ProcessFailedEventHandler, move |_, a| {
            let Some(a) = a else { return Ok(()) };
            let mut k = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            // SAFETY: event arguments are valid during the event.
            unsafe { a.ProcessFailedKind(&mut k)? };
            match k {
                COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => s.send(WebEvent::Failed(Failure::Browser)),
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => s.send(WebEvent::Failed(Failure::Renderer)),
                // A dead iframe shows its own notice, and GPU and utility processes restart themselves.
                _ => app_info::log(&format!("process failed, kind {}", k.0)),
            }
            Ok(())
        });
        if let Ok(core) = core.cast::<ICoreWebView2_4>() {
            let s = self.shared.clone();
            hook!(list, core, add_DownloadStarting, remove_DownloadStarting, DownloadStartingEventHandler, move |_, a| {
                if let Some(a) = a {
                    // SAFETY: event arguments are valid during the event. WebView2's own UI stays on.
                    watch_download(&s, &unsafe { a.DownloadOperation()? });
                }
                Ok(())
            });
        }
    }

    // ---- what the app asks of a view ----

    pub fn navigate(&self, url: &str) -> bool {
        // SAFETY: the string outlives the call.
        unsafe { self.core.Navigate(&HSTRING::from(url)) }.is_ok()
    }
    /// Asks for the page's icon again. The engine now and then misses telling about the first one.
    pub fn ask_icon(&self) {
        if let Ok(core) = self.core.cast::<ICoreWebView2_15>() {
            let _ = fetch_icon(&core, &self.shared);
        }
    }
    pub fn reload(&self) {
        // SAFETY: plain method call on a live view.
        let _ = unsafe { self.core.Reload() };
    }
    pub fn stop(&self) {
        // SAFETY: as above.
        let _ = unsafe { self.core.Stop() };
    }
    /// Jumps within the controller's own history.
    pub fn go_native(&self, id: i64) {
        self.cdp("Page.navigateToHistoryEntry", &format!("{{\"entryId\":{id}}}"));
    }
    pub fn cdp(&self, method: &str, args: &str) {
        self.ask(method, args, |_| ());
    }
    /// The same with an answer, as JSON; empty if it failed.
    pub fn ask(&self, method: &str, args: &str, done: impl FnOnce(String) + 'static) {
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, json| {
            done(json);
            Ok(())
        }));
        // SAFETY: strings outlive the call.
        let _ = unsafe { self.core.CallDevToolsProtocolMethod(&HSTRING::from(method), &HSTRING::from(args), &done) };
    }
    pub fn devtools(&self) {
        // SAFETY: plain method call.
        let _ = unsafe { self.core.OpenDevToolsWindow() };
    }
    pub fn browser_pid(&self) -> u32 {
        let mut p = 0;
        // SAFETY: `p` is a live local.
        let _ = unsafe { self.core.BrowserProcessId(&mut p) };
        p
    }
    /// Tells every process of the browser that memory is short, so they drop their caches. Closed
    /// pages otherwise leave tens of MB behind in the browser and GPU processes.
    pub fn drop_caches(&self, hard: bool) {
        let level = if hard { "critical" } else { "moderate" };
        self.cdp("Memory.simulatePressureNotification", &format!("{{\"level\":\"{level}\"}}"));
    }
    /// Stops the service workers no open page uses: those of closed pages, which otherwise keep
    /// their renderer for a minute or more. Extensions look after theirs themselves.
    pub fn stop_idle_workers(self: &Rc<Self>) {
        let said = Rc::new(RefCell::new(Vec::<Value>::new()));
        let mut hooks = Vec::new();
        for name in ["workerRegistrationUpdated", "workerVersionUpdated"] {
            // SAFETY: the string outlives the call.
            let Ok(r) = (unsafe { self.core.GetDevToolsProtocolEventReceiver(&HSTRING::from(format!("ServiceWorker.{name}"))) }) else { return };
            let said = said.clone();
            let h = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, a| {
                if let Some(a) = a {
                    let mut p = PWSTR::null();
                    // SAFETY: `p` receives a string that `take_pwstr` frees.
                    let json = unsafe { a.ParameterObjectAsJson(&mut p).map(|()| take_pwstr(p))? };
                    said.borrow_mut().extend(serde_json::from_str::<Value>(&json));
                }
                Ok(())
            }));
            let mut token = 0;
            // SAFETY: `token` is a live local; the handler is taken off again below.
            if unsafe { r.add_DevToolsProtocolEventReceived(&h, &mut token) }.is_ok() {
                hooks.push((r, token));
            }
        }
        let v = self.clone();
        // It reports all there are before it answers.
        self.ask("ServiceWorker.enable", "{}", move |_| {
            for (r, token) in hooks {
                // SAFETY: the token is from this receiver.
                let _ = unsafe { r.remove_DevToolsProtocolEventReceived(token) };
            }
            for id in idle_workers(&said.take()) {
                v.cdp("ServiceWorker.stopWorker", &json!({ "versionId": id }).to_string());
            }
            v.cdp("ServiceWorker.disable", "{}");
        });
    }
    /// Stops every service worker of the profile. They start again on demand.
    pub fn stop_workers(&self) {
        for m in ["enable", "stopAllWorkers", "disable"] {
            self.cdp(&format!("ServiceWorker.{m}"), "{}");
        }
    }
    /// Identifies the page's main frame in the process list.
    pub fn frame_id(&self) -> Option<u32> {
        let mut id = 0;
        // SAFETY: `id` is a live local.
        unsafe { self.core.cast::<ICoreWebView2_20>().ok()?.FrameId(&mut id).ok()? };
        Some(id)
    }

    pub fn set_bounds(&self, w: i32, h: i32) {
        // SAFETY: plain property write.
        let _ = unsafe { self.ctl.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h }) };
    }
    pub fn set_background(&self, rgb: u32) {
        let c = COREWEBVIEW2_COLOR { A: 255, R: (rgb >> 16) as u8, G: (rgb >> 8) as u8, B: rgb as u8 };
        // SAFETY: plain property write.
        let _ = unsafe { self.ctl.cast::<ICoreWebView2Controller2>().and_then(|x| x.SetDefaultBackgroundColor(c)) };
    }
    pub fn moved(&self) {
        // SAFETY: plain method call.
        let _ = unsafe { self.ctl.NotifyParentWindowPositionChanged() };
    }
    pub fn set_visible(&self, on: bool) {
        // SAFETY: plain property write.
        let _ = unsafe { self.ctl.SetIsVisible(on) };
    }
    pub fn focus(&self) {
        // SAFETY: plain method call.
        let _ = unsafe { self.ctl.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
    }
    pub fn set_zoom(&self, z: f64) {
        // SAFETY: plain property write.
        let _ = unsafe { self.ctl.SetZoomFactor(z) };
    }

    /// Suspends a hidden page. Also sets its memory target to Low by itself.
    pub fn suspend(&self, done: impl FnOnce(bool) + 'static) {
        let h = TrySuspendCompletedHandler::create(Box::new(move |hr, ok| {
            done(hr.is_ok() && ok);
            Ok(())
        }));
        // SAFETY: the callback owns what it captures and runs on this thread.
        let _ = unsafe { self.core.cast::<ICoreWebView2_3>().and_then(|c| c.TrySuspend(&h)) };
    }
    pub fn resume(&self) {
        // SAFETY: plain method call; fails harmlessly if the page isn't suspended.
        let _ = unsafe { self.core.cast::<ICoreWebView2_3>().and_then(|c| c.Resume()) };
    }
    /// Edge's own tracking prevention. One switch for the whole profile, so for every tab.
    pub fn set_tracking_prevention(&self, on: bool) {
        let level = if on { COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT } else { COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE };
        // SAFETY: plain property write.
        let _ = unsafe { self.profile().and_then(|p| p.cast::<ICoreWebView2Profile3>()).and_then(|p| p.SetPreferredTrackingPreventionLevel(level)) };
    }
    /// What pages are told when they ask for light or dark. One setting for the whole profile.
    pub fn set_scheme(&self, theme: ThemeChoice) {
        let s = match theme {
            ThemeChoice::System => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
            ThemeChoice::Light => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            ThemeChoice::Dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
        };
        // SAFETY: plain property write.
        let _ = unsafe { self.profile().and_then(|p| p.SetPreferredColorScheme(s)) };
    }
    /// For tabs that run hidden. Never mixed with `suspend`, as Microsoft advises.
    pub fn set_low_memory(&self, low: bool) {
        let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
        // SAFETY: plain property write.
        let _ = unsafe { self.core.cast::<ICoreWebView2_19>().and_then(|c| c.SetMemoryUsageTargetLevel(level)) };
    }

    /// Runs a script and returns its result as JSON.
    pub fn script(&self, js: &str, done: impl FnOnce(Option<String>) + 'static) {
        let h = ExecuteScriptCompletedHandler::create(Box::new(move |hr, json| {
            done(hr.ok().map(|()| json));
            Ok(())
        }));
        // SAFETY: the string outlives the call; if it fails the callback is simply dropped.
        let _ = unsafe { self.core.ExecuteScript(&HSTRING::from(js), &h) };
    }

    /// Sets how many pixels at the top of every page from now on move the window.
    pub fn set_grip(&self, px: i32) {
        let (before, old) = {
            let mut g = self.grip.borrow_mut();
            if g.0 == Some(px) {
                return;
            }
            (g.0.replace(px), g.1.take())
        };
        let (grip, core) = (self.grip.clone(), self.core.clone());
        let asked = self.asked();
        let h = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, id| {
            let _ = &asked;
            let mut g = grip.borrow_mut();
            if g.0 == Some(px) && g.1.is_none() {
                g.1 = Some(id);
            } else {
                // It changed again before this answer.
                drop(g);
                // SAFETY: the string outlives the call.
                let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
            }
            Ok(())
        }));
        // SAFETY: the strings outlive the calls.
        unsafe {
            if let Some(id) = old {
                let _ = self.core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id));
            }
            let _ = self.core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(crate::ghost::scripts::page(px)), &h);
            if before.is_some() {
                let _ = self.core.PostWebMessageAsJson(&HSTRING::from(format!("{{\"grip\":{px}}}")));
            }
        }
    }
    /// Runs a script before anything else in the next page, once.
    pub fn first_script(&self, js: &str) {
        let first = self.first.clone();
        let asked = self.asked();
        let h = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, id| {
            let _ = &asked;
            *first.borrow_mut() = Some(id);
            Ok(())
        }));
        // SAFETY: the string outlives the call.
        let _ = unsafe { self.core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(js), &h) };
    }
    pub fn drop_first_script(&self) {
        if let Some(id) = self.first.take() {
            // SAFETY: the string outlives the call.
            let _ = unsafe { self.core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
        }
    }

    /// Takes a JPEG of the visible page.
    pub fn snapshot(&self, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        // SAFETY: the stream is kept alive by the callback until the picture is written.
        unsafe {
            let Some(stream) = SHCreateMemStream(None) else { return done(None) };
            let keep: IStream = stream.clone();
            let h = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                done(hr.ok().and_then(|()| crate::ui::wic::read_stream(&keep).ok()).filter(|v| !v.is_empty()));
                Ok(())
            }));
            let _ = self.core.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG, &stream, &h);
        }
    }

    /// Takes the handlers off, closes the controller and lets go of everything.
    /// While Edge hasn't confirmed a page script yet, that has to wait: it would answer into what it
    /// has just freed and take Wisp down with it. `then` runs when it's closed.
    pub fn close(self: Rc<View>, then: impl FnOnce() + 'static) {
        for f in self.unhook.take() {
            f();
        }
        if self.open.count.get() > 0 {
            self.set_visible(false);
            let v = self.clone();
            self.open.last.set(Some(Box::new(move || v.close(then))));
            return;
        }
        // SAFETY: closing an already closed controller only returns an error.
        let _ = unsafe { self.ctl.Close() };
        then();
    }
    fn asked(&self) -> Asked {
        self.open.count.update(|n| n + 1);
        Asked(self.open.clone())
    }

    // ---- extensions ----

    /// Installs an unpacked extension folder. `done` gets an error text on failure.
    pub fn add_extension(&self, folder: &str, done: impl FnOnce(std::result::Result<String, String>) + 'static) {
        let h = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |hr, ext| {
            done(match (hr, ext) {
                // SAFETY: the extension object is live during the callback.
                (Ok(()), Some(e)) => Ok(string(|p| unsafe { e.Id(p) })),
                (Err(e), _) => Err(e.message()),
                _ => Err("no extension returned".into()),
            });
            Ok(())
        }));
        // SAFETY: the string outlives the call.
        let _ = unsafe {
            self.profile().and_then(|p| p.cast::<ICoreWebView2Profile7>()).and_then(|p| p.AddBrowserExtension(&HSTRING::from(folder), &h))
        };
    }

    /// Switches an installed extension on or off, or removes it (`None`).
    pub fn change_extension(&self, id: &str, enable: Option<bool>) {
        let id = id.to_string();
        // SAFETY: plain calls on live interfaces; callbacks own what they capture.
        unsafe {
            let h = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |_, list| {
                let Some(list) = list else { return Ok(()) };
                let mut n = 0;
                list.Count(&mut n)?;
                for i in 0..n {
                    let e = list.GetValueAtIndex(i)?;
                    if string(|p| e.Id(p)) != id {
                        continue;
                    }
                    match enable {
                        Some(on) => e.Enable(on, &BrowserExtensionEnableCompletedHandler::create(Box::new(|_| Ok(()))))?,
                        None => e.Remove(&BrowserExtensionRemoveCompletedHandler::create(Box::new(|_| Ok(()))))?,
                    }
                }
                Ok(())
            }));
            let _ = self.profile().and_then(|p| p.cast::<ICoreWebView2Profile7>()).and_then(|p| p.GetBrowserExtensions(&h));
        }
    }
}

#[derive(serde::Deserialize)]
struct CdpEntry {
    id: i64,
    url: String,
    #[serde(default)]
    title: String,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CdpHistory {
    current_index: usize,
    entries: Vec<CdpEntry>,
}

/// Asks the page for its own history list. WebView2 has no API for it, but DevTools does.
fn read_history(w: Option<ICoreWebView2>, s: &Rc<Shared>) {
    let (Some(w), s) = (w, s.clone()) else { return };
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, json| {
        if let Ok(h) = serde_json::from_str::<CdpHistory>(&json) {
            let list = h.entries.into_iter().map(|e| Native { id: e.id, url: e.url, title: e.title }).collect();
            s.send(WebEvent::History(list, h.current_index));
        }
        Ok(())
    }));
    // SAFETY: static strings; the callback owns what it captures.
    let _ = unsafe {
        w.CallDevToolsProtocolMethod(windows::core::w!("Page.getNavigationHistory"), windows::core::w!("{}"), &done)
    };
}

fn watch_download(s: &Rc<Shared>, op: &ICoreWebView2DownloadOperation) {
    fn info(op: &ICoreWebView2DownloadOperation) -> DownloadInfo {
        let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
        let mut total = 0;
        // SAFETY: plain property reads; out-pointers are live locals.
        unsafe {
            let _ = op.State(&mut st);
            let _ = op.TotalBytesToReceive(&mut total);
            DownloadInfo {
                path: string(|p| op.ResultFilePath(p)),
                done: st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
                failed: st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED,
                total,
            }
        }
    }
    s.downloads.set(s.downloads.get() + 1);
    s.send(WebEvent::Download(info(op)));
    let s = s.clone();
    let active = Cell::new(true);
    let mut token = 0;
    // The operation holds this handler until it ends, then both go away with it.
    let h = StateChangedEventHandler::create(Box::new(move |op, _| {
        let Some(op) = op else { return Ok(()) };
        let i = info(&op);
        if (i.done || i.failed) == active.get() {
            active.set(!active.get());
            s.downloads.set(if active.get() { s.downloads.get() + 1 } else { s.downloads.get().saturating_sub(1) });
        }
        s.send(WebEvent::Download(i));
        Ok(())
    }));
    // SAFETY: the operation is live; the handler owns what it captures.
    let _ = unsafe { op.add_StateChanged(&h, &mut token) };
}

/// Plain words for the error bar.
fn error_text(e: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match e {
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "The site's address couldn't be found",
        COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "You're offline",
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "The site took too long to answer",
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => "Couldn't connect to the site",
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET => "The connection was interrupted",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => "The site's security certificate isn't valid",
        _ => "The page couldn't be loaded",
    }
}

/// From what the engine says about service workers to those that run without a page of theirs.
fn idle_workers(said: &[Value]) -> Vec<String> {
    let all = |list: &'static str| said.iter().filter_map(move |v| v[list].as_array()).flatten();
    let own = |id: &Value| all("registrations").any(|r| r["registrationId"] == *id && r["scopeURL"].as_str().is_some_and(|u| u.starts_with("http")));
    all("versions")
        .filter(|v| v["runningStatus"] == "running" && v["controlledClients"].as_array().is_none_or(Vec::is_empty) && own(&v["registrationId"]))
        .filter_map(|v| v["versionId"].as_str().map(str::to_string))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_workers_without_a_page_are_idle() {
        let v = |id: &str, reg: &str, run: &str, pages: &[&str]| json!({ "versionId": id, "registrationId": reg, "runningStatus": run, "controlledClients": pages });
        let said = [
            json!({ "registrations": [{ "registrationId": "a", "scopeURL": "https://a.com/" }, { "registrationId": "e", "scopeURL": "chrome-extension://x/" }] }),
            json!({ "versions": [v("1", "a", "running", &[]), v("2", "a", "running", &["page"]), v("3", "a", "stopped", &[]), v("4", "e", "running", &[])] }),
        ];
        assert_eq!(idle_workers(&said), ["1"]);
        assert!(idle_workers(&[]).is_empty());
    }
}
