"""Checks for the strip, extensions, split screen, empty tabs, passwords, sign-ins and the corner buttons.

    python features.py OUT strip exts split tabs passwords signins corners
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


if __name__ == "__main__":
    for n in sys.argv[2:]:
        try:
            globals()["check_" + n]()
        except Exception as e:
            import traceback; traceback.print_exc()
            say(n, False, f"stopped: {type(e).__name__}: {e}")
    sys.exit(not all(checks.results))
