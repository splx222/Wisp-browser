"""The acceptance checks that run without measuring the whole machine's memory.

Usage: checks.py OUT name [name ...]   (names are the functions below without "check_")
"""
import base64, ctypes, http.server, json, os, shutil, signal, socket, struct, subprocess, sys, threading, time, urllib.request
from pathlib import Path
from ctypes import wintypes as w
from wispctl import EXE, Wisp, shot, u, k
from site_ import Handler, Site

OUT = Path(sys.argv[1])
site = Site()
results = []
EXE_HASTY = Path(os.environ.get("WISP_EXE", EXE))


def say(name, ok, detail=""):
    results.append(ok)
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}", flush=True)


def start(name, **kw):
    return Wisp(OUT / f"wisp-check-{name}", **kw)


def check_missing_runtime():
    """2: the friendly dialog, shown on a separate hidden desktop so nobody gets interrupted."""
    u.CreateDesktopW.restype = ctypes.c_void_p
    d = u.CreateDesktopW("WispTest", None, None, 0, 0x10000000, None)
    u.GetThreadDesktop.restype = ctypes.c_void_p
    home = u.GetThreadDesktop(k.GetCurrentThreadId())
    u.SetThreadDesktop(ctypes.c_void_p(d))
    try:
        missing_runtime(d)
    finally:
        # Later checks in this run look for their windows on the normal desktop.
        u.SetThreadDesktop(ctypes.c_void_p(home))


def missing_runtime(d):
    si = subprocess.STARTUPINFO()

    class SI(ctypes.Structure):
        _fields_ = [("cb", w.DWORD), ("r", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR), ("rest", w.DWORD * 8),
                    ("show", w.WORD), ("cb2", w.WORD), ("r2", ctypes.c_void_p), ("h", ctypes.c_void_p * 3)]

    class PI(ctypes.Structure):
        _fields_ = [("p", w.HANDLE), ("t", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]
    s, p = SI(), PI()
    s.cb, s.desktop = ctypes.sizeof(SI), "WispTest"
    cmd = ctypes.create_unicode_buffer(f'"{EXE}" --simulate-missing-runtime "--data-dir={OUT / "wisp-check-missing"}"')
    assert k.CreateProcessW(None, cmd, None, None, False, 0, None, None, ctypes.byref(s), ctypes.byref(p))
    found, texts = [], []
    E = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)

    def text(h):
        b = ctypes.create_unicode_buffer(400); u.GetWindowTextW(h, b, 400); return b.value

    def cb(h, _):
        q = w.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(q))
        c = ctypes.create_unicode_buffer(40); u.GetClassNameW(h, c, 40)
        if q.value == p.pid and u.IsWindowVisible(h) and c.value == "#32770":
            found.append(h)
        return True
    for _ in range(50):
        time.sleep(.1); u.EnumDesktopWindows(ctypes.c_void_p(d), E(cb), 0)
        if found: break
    time.sleep(1.5)
    code = w.DWORD(); k.GetExitCodeProcess(p.p, ctypes.byref(code))
    alive = code.value == 259
    if found:
        u.EnumChildWindows(found[0], E(lambda h, _: texts.append(text(h)) or True), 0)
        title = text(found[0]); shot(found[0], OUT / "missing.png")
        u.PostMessageW(found[0], 0x10, 0, 0)
    k.WaitForSingleObject(p.p, 5000); k.GetExitCodeProcess(p.p, ctypes.byref(code))
    say("2 missing runtime shows the dialog", bool(found) and alive and code.value != 259,
        f"title {title if found else None!r}, buttons {[t for t in texts if t]}, exit code {code.value}")


def check_revive():
    """5: scroll and text come back, passwords and card fields don't."""
    with start("revive") as a:
        a.do("unloadafter Never")
        a.do("go https://en.wikipedia.org/wiki/World_War_II"); a.loaded(0); time.sleep(1.5)
        a.js("scrollTo(0,document.documentElement.scrollHeight/2);1"); time.sleep(.8)
        y0, h = a.js("[scrollY,innerHeight]")
        a.do("newtab " + site.url("form", "/form")); a.loaded(1)
        a.js("""q.value='ghost tabs';document.querySelector('[name=who]').value='someone';notes.value='line 1\\nline 2 "quoted"';pick.selectedIndex=2;ok.checked=true;
                pw.value='hunter2-secret';card.value='4242-secret';code.value='123-secret';hid.value='hid-secret';scrollTo(0,300);1""".replace("\n", " "))
        a.do("newtab " + site.url("other")); a.loaded(2); time.sleep(.5)
        a.do("unload 0"); a.do("unload 1"); time.sleep(.5)
        st = [t["state"] for t in a.state()["tabs"]]
        a.do("select 0"); a.loaded(0); time.sleep(1.5)
        y1 = a.js("scrollY")
        say("5 scroll restored on a long article", abs(y1 - y0) < h, f"{y0:.0f} -> {y1:.0f}, screen {h:.0f}, states before {st}")
        a.do("select 1"); a.loaded(1); time.sleep(1)
        v = a.js("[q.value,document.querySelector('[name=who]').value,notes.value,pick.selectedIndex,ok.checked,scrollY]")
        say("5 typed text restored", v == ["ghost tabs", "someone", 'line 1\nline 2 "quoted"', 2, True, 300], str(v))
        p = a.js("[pw.value,card.value,code.value,hid.value]")
        say("5 password, card, code and hidden fields not restored", p == [""] * 4, str(p))
        a.do("select 2"); time.sleep(.5); a.quit()
        hits = [str(f.relative_to(a.data)) for f in a.data.rglob("*") if f.is_file() and "Profile" not in f.parts and b"-secret" in f.read_bytes()]
        say("5 no secret in Wisp's own files", not hits, str(hits))


def check_switch():
    """6: snapshot within 100 ms, Paused comes back without a reload."""
    with start("switch") as a:
        a.do("unloadafter Never")
        urls = ["https://en.wikipedia.org/wiki/Moon", "https://github.com/rust-lang/rust", "https://www.rust-lang.org/", site.url("a")]
        ms = []
        a.do("go " + urls[0]); a.loaded(0)
        for i, x in enumerate(urls[1:], 1):
            a.do("newtab " + x); a.loaded(i); time.sleep(.7)
        for r in range(2):
            for i in range(len(urls)):
                if a.tab(i)["active"]: continue
                a.do(f"unload {i}"); a.wait(lambda: a.tab(i)["state"] == "Unloaded", 5)
                a.do(f"select {i}"); s = a.wait(lambda: (lambda s: s['switch_ms'] > 0 and s)(a.state()), 5); ms.append((round(s["switch_ms"], 1), s["stage"]["picture"])); a.loaded(i); time.sleep(.8)
        say("6 snapshot under 100 ms", len(ms) > 4 and all(m < 100 and p for m, p in ms), f"{[m for m, _ in ms]} ms")
        cur = next(i for i, t in enumerate(a.state()["tabs"]) if t["active"])
        a.js("window.mark=7;1"); n = a.state()["controllers_made"]
        a.do(f"select {(cur + 1) % 4}"); a.loaded((cur + 1) % 4); time.sleep(1.5)
        n = a.state()["controllers_made"]; t = a.tab(cur)
        a.do(f"select {cur}"); s = a.state()
        say("6 Paused comes back at once, no reload", t["state"] == "Paused" and t["suspended"] and s["tabs"][cur]["internal"] == "Live"
            and a.js("window.mark") == 7 and a.state()["controllers_made"] == n, f"{s['switch_ms']:.1f} ms")


def check_audio():
    """7: a tab playing YouTube and a Keep alive tab survive the smallest budget and Immediately."""
    with start("audio") as a:
        a.do("go https://www.youtube.com/watch?v=aqz-KE-bpKQ"); a.loaded(0); time.sleep(3)
        a.js("document.querySelector('video').play();1")
        a.wait(lambda: a.tab(0)["audio"], 30)
        t0 = a.js("document.querySelector('video').currentTime")
        a.do("newtab " + site.url("keep")); a.loaded(1); a.do("keepalive 1"); a.js("window.mark=7;1")
        a.do("newtab " + site.url("x")); a.loaded(2)
        a.do("unloadafter Immediately"); a.do("budget 300")
        seen = set()
        for _ in range(20):
            time.sleep(1); s = a.state(); seen.add((s["tabs"][0]["state"], s["tabs"][0]["suspended"], s["tabs"][1]["state"]))
        say("7 audio and Keep alive tabs stay Live over budget", seen == {("Live", False, "Live")}, f"{seen}, total {s['total_mb']} MB, budget 300")
        a.do("select 1"); say("7 Keep alive tab was never reloaded", a.js("window.mark") == 7)
        a.do("select 0"); t1 = a.js("document.querySelector('video').currentTime")
        say("7 the video kept playing", t1 - t0 > 18, f"{t0:.1f} s -> {t1:.1f} s")


class Cdp:
    """Just enough of a WebSocket client to read what DevTools' Network tab shows."""
    def __init__(self, url):
        host, path = url[5:].split("/", 1); h, p = host.split(":")
        self.s = socket.create_connection((h, int(p))); self.n = 0
        self.s.sendall(f"GET /{path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        while not self.s.recv(4096).endswith(b"\r\n\r\n"): pass
        self.b = b""

    def send(self, method, **params):
        self.n += 1; b = json.dumps({"id": self.n, "method": method, "params": params}).encode()
        self.s.sendall(b"\x81" + (bytes([0x80 | len(b)]) if len(b) < 126 else b"\xfe" + struct.pack(">H", len(b))) + b"\0\0\0\0" + b)

    def events(self, secs):
        end = time.time() + secs
        while True:
            b = self.b
            if len(b) > 1:
                n, at = b[1] & 127, 2
                if n > 125:
                    size = 2 if n == 126 else 8
                    n, at = int.from_bytes(b[2:2 + size], "big"), 2 + size
                if len(b) >= at + n and len(b) >= at:
                    self.b = b[at + n:]
                    yield json.loads(b[at:at + n])
                    continue
            if (left := end - time.time()) <= 0:
                return
            self.s.settimeout(left)
            try:
                self.b += self.s.recv(1 << 16)
            except TimeoutError:
                return


def check_blocking():
    """8: count on a news site, 403 in the network log, per-site allow."""
    port = 9400 + os.getpid() % 500
    os.environ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = f"--remote-debugging-port={port}"
    try:
        a = start("blocking")
        a.do("go " + site.url("frames", "/iframe")); a.loaded(0)
        t = next(t for t in json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json")) if t["type"] == "page")
    finally:
        del os.environ["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"]
    with a:
        c = Cdp(t["webSocketDebuggerUrl"]); c.send("Network.enable")
        names = [x.strip() for x in open(Path(__file__).parents[2] / "assets/blocklists/domains.txt", encoding="utf8") if x.strip() and x[0] != "#"]
        names = names[::len(names) // 11][:11] + ["securepubads.g.doubleclick.net"]
        def fetches(hosts):
            """host -> HTTP status, or the error the network log shows."""
            c.send("Runtime.evaluate", expression=f"for(const h of {json.dumps(hosts)})fetch('https://'+h+'/',{{mode:'no-cors'}}).catch(()=>0)")
            out, ids = {}, {}
            for e in c.events(3):
                m, p = e.get("method"), e.get("params", {})
                if m == "Network.requestWillBeSent": ids[p["requestId"]] = p["request"]["url"].split("/")[2]
                if m == "Network.responseReceived": out[p["response"]["url"].split("/")[2]] = p["response"]["status"]
                if m == "Network.loadingFailed" and p["requestId"] in ids: out.setdefault(ids[p["requestId"]], p["errorText"])
            return {h: out.get(h) for h in hosts}
        got = fetches(names + ["example.com"]); ex = got.pop("example.com")
        by403 = [h for h, r in got.items() if r == 403]; edge = [h for h, r in got.items() if r == "net::ERR_BLOCKED_BY_CLIENT"]
        say("8 listed domains return 403 in the network log", by403 and len(by403) + len(edge) == len(got) and ex == 200,
            f"{len(by403)} of {len(got)} got Wisp's 403, {len(edge)} were stopped by Edge's tracking prevention before that {edge}, example.com {ex}")
        say("8 the shield counts them", a.tab(0)["blocked"] >= len(by403), f"count {a.tab(0)['blocked']}")
        a.do("allow"); time.sleep(1); a.loaded(0)
        got = fetches(["securepubads.g.doubleclick.net"])
        say("8 'allow this site' lifts Edge's blocking as well", all(r not in (None, 403, "net::ERR_BLOCKED_BY_CLIENT") for r in got.values()), str(got)); a.do("allow"); time.sleep(1); a.loaded(0)
        got = fetches(["securepubads.g.doubleclick.net"]); say("8 and it comes back", list(got.values())[0] in (403, "net::ERR_BLOCKED_BY_CLIENT"), str(got))
        a.do("go https://www.theguardian.com/international"); time.sleep(1); a.loaded(0); time.sleep(4); shot(a.h, OUT / "news.png")
        n = a.tab(0)["blocked"]; x = "The Guardian"
        a.do("go https://edition.cnn.com/"); time.sleep(1); a.loaded(0); time.sleep(4)
        m = a.tab(0)["blocked"]; shot(a.h, OUT / "news2.png")
        say("8 blocked count on news sites", n > 0 and m > 0, f"{x} {n}, CNN {m}")
        a.do("allow"); time.sleep(1); a.loaded(0); time.sleep(3)
        z = a.tab(0)["blocked"]; a.do("allow"); time.sleep(1); a.loaded(0); time.sleep(3); b = a.tab(0)["blocked"]
        say("8 'allow this site' lets everything through, and back", z == 0 and b > 0, f"allowed: {z}, blocked again: {b}")


def check_lite():
    """9: noscript content shows, the renderer is smaller, the choice is remembered per site."""
    with start("lite") as a:
        a.do("go https://edition.cnn.com/"); time.sleep(1); a.loaded(0); time.sleep(8)
        full = a.wait(lambda: a.tab(0)["memory"], 15)[0]
        a.do("act lite"); time.sleep(1.5); a.loaded(0); time.sleep(6)
        lite = a.wait(lambda: a.tab(0)["memory"], 15)[0]
        say("9 Lite uses clearly less memory", a.tab(0)["lite"] and lite < full * .7, f"CNN front page: Full {full} MB, Lite {lite} MB"); shot(a.h, OUT / "lite.png")
        a.do("newtab " + site.url("lite", "/noscript")); a.loaded(1)
        off = a.js("getComputedStyle(document.querySelector('#js')).display+'|'+document.body.innerText")
        a.do("act lite"); time.sleep(.8); a.loaded(1)
        on = a.js("getComputedStyle(document.querySelector('#js')).display+'|'+document.body.innerText")
        say("9 noscript text shows in Lite only", "Scripts are off" in on and "ran" not in on and "Scripts are off" not in off and "ran" in off, f"Full {off!r}, Lite {on!r}")
        a.do("newtab " + site.url("lite", "/noscript?2")); a.loaded(2); two = a.js("document.body.innerText")
        a.do("newtab " + site.url("plain", "/noscript")); a.loaded(3); other = a.js("document.body.innerText")
        say("9 remembered per site", "Scripts are off" in two and "ran" in other, "same site: Lite, other site: Full")
        a.do("select 1"); a.do("act lite"); time.sleep(.8); a.loaded(1)
        say("9 the shortcut flips it back", "ran" in a.js("document.body.innerText"))


def check_crash():
    """11: killed renderers turn their tabs into Crashed ones, Wisp goes on."""
    with start("crash") as a:
        a.do("unloadafter Never"); a.do("go " + site.url("bad")); a.loaded(0)
        a.do("newtab " + site.url("bad", "/form")); a.loaded(1); time.sleep(.5)
        a.do("select 0"); time.sleep(.5); a.do("select 1"); time.sleep(3)
        s = a.wait(lambda: (lambda s: any(p["pages"] for p in s["processes"]) and s)(a.state()), 15)
        pids = [p["pid"] for p in s["processes"] if p["kind"] == "Renderer"]
        for p in pids: os.kill(p, signal.SIGTERM)
        time.sleep(1.5); s = a.state(); shot(a.h, OUT / "crash.png")
        say("11 tabs of a killed renderer show Crashed with their snapshot", [t["state"] for t in s["tabs"]] == ["Crashed"] * 2 and s["stage"]["note"] and s["stage"]["picture"],
            f"{[t['state'] for t in s['tabs']]}, note {s['stage']['note']!r}, {len(pids)} renderer(s) killed")
        a.do("revive"); a.loaded(1); say("11 clicking brings the page back", a.tab(1)["state"] == "Live")


def check_hasty():
    """Tabs closed in the very moment their page is being made: Edge must not take Wisp down with it."""
    import random
    def one(seed, out):
        r = random.Random(seed)
        with start(f"hasty{seed}", exe=EXE_HASTY) as a:
            a.do("go " + site.url("one")); a.loaded(0); n = 0
            try:
                end = time.time() + 40
                while time.time() < end:
                    a.do("newtab " + site.url(f"h{n % 7}")); time.sleep(r.uniform(.08, .5)); a.do("close 1"); n += 1; time.sleep(r.choice((0, .05, .2)))
                    if n % 5 == 0: a.state()
                time.sleep(1); out.append((n, len(a.state()["tabs"]) == 1))
            except Exception: out.append((n, False))
    out = []; ts = [threading.Thread(target=one, args=(i, out)) for i in range(4)]; [t.start() for t in ts]; [t.join() for t in ts]
    say("closing tabs while their page is being made", len(out) == 4 and all(o for _, o in out), f"{out}")


def check_clean():
    """12: only tabs, field, page and the few buttons the user asked for."""
    with start("clean") as a:
        n = [x["act"] for x in a.wait(lambda: a.state()["nodes"], 10)]; shot(a.h, OUT / "clean.png")
        say("12 a fresh window has nothing but tab, field and the agreed buttons", all(x.split("(")[0] in ("Tab", "Field", "Memory", "Minimize", "Maximize", "CloseWindow", "NewTab", "ExtMenu", "Split", "Downloads") for x in n) and len(n) == 10, str(n))


def check_icons():
    """14: a black and a white favicon can be made out in both themes and layouts, Live and Unloaded."""
    with start("icons") as a:
        a.do("dpi 96"); a.do("size 900 600"); a.do("cursor 700 400"); a.do("unloadafter Immediately")
        for i, n in enumerate(("black", "white", "other")):  # Each icon first: a tab that's gone can't fetch it.
            a.do(("newtab " if i else "go ") + site.url(n)); a.loaded(i); a.wait(lambda: a.tab(i)["icon"], 10)
        a.wait(lambda: all(t["icon"] for t in a.state()["tabs"]), 10)
        at, r = w.POINT(), w.RECT(); u.ClientToScreen(a.h, ctypes.byref(at)); u.GetWindowRect(a.h, ctypes.byref(r))
        got = {}
        for layout in ("top", "side"):
            for theme in ("light", "dark"):
                a.do("colours " + theme)
                for live in (0, 1):
                    a.do(f"select {live}"); a.loaded(live); a.wait(lambda: not a.state()["moving"], 6, .02); time.sleep(.2); a.picture()
                    im = a.picture(OUT / f"icons-{layout}-{theme}-{live}.png").convert("L")
                    for i, n in enumerate([n for n in a.state()["nodes"] if n["act"].startswith("Tab(")][:2]):
                        # The left half of the icon: the badge is in the other one.
                        x, y = round(n["r"][0] + 10 + at.x - r.left), round(n["r"][1] + n["r"][3] / 2 - 8 + at.y - r.top - (2 if layout == "top" else 0))
                        lo, hi = im.crop((x + 1, y + 2, x + 8, y + 14)).getextrema()
                        got[f"{layout} {theme} {('black', 'white')[i]} {'live' if i == live else 'unloaded'}"] = hi - lo
            a.do("act layout")
        say("14 black and white icons show in both themes", min(got.values()) >= 70, str(got))


def check_layouts():
    """13: switching layouts leaves 20 mixed tabs alone, and it survives a restart."""
    with start("layouts") as a:
        a.do("unloadafter Never"); a.do("go " + site.url("t0")); a.loaded(0)
        for i in range(1, 17): a.do("bgtab " + site.url(f"t{i}"))
        for i in range(17, 20): a.do("newtab " + site.url(f"t{i}")); a.loaded(i)
        a.do("keepalive 17"); a.do("pin 5"); a.do("select 10"); a.loaded(10); a.js("window.mark=7;1"); time.sleep(1.5)
        key = lambda: ([(t["id"], t["internal"], t["gen"], t["active"], t["suspended"], t["pinned"]) for t in a.state()["tabs"]], a.state()["controllers_made"])
        cur = next(i for i, t in enumerate(a.state()["tabs"]) if t["active"])
        k0 = key(); lay = [a.state()["layout"]]; same = True
        for _ in range(3):
            a.do("act layout"); time.sleep(.4); lay.append(a.state()["layout"]); same &= key() == k0
        a.do("sidebar icons"); time.sleep(.5); f1 = a.state()["folded"]; a.do("sidebar full"); time.sleep(.5); f2 = a.state()["folded"]
        a.do("act sidebar"); time.sleep(.5); f3 = a.state()["hidden"]; a.do("act sidebar"); time.sleep(.5); f4 = a.state()["hidden"]
        same &= key() == k0
        say("13 no tab reloads or changes state", same and a.js("window.mark") == 7, f"layouts {lay}, states {sorted({x[1] for x in k0[0]})}")
        say("13 the sidebar folds, unfolds, hides and comes back", (f1, f2, f3, f4) == (True, False, True, False))
        a.do("sidebar icons"); time.sleep(.3); order = [t["url"] for t in a.state()["tabs"]]; a.quit()
    with start("layouts", keep=True) as a:
        s = a.state(); on = next(i for i, t in enumerate(s["tabs"]) if t["active"])
        say("13 layout, fold, order, pin and selection survive a restart", s["layout"] == lay[-1] and s["folded"] and [t["url"] for t in s["tabs"]] == order and on == cur and s["tabs"][0]["pinned"], f"{s['layout']}, folded {s['folded']}")


def check_tabs():
    """Tabs come back after a restart, or don't: the user's choice."""
    urls = lambda a: [t["url"] for t in a.state()["tabs"]]
    chosen = lambda a: next(t["url"] for t in a.state()["tabs"] if t["active"])
    files = lambda a: [(a.data / "session.json").exists(), len(list((a.data / "Snapshots").iterdir()))]
    with start("tabs") as a:
        say("tabs: coming back is on to begin with", a.state()["restore_tabs"])
        a.do("go " + site.url("one", "/form")); a.loaded(0); a.js("q.value='hello';1")
        a.do("newtab"); a.do("newtab " + site.url("two")); a.loaded(2); a.do("newtab " + site.url("three")); a.loaded(3)
        a.do("select 2"); a.loaded(2); a.js("scrollTo(0,900);1"); time.sleep(.6); had = urls(a); a.quit()
    with start("tabs", keep=True) as a:
        a.loaded(1); now = urls(a); st = [t["state"] for t in a.state()["tabs"]]
        a.wait(lambda: a.js("scrollY") > 800, 8); y = a.js("scrollY")
        say("tabs: they come back with the same one visible, past an empty tab too", now == [had[0], had[2], had[3]] and chosen(a) == had[2] and st == ["Unloaded", "Live", "Unloaded"], f"{st}, scrolled to {y}")
        a.do("select 0"); a.loaded(0); a.wait(lambda: a.js("q.value") == "hello", 8); say("tabs: typed text comes back", a.js("q.value") == "hello")
        a.do("restoretabs off"); time.sleep(.3); f0 = files(a)[0]; a.quit(); f = files(a)
        say("tabs: switched off, nothing is kept on the disk", not f0 and f == [False, 0], f"session file and snapshots after closing: {f}")
    with start("tabs", keep=True) as a:
        s = a.state(); say("tabs: switched off, Wisp starts with an empty tab, and the choice stays", urls(a) == [""] and not s["restore_tabs"], str(urls(a)))
        a.do("go " + site.url("four")); a.loaded(0); a.do("restoretabs on"); a.quit()
    with start("tabs", keep=True) as a:
        say("tabs: switched on again, they come back", urls(a) == [site.url("four")], str(urls(a)))


def check_update():
    """Check for updates against a pretend GitHub, with a copy of Wisp that may replace itself."""
    import hashlib
    d = OUT / "update"; shutil.rmtree(d, ignore_errors=True); d.mkdir(parents=True); exe = d / "wisp.exe"; shutil.copy(EXE, exe)
    old, new = EXE.read_bytes(), EXE.read_bytes() + b"newer"
    path = "/splx222/Wisp-browser/releases/download/v9.1.0/wisp.exe"
    answer = {}; asked = []

    class GitHub(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            asked.append((self.path, dict(self.headers)))
            if self.path == "/repos/splx222/Wisp-browser/releases/latest":
                time.sleep(.3); code, body = answer.get("code", 200), json.dumps(answer.get("release", {})).encode()
            elif self.path == path:  # GitHub sends downloads on to another address.
                self.send_response(302); self.send_header("Location", "/blob"); self.send_header("Content-Length", "0"); return self.end_headers()
            else:
                code, body = 200, new
            self.send_response(code); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)

        def log_message(self, *a):
            pass

    hub = http.server.ThreadingHTTPServer(("127.0.0.1", 0), GitHub); threading.Thread(target=hub.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{hub.server_port}"
    def release(tag="v9.1.0", url=base + path, sha=hashlib.sha256(new).hexdigest(), size=len(new)):
        return {"tag_name": tag, "assets": [{"name": "wisp.exe", "browser_download_url": url, "size": size, "digest": "sha256:" + sha}]}
    with start("update", exe=exe, args=[f"--update-from={base}"]) as a:
        a.do("go " + site.url("one")); a.loaded(0); a.do("newtab " + site.url("two")); a.loaded(1); v = a.state()["version"]
        a.do("panel settings"); time.sleep(.6); n = [x["name"] for x in a.state()["panel_nodes"]]
        say("update: the button is at the top of Settings, and nothing was asked by itself", "Check for updates" in n[:6] and not asked, str(n[:6]))
        def ask(**kw):
            answer.clear(); answer.update(kw); before = a.state()["update"]; a.do("update"); mid = a.state()["update"]
            return mid, a.wait(lambda: (lambda x: x if "hecking" not in x and "ownloading" not in x else None)(a.state()["update"]), 20)
        mid, r = ask(code=404); say("update: nothing released yet means no update", "There is no update" in r and "Checking" in mid, f"{mid!r}, then {r!r}")
        for tag in (f"v{v}", "v0.0.9", "nightly"):
            r = ask(release=release(tag))[1]; say(f"update: {tag} is no update", "There is no update" in r, repr(r))
        time.sleep(.3); a.picture(OUT / "update-none.png")
        bad = {"a damaged download": release(sha="0" * 64), "one of the wrong length": release(size=5), "one from another address": release(url=base + "/other/wisp.exe"), "one without its file": {"tag_name": "v9.1.0", "assets": []}}
        for what, x in bad.items():
            r = ask(release=x)[1]; say(f"update: {what} is refused", exe.read_bytes() == old and len(list(d.iterdir())) == 1 and "installed" not in r and "no update" not in r, repr(r))
        r = ask(code=403)[1]; say("update: too many questions says so", "hour" in r, repr(r))
        asked.clear(); r = ask(release=release())[1]
        say("update: a newer version is downloaded and put in place", exe.read_bytes() == new and "9.1.0 is installed" in r and a.p.poll() is None, repr(r))
        sent = {x for _, h in asked for x in h}; say("update: only the plain request goes out", sent <= {"Accept", "User-Agent", "Host", "Connection"} and {h["User-Agent"] for _, h in asked} == {"Wisp"}, str(sorted(sent)))
        time.sleep(.3); a.picture(OUT / "update-ready.png")
        a.do("restoretabs off"); a.do("select 0"); a.loaded(0); had = [t["url"] for t in a.state()["tabs"]]
        a.do("update"); a.follow(); a.loaded(0); s = a.state()
        say("update: Restart brings the new version up with all tabs, even if tabs normally don't come back", [t["url"] for t in s["tabs"]] == had and s["tabs"][0]["active"] and not s["restore_tabs"], str(had))
        a.wait(lambda: not (d / "wisp.exe.old").exists(), 15); say("update: the old version is removed", [x.name for x in d.iterdir()] == ["wisp.exe"])
        hub.shutdown(); hub.server_close(); a.do("update"); r = a.wait(lambda: (lambda x: x if "hecking" not in x else None)(a.state()["update"]), 40)
        say("update: without a connection it says so", "internet" in r and exe.read_bytes() == new, repr(r))


def check_unload_after():
    """16: 15 s, Immediately, Never, re-timing and persistence."""
    with start("unload") as a:
        a.do("unloadafter 15 s"); a.do("go " + site.url("a")); a.loaded(0)
        a.do("newtab " + site.url("b")); t0 = time.time()
        a.wait(lambda: a.tab(0)["state"] == "Paused", 5); tip = a.tab(0)["says"]
        a.wait(lambda: a.tab(0)["state"] == "Unloaded", 25); d = time.time() - t0
        say("16 15 s", 14 <= d <= 18, f"unloaded after {d:.1f} s, tooltip was {tip!r}")
        a.do("unloadafter Immediately"); a.do("newtab " + site.url("c")); t0 = time.time()
        a.wait(lambda: a.tab(1)["state"] == "Unloaded", 5); say("16 Immediately", True, f"after {time.time() - t0:.1f} s")
        a.loaded(2); a.do("unloadafter Never"); a.do("newtab " + site.url("d")); a.loaded(3); time.sleep(16)
        say("16 Never keeps it Paused", a.tab(2)["state"] == "Paused", a.tab(2)["says"])
        g = a.tab(2)["gen"]; a.do("unloadafter 30 s"); time.sleep(.3); tip = a.tab(2)["says"]; still = a.tab(2)["state"] == "Paused" and a.tab(2)["gen"] == g
        a.do("unloadafter 15 s"); a.wait(lambda: a.tab(2)["state"] == "Unloaded", 3)
        say("16 a change re-times from when the tab was left", still, f"after 30 s chosen: {tip!r}; after 15 s chosen: unloaded at once")
        a.do("unloadafter Never")
        for i in range(4, 7): a.do("newtab " + site.url(f"e{i}")); a.loaded(i)
        time.sleep(1); st = [t["state"] for t in a.state()["tabs"]]
        say("16 at most two Paused with Never", st.count("Paused") == 2, str(st)); a.do("unloadafter 5 min"); a.quit()
    with start("unload", keep=True) as a:
        say("16 the choice survives a restart", "300" in str(a.state()["unload_after"]) or "5" in str(a.state()["unload_after"]), str(a.state()["unload_after"]))


def check_input():
    """Real mouse and keyboard messages, sent to Wisp's windows without touching the real ones."""
    with start("input") as a:
        tid = u.GetWindowThreadProcessId(a.h, None); me = k.GetCurrentThreadId(); keys = (ctypes.c_ubyte * 256)()
        assert u.AttachThreadInput(me, tid, True)

        def key(vk, *mods, h=None):
            for m in (0x10, 0x11, 0x12): keys[m] = 0x80 if m in mods else 0
            u.SetKeyboardState(keys)
            alt = 0x12 in mods
            u.PostMessageW(h or a.h, 0x104 if alt else 0x100, vk, 1 | (1 << 29 if alt else 0)); time.sleep(.25)
            for m in (0x10, 0x11, 0x12): keys[m] = 0
            u.SetKeyboardState(keys); time.sleep(.15)

        def spot(act, n=0):
            r = [x["r"] for x in a.state()["nodes"] if x["act"].startswith(act)][n]; z = a.state()["scale"]
            return round((r[0] + min(r[2] / 2, 40)) * z), round((r[1] + r[3] / 2) * z)

        def mouse(m, x, y, wp=0):
            u.PostMessageW(a.h, m, wp, (y << 16) | (x & 0xffff)); time.sleep(.12)
        CTRL, SHIFT, ALT = 0x11, 0x10, 0x12
        tabs = lambda: [t["url"].split("//")[-1].split(".")[0] for t in a.state()["tabs"]]
        active = lambda: next(i for i, t in enumerate(a.state()["tabs"]) if t["active"])
        a.do("unloadafter Never"); a.do("go " + site.url("a")); a.loaded(0)
        for i, n in enumerate("bcd", 1): a.do("newtab " + site.url(n)); a.loaded(i)
        x, y = spot("Tab(", 1); mouse(0x200, x, y); mouse(0x201, x, y, 1); mouse(0x202, x, y); time.sleep(.3)
        say("input: click selects a tab", active() == 1); a.loaded(1)
        x, y = spot("Tab(", 0); x2, _ = spot("Tab(", 2); mouse(0x201, x, y, 1)
        for i in range(8): mouse(0x200, x + (x2 + 30 - x) * (i + 1) // 8, y, 1)
        mouse(0x202, x2 + 30, y); say("input: drag reorders tabs", tabs() == ["b", "c", "a", "d"], str(tabs()))
        x, y = spot("Tab(", 1); mouse(0x207, x, y, 0x10); mouse(0x208, x, y); say("input: middle click closes", tabs() == ["b", "a", "d"], str(tabs()))
        key(0x54, CTRL, SHIFT); say("input: Ctrl+Shift+T brings it back", tabs() == ["b", "c", "a", "d"], str(tabs()))
        n = active(); key(0x09, CTRL); m = active(); key(0x09, CTRL, SHIFT); say("input: Ctrl+Tab and back", m == (n + 1) % 4 and active() == n)
        key(0x54, CTRL); say("input: Ctrl+T", len(tabs()) == 5); key(0x57, CTRL); say("input: Ctrl+W", len(tabs()) == 4)
        key(0x53, CTRL, SHIFT); l = a.state()["layout"]; key(0x42, CTRL); f = a.state()["hidden"]; key(0x42, CTRL); key(0x53, CTRL, SHIFT)
        say("input: Ctrl+Shift+S and Ctrl+B", (l, f, a.state()["layout"]) == ("side", True, "top"))
        key(0x31, CTRL); say("input: Ctrl+1", active() == 0); a.loaded(0)
        a.do("go " + site.url("a", "/form")); time.sleep(.3); a.wait(lambda: a.tab(0)["at"] == 1 and not a.tab(0)["busy"], 10); time.sleep(.3)
        def lands(i):  # Loading takes as long as the computer needs.
            try: a.wait(lambda: a.tab(0)["at"] == i and not a.tab(0)["busy"], 8)
            except TimeoutError: pass
            return a.tab(0)["at"]
        key(0x25, ALT)
        at = lands(0); key(0x27, ALT); to = lands(1); say("input: Alt+Left and Alt+Right", (at, to) == (0, 1), f"history index {at} then {to}")
        pops = lambda: list(a.state()["windows"].values())
        key(0x4B, CTRL); time.sleep(.3); p = pops()
        kids = []; u.EnumChildWindows(p[0], ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)(lambda h, _: kids.append(h) or True), 0)
        u.PostMessageW(kids[0], 0x102, ord("d"), 1); u.PostMessageW(kids[0], 0x102, ord("."), 1); time.sleep(.3); shot(p[0], OUT / "finder.png")
        key(0x0D, h=kids[0]); time.sleep(.3); say("input: Ctrl+K, type, Enter jumps", a.tab(active())["url"].startswith("http://d.") and not pops(), a.tab(active())["url"])
        key(0xBC, CTRL); n = len(pops()); key(0x1B, h=pops()[0]); say("input: Ctrl+comma opens Settings, Esc closes it", (n, len(pops())) == (1, 0))
        key(0x4D, CTRL, SHIFT); n = len(pops()); key(0x4D, CTRL, SHIFT); say("input: Ctrl+Shift+M shows and hides the overlay", (n, len(pops())) == (1, 0))
        key(0x4C, CTRL); time.sleep(.2); e = []
        u.EnumChildWindows(a.h, ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)(lambda h, _: e.append(h) or True), 0)
        def cls(h): b = ctypes.create_unicode_buffer(50); u.GetClassNameW(h, b, 50); return b.value
        e = next(h for h in e if cls(h).lower() == "edit")
        sel = u.SendMessageW(e, 0xB0, 0, 0); n = u.SendMessageW(e, 0xE, 0, 0); say("input: Ctrl+L selects the whole address", (sel & 0xffff, sel >> 16 & 0xffff) == (0, n), f"{sel & 0xffff}-{sel >> 16 & 0xffff} of {n}")
        for ch in site.url("typed").split("//")[1]: u.PostMessageW(e, 0x102, ord(ch), 1)
        time.sleep(.3); key(0x0D, h=e); time.sleep(1.2); say("input: Ctrl+L, typing an address, Enter", "typed.localhost" in a.tab(active())["url"], a.tab(active())["url"])
        z = a.state()["scale"]; key(0x4C, CTRL, SHIFT); time.sleep(.5); say("input: Ctrl+Shift+L", a.tab(active())["lite"]); key(0x4C, CTRL, SHIFT)
        for i in range(30): a.do("bgtab " + site.url(f"m{i}"))
        row = lambda: [(x["act"], x["r"][0]) for x in a.state()["nodes"] if x["act"].startswith("Tab(")][:3]
        r0 = row(); u.PostMessageW(a.h, 0x20A, (-120 * 5 & 0xffff) << 16, 0); time.sleep(.3)
        say("input: the wheel scrolls a full tab row", row() != r0, f"{r0[0]} -> {row()[0]}")
        u.AttachThreadInput(me, tid, False)
        u.PostMessageW(a.h, 0x104, 0x73, 1 | 1 << 29); a.p.wait(8); say("input: Alt+F4 quits", a.p.returncode == 0)


def check_extras():
    """The rest of the brief: extensions, own blocklist, forms, errors, popups, downloads, fullscreen."""
    d = OUT / "wisp-check-extras"; shutil.rmtree(d, ignore_errors=True)
    for n, js in (("good", "document.documentElement.dataset.ext='yes'"), ("second", "document.documentElement.dataset.two='yes'")):
        e = d / "Extensions" / n; e.mkdir(parents=True)
        (e / "manifest.json").write_text(json.dumps({"manifest_version": 3, "name": f"Test {n}", "version": "1", "content_scripts": [{"matches": ["http://*/*"], "js": ["c.js"], "run_at": "document_start"}]}))
        (e / "c.js").write_text(js)
    (d / "Extensions" / "broken").mkdir(); (d / "blocklist.txt").write_text("# mine\n0.0.0.0 mine.localhost\n")
    with start("extras", keep=True) as a:
        a.do("unloadafter Never"); a.do("go " + site.url("a", "/noscript")); a.loaded(0); time.sleep(1); a.do("act reload"); time.sleep(1); a.loaded(0)
        ex = a.state()["extensions"]; ds = a.js("({...document.documentElement.dataset})")
        say("extras: unpacked extensions run", ds == {"ext": "yes", "two": "yes"}, f"{[(e[0], 'on' if e[1] else e[2]) for e in ex]}")
        n = next(i for i, e in enumerate(ex) if e[0] == "Test second"); a.do(f"exttoggle {n}"); time.sleep(.7); a.do("act reload"); time.sleep(1); a.loaded(0)
        off = a.js("({...document.documentElement.dataset})"); n = next(i for i, e in enumerate(ex) if e[0] == "Test good"); a.do(f"extremove {n}"); time.sleep(.7); a.do("act reload"); time.sleep(1); a.loaded(0)
        gone = a.js("({...document.documentElement.dataset})"); say("extras: disable and remove work", (off, gone) == ({"ext": "yes"}, {}), f"{off} {gone}, folder still there: {(d / 'Extensions/good').exists()}")
        r = a.js(f"window.r=0;fetch('{site.url('mine', '/icon.png')}',{{mode:'no-cors'}}).finally(()=>r=1);1"); time.sleep(.6)
        say("extras: the user's own list blocks", not any(h.startswith("GET mine") for h in site.hits) and a.tab(0)["blocked"] >= 1)
        a.do("newtab " + site.url("f", "/form")); a.loaded(1); a.js("document.forms[0].submit();1"); time.sleep(.8); a.loaded(1); posts = site.hits.count("POST /post")
        a.do("select 0"); a.loaded(0); time.sleep(.6); p = a.tab(1)["post"]; a.do("unload 1"); time.sleep(.3); a.do("select 1"); time.sleep(1); s = a.state()
        say("extras: a form result is never sent again by itself", posts == 1 == site.hits.count("POST /post") and p and "form submission" in (s["stage"]["note"] or ""), repr(s["stage"]["note"]))
        shot(a.h, OUT / "post.png")
        other = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler); threading.Thread(target=other.serve_forever, daemon=True).start()
        a.do(f"newtab http://gone.localhost:{other.server_port}/"); a.loaded(2); a.do("select 0"); time.sleep(.8); a.do("unload 2"); other.shutdown(); other.server_close()
        a.do("select 2"); time.sleep(5); s = a.state(); shot(a.h, OUT / "error.png")
        say("extras: a revive that fails keeps the snapshot, with Retry", bool(s["stage"]["note"]) and s["stage"]["picture"], repr(s["stage"]["note"]))
        a.do("newtab " + site.url("p", "/popup")); a.loaded(3); n = len(a.state()["tabs"])
        a.js("open('/form','x','width=200');1"); time.sleep(1.5); s = a.state(); g = len(s["tabs"]); w2 = len(a.windows("WispWindow"))
        say("extras: window.open becomes a tab, never a window", g == n + 1 and w2 == 1 and a.js("!!window.opener"), f"{n} -> {g} tabs")
        a.do("select 3"); a.loaded(3); a.js("document.onclick=()=>document.documentElement.requestFullscreen();1"); a.click(300, 300); time.sleep(1.5); full = a.state()["nodes"]; shot(a.h, OUT / "full.png")
        a.js("document.exitFullscreen();1"); time.sleep(.8); say("extras: fullscreen hides the tabs and gives them back", not full and a.state()["nodes"])
        a.js("location.href='/download';1"); time.sleep(1.2); a.do("select 0"); a.do("unloadafter Immediately"); time.sleep(2); s1 = a.tab(3)["state"]
        a.wait(lambda: a.tab(3)["state"] == "Unloaded", 15); say("extras: a tab with a running download waits", s1 == "Live", f"{s1}, then Unloaded"); a.do("panel downloads"); time.sleep(.5)
        a.picture(OUT / "downloads.png")


def check_autoplay():
    """Nothing starts by itself, with or without sound, and a click still plays."""
    with start("autoplay") as a:
        a.do("go " + site.url("m", "/media")); a.loaded(0); time.sleep(1.5)
        # Read through the page's own title: running a script would count as a user's gesture.
        t0 = a.tab(0)["title"]; a.click(60, 60); time.sleep(1.2); t1 = a.tab(0)["title"]
        say("autoplay: muted and audible media wait for a click", "muted NotAllowedError" in t0 and "loud NotAllowedError" in t0 and "attr paused" in t0, t0)
        say("autoplay: a click plays it", "clicked ok" in t1, t1)
        for x in ("https://abcnews.go.com/Live", "https://www.cbsnews.com/live/", "https://www.youtube.com/watch?v=aqz-KE-bpKQ"):
            a.do("newtab " + x); time.sleep(9); n = len(a.state()["tabs"]) - 1
            v = a.js('[...document.querySelectorAll("video")].map(v=>[v.paused,+v.currentTime.toFixed(1)])')
            say("autoplay: " + x.split("/")[2], bool(v) and all(p for p, _ in v), str(v))


if __name__ == "__main__":
    for n in sys.argv[2:]:
        try:
            globals()["check_" + n]()
        except Exception as e:
            say(n, False, f"stopped: {type(e).__name__}: {e}")
    sys.exit(not all(results))
