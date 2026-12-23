"""Checks for the strip, extensions, split screen, empty tabs, passwords, sign-ins, the corner buttons, carried
tabs and several windows.

    python features.py OUT strip exts split tabs passwords signins corners caps pull drag windows
"""
import base64, hashlib, io, zipfile
import crx
from checks import *
from wispctl import ENUM
from site_ import icon
import checks

NC, CAPTION, TRANSPARENT = 0x84, 2, -1


def spot(a, act, n=0, where="nodes"):
    r = [x["r"] for x in a.state()[where] if x["act"].startswith(act)][n]; s = a.state()["scale"]
    return int((r[0] + r[2] / 2) * s), int((r[1] + r[3] / 2) * s)


def press(a, act, n=0, h=None, where="nodes"):
    x, y = spot(a, act, n, where); h = h or a.h
    for m, b in ((0x200, 0), (0x201, 1), (0x202, 0)):
        u.PostMessageW(h, m, b, y << 16 | x)
    time.sleep(.35)


def page_mouse(a, *steps):
    """The mouse in the page, in page units: ("Moved"|"Pressed"|"Released", x, y, held). Through the engine, so the real pointer doesn't get in between."""
    for kind, x, y, held in steps:
        a.do("cdp Input.dispatchMouseEvent " + json.dumps({"type": "mouse" + kind, "x": x, "y": y, "button": "left" if held or kind != "Moved" else "none", "buttons": int(held), "clickCount": int(kind != "Moved")})); time.sleep(.06)
    time.sleep(.25)


def at(a, x, y):
    """What Windows is told is at this place of the window, in pixels."""
    p = w.POINT(x, y); u.ClientToScreen(a.h, ctypes.byref(p))
    return u.SendMessageW(a.h, NC, 0, (p.y & 0xffff) << 16 | (p.x & 0xffff))


def check_strip():
    with start("strip") as a:
        a.do("size 1200 760"); a.do("act layout"); time.sleep(.8); s = a.state(); k = s["scale"]; left = s["page"][0]
        say("strip: above the tabs, over an empty tab and between the buttons it moves the window", all(at(a, x, int(16 * k)) == CAPTION for x in (int(150 * k), left + 40, left + 400)) and at(a, left + 200, int(60 * k)) != CAPTION)
        stage = [c for c in a.children("WispStage") if u.IsWindowVisible(c)]
        p = w.POINT(left + 40, int(16 * k)); u.ClientToScreen(a.h, ctypes.byref(p))
        say("strip: the empty tab lets it through", u.SendMessageW(stage[0], NC, 0, p.y << 16 | (p.x & 0xffff)) == TRANSPARENT)
        a.do("go " + site.url("v", "/strip")); a.loaded(0); time.sleep(.6)
        page_mouse(a, ("Moved", 60, 12, False)); on = a.state()["line"]; time.sleep(.3); a.picture(OUT / "strip-line.png")
        page_mouse(a, ("Moved", 60, 200, False)); off = a.state()["line"]
        say("strip: a line shows how far down it goes, only while the pointer is there", on and not off)
        page_mouse(a, ("Moved", 250, 14, False), ("Pressed", 250, 14, True), ("Released", 250, 14, False))
        say("strip: a button in it still works", a.tab(0)["title"] == "pressed 1", a.tab(0)["title"])
        f = a.data / "wisp.log"; log = lambda: f.read_text(errors="replace").count("the strip is dragged") if f.exists() else 0
        page_mouse(a, ("Moved", 450, 14, False), ("Pressed", 450, 14, True), ("Moved", 480, 14, True), ("Released", 480, 14, False))
        say("strip: dragging in a text field there selects text", log() == 0)
        r0 = w.RECT(); u.GetWindowRect(a.h, ctypes.byref(r0)); m0 = a.js("m")
        a.do("cursor 500 14"); page_mouse(a, ("Moved", 60, 14, False), ("Pressed", 60, 14, True), ("Moved", 90, 14, True))
        time.sleep(.4); u.PostMessageW(a.h, 0x202, 0, 0); u.PostMessageW(a.h, 0x202, 0, 0); time.sleep(.5); a.do("cursor off")
        say("strip: dragging it moves the window, and the page keeps running", log() == 1 and a.js("m") > m0 + 5 and a.tab(0)["title"] == "pressed 1", f"{log()} drags, page ticked {a.js('m') - m0} times")
        a.do("act layout"); time.sleep(.8); page_mouse(a, ("Moved", 60, 12, False))
        say("strip: with tabs across the top the page has none", not a.state()["line"] and at(a, int(700 * k), int(16 * k)) == CAPTION)
        a.do("act layout"); time.sleep(.8); a.do("act lite"); time.sleep(1); a.loaded(0); time.sleep(.6); s = a.state(); a.picture(OUT / "strip-lite.png")
        say("strip: a page in Lite mode starts below a real one", s["panes"][0][1] == round(32 * k) and at(a, left + 300, int(16 * k)) == CAPTION, str(s["panes"]))


def package():
    """A small extension as the store would send it: signed zip with a header in front."""
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("manifest.json", json.dumps({"manifest_version": 3, "name": "__MSG_n__", "default_locale": "en", "version": "1.2", "icons": {"32": "i.png"}, "permissions": ["storage"],
            "action": {"default_popup": "popup.html"}, "options_ui": {"page": "options.html"}, "content_scripts": [{"matches": ["*://*/*"], "js": ["c.js"], "run_at": "document_start"}]}))
        z.writestr("_locales/en/messages.json", json.dumps({"n": {"message": "Test helper"}}))
        z.writestr("c.js", "document.documentElement.dataset.ext='yes'"); z.writestr("i.png", icon("helper"))
        z.writestr("popup.html", "<title>Popup</title><h1>Hello from the popup</h1>"); z.writestr("options.html", "<title>Options</title><h1>Options</h1>")
    return crx.package(b.getvalue())


def check_exts():
    Handler.crx = package(); key = crx.ID
    with start("exts", args=[f"--update-from=http://127.0.0.1:{site.s.server_port}"]) as a:
        a.do("size 1100 720"); a.do("go " + site.url("a")); a.loaded(0); a.do("extstore " + key)
        e = a.wait(lambda: (lambda x: x and x[0][1] and x)(a.state()["extensions"]), 15); q = a.state()["ask"]
        say("extensions: one from the store is fetched, unpacked and started", e[0][0] == "Test helper" and e[0][2] is None and "added" in q["title"] and "every site" in q["detail"], f"{q['title']}: {q['detail']}")
        a.do("act reload"); time.sleep(1); a.loaded(0); say("extensions: it runs on pages", a.js("document.documentElement.dataset.ext") == "yes")
        press(a, "ExtMenu"); time.sleep(.3); n = [x["name"] for x in a.state()["exts"] or []]; a.picture(OUT / "exts-top.png")
        say("extensions: its button opens the list", {"Open Test helper", "Settings of Test helper", "Test helper on", "Get extensions", "From a file", "Manage"} <= set(n), str(n))
        press(a, "ExtOpen", h=a.popups()["Exts"], where="exts"); a.loaded(1); t = a.tab(1)
        say("extensions: choosing it opens its page", t["url"].startswith("chrome-extension://") and t["title"] == "Popup" and a.state()["exts"] is None, t["url"])
        a.do("extoptions 0"); a.loaded(2); say("extensions: the gear opens its settings", a.tab(2)["title"] == "Options")
        a.do("close 2"); a.do("close 1"); a.do("select 0"); a.loaded(0); a.do("exttoggle 0"); time.sleep(.6); a.do("act reload"); time.sleep(1); a.loaded(0)
        off = a.js("document.documentElement.dataset.ext||''"); a.do("exttoggle 0"); time.sleep(.6); a.do("act reload"); time.sleep(1); a.loaded(0)
        say("extensions: the switch turns it off and on", off == "" and a.js("document.documentElement.dataset.ext") == "yes"); d = a.data
        a.do("panel extensions"); time.sleep(.6); a.picture(OUT / "exts-panel.png")
    with start("exts", keep=True, args=[f"--update-from=http://127.0.0.1:{site.s.server_port}"]) as a:
        a.wait(lambda: a.state()["extensions"][0][1], 20); say("extensions: it's still there after a restart", True)
        a.do("extremove 0"); time.sleep(.6); say("extensions: Remove takes it away, with its files", not a.state()["extensions"] and not (d / "Extensions" / key).exists())
        f = d / "bad.crx"; f.write_bytes(b"Cr24 nonsense"); a.do(f"extfile {f}"); q = a.wait(lambda: (lambda x: x if x and "wasn't" in x["title"] else None)(a.state()["ask"]), 10)
        z = d / "good file.crx"; z.write_bytes(package()); a.do(f"extfile {z}"); a.wait(lambda: (lambda x: x and x[0][1])(a.state()["extensions"]), 10)
        say("extensions: from a file too, and a broken one is refused", a.state()["extensions"][0][0] == "Test helper", q["detail"])
        n = package(); Handler.crx = n[:-60] + bytes([n[-60] ^ 1]) + n[-59:]; a.do("extstore " + key); q = a.wait(lambda: (lambda x: x if x and "wasn't" in x["title"] else None)(a.state()["ask"]), 10)
        say("extensions: a package that was changed on its way is refused", "isn't an extension" in q["detail"] and not (d / "Extensions" / key).exists(), q["detail"])


def check_split():
    with start("split") as a:
        a.do("size 1200 760"); a.do("unloadafter Never"); a.do("go " + site.url("one")); a.loaded(0); a.do("bgtab " + site.url("two")); a.do("bgtab " + site.url("three"))
        a.do("split 1"); a.loaded(1); time.sleep(.6); s = a.state(); (l, r), g = s["panes"], [t["gen"] for t in s["tabs"]]
        both = [t["state"] for t in s["tabs"]]; a.picture(OUT / "split.png")
        say("split: two pages side by side, both Live", both == ["Live", "Live", "Unloaded"] and l[2] < r[0] and abs((l[2] - l[0]) - (r[2] - r[0])) < 12, str(s["panes"]))
        a.do("divide 700"); time.sleep(.5); s2 = a.state(); say("split: the gap between them can be dragged", s2["panes"][0][2] > l[2] + 50 and s2["split"]["ratio"] > .55, str(s2["split"]))
        a.do("select 0"); time.sleep(.4); s = a.state(); say("split: choosing the other one only moves the focus", len(s["shown"]) == 2 and [t["gen"] for t in s["tabs"]] == g and s["tabs"][0]["active"])
        a.do("select 2"); a.loaded(2); time.sleep(.8); s = a.state(); one = s["shown"]; mid = [t["state"] for t in s["tabs"]]
        a.do("select 1"); time.sleep(.8); s = a.state(); say("split: a third tab leaves both, going back brings both", len(one) == 1 and mid[:2] == ["Paused", "Paused"] and len(s["shown"]) == 2 and s["tabs"][0]["state"] == s["tabs"][1]["state"] == "Live" and [t["gen"] for t in s["tabs"]][:2] == g[:2], str(mid))
        a.do("act layout"); time.sleep(.7); a.picture(OUT / "split-layout.png"); say("split: it survives a layout switch", len(a.state()["shown"]) == 2 and [t["gen"] for t in a.state()["tabs"]][:2] == g[:2])
        a.do("act split"); time.sleep(.9); s = a.state(); say("split: back to one page", s["split"] is None and len(s["panes"]) == 1 and s["panes"][0] == s["page"] and s["tabs"][1]["active"] and s["tabs"][0]["state"] == "Paused", str(s["panes"]))
        a.do("act split"); time.sleep(.7); s = a.state(); say("split: the command opens an empty tab beside the page", len(s["shown"]) == 2 and s["home"] and s["editing"]); a.picture(OUT / "split-home.png")
        a.do("type " + site.url("four")); i = next(i for i, t in enumerate(a.state()["tabs"]) if t["active"]); a.loaded(i); time.sleep(.5); s = a.state(); say("split: and it loads there", len(s["shown"]) == 2 and sum(t["state"] == "Live" for t in s["tabs"]) == 2)
        a.do(f"close {i}"); time.sleep(.9); s = a.state(); say("split: closing one gives the other all the room", s["split"] is None and s["panes"][0] == s["page"] and s["tabs"][1]["active"])
        for _ in range(12): a.do("act split"); time.sleep(.04)
        for i in (0, 1, 2, 0, 1): a.do(f"split {i}"); a.do("select 2"); a.do("act split")
        time.sleep(1.5); s = a.state(); vis = [c for c in a.children("WispHost") if u.IsWindowVisible(c)]
        say("split: a flood of commands leaves nothing over", len(vis) <= len(s["shown"]) and s["tabs"], f"{len(s['shown'])} shown, {len(vis)} page windows")
        for _ in range(3):
            if a.state()["split"]: a.do("act split"); time.sleep(.8)
        a.do("select 0"); a.loaded(0); a.do("split 1"); a.loaded(1); time.sleep(.5)
    with start("split", keep=True) as a:
        a.loaded(0); a.loaded(1); s = a.state(); say("split: both come back at the next start", len(s["shown"]) == 2 and abs(s["split"]["ratio"] - .5) < .01)


def check_tabs():
    with start("newtabs") as a:
        a.do("size 1100 720"); a.do("newtabs 10"); a.do("newtabs 5"); a.do("newtab"); s = a.state()
        say("empty tabs: as many as wanted", len(s["tabs"]) == 17 and s["home"] and s["editing"] and not any(t["view"] for t in s["tabs"]), f"{len(s['tabs'])} tabs, Wisp uses {s['total_mb']} MB")
        a.do("draft some words"); time.sleep(.3); a.do("select 3"); time.sleep(.2); e = a.state()["typed"]; a.do("select 16"); time.sleep(.2); s = a.state()
        say("empty tabs: each keeps what was typed", e == "" and s["typed"] == "some words" and s["tabs"][16]["draft"] == "some words", repr(s["typed"]))
        a.do("act layout"); time.sleep(.8); s = a.state(); say("empty tabs: a layout switch keeps the field and its text", s["home"] and s["editing"] and s["typed"] == "some words"); a.picture(OUT / "home.png")
        a.do("select 5"); a.do("many " + " ".join(site.url(n) for n in ("one", "two", "three", "four"))); a.loaded(5); s = a.state()
        say("empty tabs: several addresses at once become tabs, only the first one loads", [t["state"] for t in s["tabs"][5:9]] == ["Live"] + ["Unloaded"] * 3 and s["tabs"][8]["url"] == site.url("four") and len(s["tabs"]) == 20)
        t = time.time(); a.do("newtabs 100"); ms = (time.time() - t) * 1000; s = a.state(); say("empty tabs: a hundred more at once", len(s["tabs"]) == 120 and ms < 400, f"{ms:.0f} ms, Wisp itself {s['own_mb']:.1f} MB")


def check_passwords():
    with start("passwords") as a:
        a.do("size 1100 720"); a.do("go " + site.url("bank", "/login")); a.loaded(0)
        fill = "u.value='{}';p.value='{}';p.dispatchEvent(new Event('focusin',{{bubbles:true}}));go.click();1"
        a.js(fill.format("me@x.org", "test-pass-1")); q = a.wait(lambda: a.state()["ask"], 8); time.sleep(.4); a.picture(OUT / "password-ask.png")
        say("passwords: Wisp asks after a sign-in", q["title"] == "Save this password?" and "me@x.org on bank.localhost" in q["detail"] and q["buttons"][0] == "Save", q["detail"]); a.do("ask save"); time.sleep(.4)
        a.do("go " + site.url("bank", "/login")); time.sleep(.5); a.loaded(0); a.wait(lambda: a.js("p.value"), 5)
        say("passwords: it fills them in next time, with a key in the field", a.js("[u.value,p.value]") == ["me@x.org", "test-pass-1"] and a.tab(0)["keys"] == 1 and any(x["act"] == "Key" for x in a.state()["nodes"]))
        a.js(fill.format("other@x.org", "test-pass-2")); a.wait(lambda: a.state()["ask"], 8); a.do("ask save"); time.sleep(.3)
        a.do("go " + site.url("bank", "/login")); time.sleep(.5); a.loaded(0); a.wait(lambda: a.js("p.value"), 5); now = a.js("u.value"); a.do("account 1"); time.sleep(.5)
        say("passwords: with two accounts the last one, or the one that's chosen", now == "other@x.org" and a.js("[u.value,p.value]") == ["me@x.org", "test-pass-1"])
        a.do("go " + site.url("evil", "/login")); time.sleep(.5); a.loaded(0); time.sleep(.8); say("passwords: never on another site", a.js("[u.value,p.value]") == ["", ""] and a.tab(0)["keys"] == 0)
        a.js(fill.format("x@x.org", "test-pass-3")); a.wait(lambda: a.state()["ask"], 8); a.do("ask never"); time.sleep(.4); a.do("go " + site.url("evil", "/login")); time.sleep(.5); a.loaded(0)
        a.js(fill.format("x@x.org", "test-pass-3")); time.sleep(1); say("passwords: Never is remembered", a.state()["ask"] is None)
        a.do("panel passwords"); time.sleep(.6); n = [x["name"] for x in a.state()["panel_nodes"]]; a.do("loginshow 0"); time.sleep(.3); a.picture(OUT / "passwords.png")
        say("passwords: the list shows both", a.state()["logins"] == 2 and not any("test-pass" in x for x in n + [x["name"] for x in a.state()["panel_nodes"]])); a.do("loginremove 0"); say("passwords: Remove", a.state()["logins"] == 1); d = a.data
    leaks = [f.name for f in d.rglob("*") if f.is_file() and "Profile" not in f.parts and f.name != "dump.json" and any(p in f.read_bytes() for p in (b"test-pass", "test-pass".encode("utf-16-le")))]
    say("passwords: in none of Wisp's files can they be read", not leaks and (d / "passwords.dat").exists(), str(leaks))


def check_signins():
    with start("signins") as a:
        a.do("unloadafter Immediately"); a.do("go " + site.url("club", "/login")); a.loaded(0); out = a.js("who.textContent")
        a.js("u.value='a@b.c';p.value='x1';go.click();1"); time.sleep(1); a.loaded(0); a.do("ask no"); a.do("go " + site.url("club", "/login")); time.sleep(.5); a.loaded(0); one = a.js("[who.textContent,tab.textContent]")
        a.do("newtab"); a.wait(lambda: a.tab(0)["state"] == "Unloaded", 8); time.sleep(5 if not a.state()["processes"] else 1); a.do("select 0"); a.loaded(0); two = a.js("[who.textContent,tab.textContent]")
        say("signed in: also after the tab was unloaded", out == "out" and one == two == ["in", "signed-in"], f"{out} {one} {two}"); time.sleep(.3)
    with start("signins", keep=True) as a:
        a.do("select 0"); a.loaded(0); r = a.js("[who.textContent,tab.textContent]"); say("signed in: also after a restart", r == ["in", "signed-in"], str(r)); d = a.data
        files = [f for f in d.rglob("*") if f.is_file() and "Profile" not in f.parts and f.name != "dump.json"]; say("signed in: what's kept can't be read as text", (d / "signins.dat").exists() and not any(b"signed-in" in f.read_bytes() for f in files))
        a.do("staysigned off"); time.sleep(.3); say("signed in: switched off, it's all deleted", not (d / "signins.dat").exists() and not list((d / "Snapshots").glob("*.tab")))
    with start("signins", keep=True) as a:
        a.do("select 0"); a.loaded(0); r = a.js("[who.textContent,tab.textContent]"); say("signed in: and the site forgets", r == ["out", "none"], str(r))


def check_corners():
    import checks
    d = OUT / "corners-exe"; shutil.rmtree(d, ignore_errors=True); d.mkdir(parents=True); exe = d / "wisp.exe"; shutil.copy(EXE, exe)
    new = EXE.read_bytes() + b"newer"; path = "/splx222/Wisp-browser/releases/download/v9.1.0/wisp.exe"; there = [False]
    class GitHub(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path.endswith("/latest"):
                body = json.dumps({"tag_name": "v9.1.0" if there[0] else "v0.0.1", "assets": [{"name": "wisp.exe", "browser_download_url": base + path, "size": len(new), "digest": "sha256:" + hashlib.sha256(new).hexdigest()}]}).encode()
            else: body = new
            self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers()
            for i in range(0, len(body), 150_000): self.wfile.write(body[i:i + 150_000]); time.sleep(.25 if len(body) > 9999 else 0)
        def log_message(self, *a): pass
    hub = http.server.ThreadingHTTPServer(("127.0.0.1", 0), GitHub); threading.Thread(target=hub.serve_forever, daemon=True).start(); base = f"http://127.0.0.1:{hub.server_port}"
    with start("corners", exe=exe, args=[f"--update-from={base}"]) as a:
        a.do("size 1100 720"); a.do("act layout"); a.do("go " + site.url("one")); a.loaded(0); a.do("lookupdate"); time.sleep(1); s = a.state(); node = lambda n: [x["r"] for x in a.state()["nodes"] if x["act"] == n]
        dl = node("Downloads")[0]; say("corners: downloads bottom right of the sidebar, no arrow without an update", dl[0] > 180 and dl[1] > 500 and not s["upgrade"] and not node("Upgrade"), str(dl))
        there[0] = True; a.do("lookupdate"); a.wait(lambda: a.state()["upgrade"], 8); time.sleep(.5); up = node("Upgrade")[0]; a.picture(OUT / "arrow.png")
        say("corners: with an update the arrow is bottom left, nothing is downloaded yet", up[0] < 20 and up[1] == dl[1] and exe.read_bytes() != new, str(up))
        a.do("act layout"); time.sleep(.8); t = node("Upgrade")[0], node("Downloads")[0], node("ExtMenu")[0]; a.picture(OUT / "arrow-top.png"); say("corners: with tabs across the top they stand beside the address field", all(30 < x[1] < 75 and x[0] > 700 for x in t), str(t)); a.do("act layout"); time.sleep(.8)
        a.js("location.href='/download';1"); a.wait(lambda: a.state()["download_news"], 5); press(a, "Downloads"); s = a.state(); say("corners: the button opens the downloads", any(x["act"].startswith("Download(") for x in s["panel_nodes"] or []) and not s["download_news"]); a.do("act escape")
        a.wait(lambda: a.tab(0)["says"].startswith("Live") and not a.tab(0)["busy"], 10); time.sleep(6.5)
        press(a, "Upgrade"); time.sleep(.3); a.picture(OUT / "arrow-loading.png"); a.follow(30); a.loaded(0); say("corners: one click on the arrow updates and starts the new Wisp with the tabs", exe.read_bytes() == new and a.tab(0)["url"] == site.url("one"), a.state()["version"])
        a.do("keepsite"); a.do("unloadafter Immediately"); a.do("newtab " + site.url("two")); a.loaded(1); time.sleep(1); s = a.state(); say("never unload: a listed site keeps running", s["tabs"][0]["state"] == "Live" and s["kept_sites"] == ["one.localhost"] or s["kept_sites"] == ["localhost"], f"{s['kept_sites']} {s['tabs'][0]['says']}")
        a.do("panel settings"); time.sleep(.5); a.do("unkeepsite"); a.wait(lambda: a.tab(0)["state"] == "Unloaded", 8); say("never unload: off the list it's unloaded like any other", True)
        try: a.p.wait
        finally: hub.shutdown()


class Other:
    """Another window of the same Wisp: commands and the state go to it."""
    def __init__(self, a, h): self.a, self.h = a, h
    def __enter__(self): self.old, self.a.h = self.a.h, self.h; return self.a
    def __exit__(self, *x): self.a.h = self.old


def client(a, h, x, y):
    """A place on another window's page, in this window's units."""
    p = w.POINT(x, y); u.ClientToScreen(h, ctypes.byref(p)); u.ScreenToClient(a.h, ctypes.byref(p)); k = a.state()["scale"]
    return round(p.x / k), round(p.y / k)


def carry(a, tab, where):
    a.do(f"drag {[q['id'] for q in a.state()['tabs']].index(tab)} {where}")


def alone(a):
    if a.state()["split"]: a.do("act split")


def check_drag():
    with start("drag") as a:
        a.do("size 1200 760"); a.do("go " + site.url("one")); a.loaded(0)
        for n in ("two", "three"): a.do("newtab " + site.url(n)); a.loaded(-1)
        for lay in ("top", "side"):
            if a.state()["layout"].lower() != lay: a.do("act layout"); time.sleep(.8)
            s = a.state(); k = s["scale"]; l, t, r, b = [v / k for v in s["page"]]; ids = [x["id"] for x in s["tabs"]]; active = [x["id"] for x in s["tabs"] if x["id"] in s["shown"]][0]; third = ids[0]
            made = s["controllers_made"]
            path = {"left": l + (r - l) * .12, "middle": (l + r) / 2, "right": r - (r - l) * .12}; y = (t + b) / 2 + 40
            seen = {}
            for n, x in path.items():
                carry(a, third, f"{x:.0f} {y:.0f}"); time.sleep(.45); s = a.state(); seen[n] = s["over"], s["glow"], s["shown"]; a.picture(OUT / f"carry-{lay}-{n}.png")
            say(f"drag, {lay}: it says what letting go would do", [v[0] for v in seen.values()] == ["Open on the left", "New window", "Open on the right"] and seen["left"][1] and seen["right"][1], str(seen))
            say(f"drag, {lay}: the page under it is the one the user was on", all(v[2] == [active] for v in seen.values()), str(active))
            row = (300, 20) if lay == "top" else (100, 130); carry(a, third, f"{row[0]} {row[1]}"); time.sleep(.4); s = a.state(); say(f"drag, {lay}: back over the row it's an ordinary drag again", s["over"] is None and "carry" not in str(s["windows"]).lower())
            a.do("drop"); time.sleep(.4); ids2 = [x["id"] for x in a.state()["tabs"]]; say(f"drag, {lay}: and keeps its new place", sorted(ids2) == sorted(ids)); ids = ids2
            for side in ("left", "right"):
                a.do(f"select {ids.index(active)}"); time.sleep(.5); alone(a); time.sleep(.6)
                carry(a, third, f"{path[side]:.0f} {y:.0f}"); time.sleep(.3); a.do("drop"); time.sleep(.09); a.picture(OUT / f"side-{lay}-{side}-moving.png"); time.sleep(1.2); s = a.state(); want = [third, active] if side == "left" else [active, third]
                say(f"drag, {lay}: dropped on the {side}, it opens there", s["split"] and [s["split"]["left"], s["split"]["right"]] == want and not s["glow"] and s["over"] is None, str(s["split"]))
                a.wait(lambda: all(not x["busy"] for x in a.state()["tabs"] if x["id"] in s["shown"]), 10); time.sleep(.5); a.picture(OUT / f"side-{lay}-{side}.png")
            other = [i for i in ids if i not in (third, active)][0]
            carry(a, other, f"{path['left']:.0f} {y:.0f}"); time.sleep(.5); a.picture(OUT / f"carry-{lay}-pair.png"); a.do("drop"); time.sleep(1); s = a.state()["split"]; say(f"drag, {lay}: onto a side of two pages, it takes that one's place", [s["left"], s["right"]] == [other, third], str(s))
            carry(a, other, f"{path['right']:.0f} {y:.0f}"); time.sleep(.3); a.do("drop"); time.sleep(1); s = a.state()["split"]; say(f"drag, {lay}: one of the two onto the other side swaps them", [s["left"], s["right"]] == [third, other], str(s))
            alone(a); time.sleep(.8)
            carry(a, ids[0], f"{path['right']:.0f} {y:.0f}"); time.sleep(.2); a.do("act escape"); time.sleep(.5); s = a.state(); say(f"drag, {lay}: Esc puts it back", s["over"] is None and not s["glow"] and not s["split"] and len(s["tabs"]) == 3)


def check_caps():
    """The window buttons come down at the top right corner and go again; panels reach the window's top."""
    with start("caps") as a:
        a.do("size 1200 760")
        if a.state()["layout"].lower() != "side": a.do("act layout")
        a.do("cursor 500 400"); a.do("go " + site.url("v", "/strip")); a.loaded(0); time.sleep(.8)
        there = lambda: sum(n["act"] in ("Minimize", "Maximize", "CloseWindow") for n in a.state()["nodes"]); k = a.state()["scale"]
        c = w.RECT(); u.GetClientRect(a.h, ctypes.byref(c)); wide = c.right / k; near = f"{int(wide - 60)} 3"; hidden = there()
        a.do(f"cursor {int(wide - 60)} 60"); a.do(f"hover {int(wide - 60)} 60"); time.sleep(.5); far = there()
        a.do("cursor " + near); a.do("hover " + near); time.sleep(.09); a.picture(OUT / "caps-moving.png"); time.sleep(.6); out = there(); a.picture(OUT / "caps.png")
        a.do("cursor 500 400"); time.sleep(1); say("caps: they come down only very close to the corner, and go again", (hidden, far, out, there()) == (0, 0, 3, 0), str((hidden, far, out, there())))
        for p in ("settings", "downloads"):
            a.do("panel " + p); time.sleep(.8); r = w.RECT(); u.GetWindowRect(a.state()["windows"]["Panel"], ctypes.byref(r)); m = w.POINT(0, 0); u.ClientToScreen(a.h, ctypes.byref(m)); a.picture(OUT / f"caps-{p}.png")
            say(f"caps: the {p} panel covers the full height", abs(r.top - m.y) <= 1 and abs(r.bottom - m.y - c.bottom) <= 10 * k, f"{r.top - m.y} to {r.bottom - m.y} of {c.bottom}")
        a.do("cursor " + near); a.do("hover " + near); time.sleep(.6); say("caps: and the buttons work through it", (at(a, int((wide - 20) * k), int(16 * k)), at(a, int((wide - 66) * k), int(16 * k))) == (20, 9))


def pull(a, h, act, to, steps=6):
    """The mouse takes a tab and brings it there, through the same messages Windows sends."""
    s = a.state(); k = s["scale"]; q = [x["r"] for x in s["peek_nodes" if h != a.h else "nodes"] if x["act"] == act][0]
    x0, y0 = int((q[0] + 30) * k), int((q[1] + 12) * k); x1, y1 = (int(v * k) for v in to)
    u.PostMessageW(h, 0x200, 0, y0 << 16 | x0); u.PostMessageW(h, 0x201, 1, y0 << 16 | x0); time.sleep(.15)
    for i in range(1, steps + 1):
        x, y = x0 + (x1 - x0) * i // steps, y0 + (y1 - y0) * i // steps; u.PostMessageW(h, 0x200, 1, (y & 0xffff) << 16 | (x & 0xffff)); time.sleep(.05)
    time.sleep(.35); return a.state()["over"], (x1, y1)


def check_pull():
    with start("pull") as a:
        a.do("size 1200 760"); a.do("go " + site.url("one")); a.loaded(0)
        for n in ("two", "three"): a.do("newtab " + site.url(n)); a.loaded(-1)
        for mode in ("top", "side", "hidden"):
            if mode == "hidden": a.do("act sidebar"); time.sleep(.8)
            elif a.state()["layout"].lower() != mode: a.do("act layout"); time.sleep(.8)
            s = a.state(); ids = [x["id"] for x in s["tabs"]]; active = s["shown"][0]; other = [i for i in ids if i != active][0]
            h = a.h
            if mode == "hidden": a.do("peek"); time.sleep(.6); h = a.state()["windows"]["Peek"]
            over, (x, y) = pull(a, h, f"Tab({other})", ((s["page"][2] * .92) / s["scale"], 420)); a.picture(OUT / f"pull-{mode}.png")
            tint = [q for q in a.windows("WispPopup") if u.GetLayeredWindowAttributes(q, None, ctypes.byref(c := ctypes.c_ubyte()), ctypes.byref(f := w.DWORD())) and f.value & 2 and c.value > 40]
            u.PostMessageW(h, 0x202, 0, y << 16 | x); time.sleep(1); s = a.state()
            say(f"pull, {mode}: with the mouse onto the right side", over == "Open on the right" and len(tint) == 1 and s["split"] and [s["split"]["left"], s["split"]["right"]] == [active, other], f"{over} {s['split']}")
            alone(a); time.sleep(.8)


def check_windows():
    a = start("windows", keep=False)
    with a:
        a.do("size 1200 760"); a.do("go " + site.url("one", "/strip")); a.loaded(0)
        for n in ("two", "three"): a.do("newtab " + site.url(n)); a.loaded(-1)
        a.do("newtab " + site.url("v", "/strip")); a.loaded(3); time.sleep(.6); s = a.state(); first = a.h; k = s["scale"]; ids = [x["id"] for x in s["tabs"]]; ticks = a.js("window.mine=7;m"); made, pid = s["controllers_made"], a.p.pid
        l, t, r, b = [v / k for v in s["page"]]; own = s["own_mb"]
        carry(a, ids[3], f"{(l + r) / 2:.0f} {(t + b) / 2:.0f}"); time.sleep(.3); a.do("drop"); time.sleep(1); wins = a.windows("WispWindow"); say("windows: dropped in the middle, the tab has a window of its own", len(wins) == 2, str(len(wins)))
        second = [h for h in wins if h != first][0]
        with Other(a, second):
            s = a.state(); js = a.js("[window.mine, m]"); a.picture(OUT / "window-second.png"); say("windows: its page moved along without loading again", [x["id"] for x in s["tabs"]] == [ids[3]] and js[0] == 7 and js[1] > ticks and s["controllers_made"] == made, f"{js} {s['controllers_made'] - made} new controllers")
            page_mouse(a, ("Moved", 250, 14, False), ("Pressed", 250, 14, True), ("Released", 250, 14, False)); say("windows: and still works", a.tab(0)["title"].startswith("pressed"), a.tab(0)["title"])
        s = a.state(); a.picture(OUT / "window-first.png"); say("windows: the first one shows the tab before", [x["id"] for x in s["tabs"]] == ids[:3] and len(s["shown"]) == 1)
        a.do("unloadafter Never"); both = lambda: [q for h in (first, second) for q in Other(a, h).__enter__().state()["tabs"]]
        with Other(a, second):
            for n in ("p1", "p2", "p3"): a.do("newtab " + site.url(n)); a.loaded(-1); time.sleep(.3)
        time.sleep(1); t = both(); a.h = first; warm = sum(q["internal"] == "Warm" for q in t); say("windows: two paused tabs at most in both together", warm == 2 and sum(q["internal"] == "Live" for q in t) == 2, str([q["internal"] for q in t]))
        a.do("budget 1"); time.sleep(3); t = both(); a.h = first; say("windows: over the budget, only the visible page of each stays", sorted(q["internal"] for q in t) == ["Ghost"] * 5 + ["Live"] * 2, str([q["internal"] for q in t])); a.do("budget 600")
        with Other(a, second):
            for _ in range(3): a.do("close 1"); time.sleep(.2)
            a.loaded(0)
        time.sleep(2.5); s = a.state(); say("windows: Wisp's own part of the memory", s["own_mb"] < 30, f"{own:.1f} MB with one window, {s['own_mb']:.1f} MB with two")
        with Other(a, second): t2 = a.state()["total_mb"]
        say("windows: both show the same total", abs(a.state()["total_mb"] - t2) <= 3, f"{a.state()['total_mb']} and {t2} MB")
        lay = a.state()["layout"]; a.do("act layout"); a.do("theme dark"); time.sleep(1); one = a.state(); a.picture(OUT / "window-first-follow.png")
        with Other(a, second): two = a.state(); a.picture(OUT / "window-second-follow.png")
        say("windows: layout and theme change in both", one["layout"] == two["layout"] != lay and one["dark"] and two["dark"] and two["tabs"][0]["internal"] == "Live", f"{one['layout']} {two['layout']}")
        u.SetWindowPos(second, None, 60, 60, 0, 0, 0x15)
        rr = w.RECT(); u.GetWindowRect(first, ctypes.byref(rr)); u.SetWindowPos(first, None, 700, 200, 0, 0, 0x15); time.sleep(.3)
        with Other(a, second): s = a.state(); pg = s["page"]
        x, y = client(a, second, pg[0] + int((pg[2] - pg[0]) * .1), (pg[1] + pg[3]) // 2); carry(a, ids[0], f"{x} {y}"); time.sleep(.4); over = a.state()["over"]; a.do("drop"); time.sleep(1.5)
        with Other(a, second):
            s = a.state(); a.wait(lambda: all(not q["busy"] for q in a.state()["tabs"] if q["id"] in s["shown"]), 10); time.sleep(.6); a.picture(OUT / "window-second-pair.png"); say("windows: onto the left of another window's page, it opens there beside it", over == "Open on the left" and s["split"] and s["split"]["left"] == ids[0] and s["split"]["right"] == ids[3], f"{over} {s['split']}")
            nodes = [q for q in s["nodes"] if q["act"].startswith("Tab(")]; q = nodes[0]["r"]; at_ = int((q[0] + 20) * k), int((q[1] + 12) * k)
        x, y = client(a, second, *at_); carry(a, ids[1], f"{x} {y}"); time.sleep(.4); over = a.state()["over"]; a.do("drop"); time.sleep(1)
        with Other(a, second): s = a.state(); say("windows: onto another window's tabs, it joins them", over == "Move to this window" and ids[1] in [q["id"] for q in s["tabs"]] and s["shown"] == [ids[1]], f"{over} {[q['id'] for q in s['tabs']]}")
        left = a.state(); say("windows: every tab is in exactly one", [q["id"] for q in left["tabs"]] == [ids[2]])
        time.sleep(1); a.do("quit"); a.p.wait(12); f = json.loads((a.data / "session.json").read_text(encoding="utf8")); say("windows: both are saved", len(f["tabs"]) == 1 and len(f["more"]) == 1 and len(f["more"][0]["tabs"]) == 3)
    b = Wisp(a.data, keep=True)
    with b:
        b.wait(lambda: len(b.windows("WispWindow")) == 2, 10); time.sleep(1.5); state = {}
        for h in b.windows("WispWindow"):
            with Other(b, h): state[h] = b.state()
        n = sorted(len(s["tabs"]) for s in state.values()); say("windows: and come back with their tabs, one page each", n == [1, 3] and all(sum(q["internal"] in ("Live", "Reviving") for q in s["tabs"]) <= 2 for s in state.values()), str(n))
        big, small = sorted(state, key=lambda h: -len(state[h]["tabs"])); u.PostMessageW(big, 0x10, 0, 0); b.h = small; b.wait(lambda: len(b.windows("WispWindow")) == 1, 8); time.sleep(.5); say("windows: closing one leaves the other running", b.p.poll() is None and len(b.state()["tabs"]) == 1)
        b.do("act reopen"); time.sleep(.6); say("windows: its tabs can be opened again here", len(b.state()["tabs"]) == 2)
        b.do("newwindow"); b.wait(lambda: len(b.windows("WispWindow")) == 2, 8); time.sleep(.5); new = [h for h in b.windows("WispWindow") if h != small][0]
        with Other(b, new): s = b.state(); b.picture(OUT / "window-empty.png"); say("windows: Ctrl+N opens an empty one", len(s["tabs"]) == 1 and s["stage"]["home"])
        u.PostMessageW(small, 0x10, 0, 0); b.h = new; b.wait(lambda: len(b.windows("WispWindow")) == 1, 8); time.sleep(3); s = b.state(); say("windows: the first one may go too, and the clock and the measuring go on", s["total_mb"] > 0 and b.p.poll() is None, f"{s['total_mb']} MB")
        b.do("newtab " + site.url("two")); b.loaded(-1); u.PostMessageW(new, 0x10, 0, 0); b.p.wait(10); say("windows: closing the last one ends Wisp", b.p.poll() is not None)


if __name__ == "__main__":
    for n in sys.argv[2:]:
        try:
            globals()["check_" + n]()
        except Exception as e:
            import traceback; traceback.print_exc()
            say(n, False, f"stopped: {type(e).__name__}: {e}")
    sys.exit(not all(checks.results))
