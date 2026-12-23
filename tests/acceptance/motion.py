"""The sidebar (hide, point at the edge, resize), the two themes and how smoothly it all moves.

Usage: motion.py OUT name [name ...]   (names are the functions below without "check_")
The pointer is only Wisp's idea of it (`cursor`) plus posted messages; the real one never moves.
"""
import ctypes, statistics, sys, time
from pathlib import Path
from wispctl import Wisp, u, k
from site_ import Site

OUT = Path(sys.argv[1])
site = Site()
results = []


def say(name, ok, detail=""):
    results.append(bool(ok))
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {detail}", flush=True)


class Hand:
    """Moves a pretend pointer over a Wisp, in window units."""
    def __init__(self, a):
        self.a = a

    def send(self, m, x, y, wp=0, h=None):
        s = self.a.state(); z = s["scale"]
        # In the sidebar's own window while it is out: its corner is the window's corner.
        h = h or (s["windows"].get("Peek") if s["peek"] else None) or self.a.h
        self.a.do(f"cursor {round(x)} {round(y)}")
        u.SendMessageW(h, m, wp, (round(y * z) & 0xffff) << 16 | (round(x * z) & 0xffff))

    def move(self, x, y, held=False, h=None):
        self.send(0x200, x, y, int(held), h)

    def edge(self, y=300):
        self.a.do(f"cursor 1 {y}"); u.SendMessageW(self.a.state()["edge"], 0x200, 0, 0)

    def leave(self, x=700, y=300):
        s = self.a.state(); self.a.do(f"cursor {x} {y}")
        for h in (s["edge"], s["windows"].get("Peek")):
            if h: u.SendMessageW(h, 0x2A3, 0, 0)

    def click(self, x, y):
        self.move(x, y); self.send(0x201, x, y, 1); self.send(0x202, x, y)

    def middle(self, name):
        s = self.a.state(); r = next(n["r"] for n in (s["peek_nodes"] or s["nodes"]) if name in n["name"])
        return r[0] + r[2] / 2, r[1] + r[3] / 2


def start(name, tabs=3, side=True, size="1100 700"):
    a = Wisp(OUT / f"wisp-motion-{name}")
    a.do("size " + size); a.do("unloadafter Never"); a.do("cursor 700 300"); a.do("go " + site.url("t0")); a.loaded(0)
    for i in range(1, tabs): a.do("bgtab " + site.url(f"t{i}"))
    if side: a.do("act layout")
    still(a)
    return a


def still(a, secs=4):
    return a.wait(lambda: not a.state()["moving"], secs, .02)


def check_peek():
    """Hidden, the sidebar comes out at the window's edge and goes back when the pointer leaves."""
    with start("peek") as a:
        hand = Hand(a); full = a.state()["page"][0]
        a.do("act sidebar"); still(a); s = a.state()
        say("hiding gives the page the whole width", full > 200 and s["page"][0] <= 1 and s["hidden"], f"page starts at {full} px, then {s['page'][0]}")
        hand.edge(); t = time.time(); a.wait(lambda: a.state()["peek"], 2, .01); dt = time.time() - t; still(a); s = a.state()
        say("pointing at the edge brings it out", s["peek"] and s["page"][0] <= 1, f"after {dt * 1000:.0f} ms, page stays put; {sum(n['act'].startswith('Tab(') for n in s['peek_nodes'])} tabs in it")
        x, y = hand.middle("t2"); hand.move(x, y); time.sleep(.7)
        say("it stays while the pointer is in it", a.state()["peek"])
        hand.click(x, y); time.sleep(.3); a.loaded(2)
        say("a click in it switches tabs, and it stays", a.tab(2)["active"] and a.state()["peek"])
        hand.leave(); t = time.time(); a.wait(lambda: not a.state()["peek"], 2, .01)
        dt = time.time() - t; still(a); say("it goes back when the pointer leaves", a.state()["windows"].get("Peek") is None, f"starts after {dt * 1000:.0f} ms")
        hand.edge(); time.sleep(.02); hand.leave(); time.sleep(.5)
        say("brushing past the edge doesn't open it", not a.state()["peek"])
        bad = 0
        for i in range(12):
            hand.edge(); time.sleep(.09 + .013 * i); hand.leave(); time.sleep(.27 + .02 * (i % 4))
            hand.edge(); time.sleep(.1)
            bad += not a.state()["peek"]; hand.leave(); a.wait(lambda: not a.state()["peek"], 2, .01)
        still(a); s = a.state()
        say("in and out quickly, twelve times over", not bad and "Peek" not in s["windows"] and s["page"][0] <= 1, f"{bad} misses")
        hand.edge(); a.wait(lambda: a.state()["peek"], 2, .01); hand.leave(); time.sleep(.1); hand.move(60, 300); time.sleep(.6)
        say("coming back in time keeps it open", a.state()["peek"])
        a.do("act field"); hand.leave(); time.sleep(.8); s1 = a.state()["peek"]; a.do("act escape"); hand.leave(); time.sleep(.8)
        say("it stays while the address is being typed", (s1, a.state()["peek"]) == (True, False))
        hand.edge(); a.wait(lambda: a.state()["peek"], 2, .01); still(a); a.do("act sidebar"); still(a); s = a.state()
        say("Ctrl+B with it out pins it", not s["peek"] and not s["hidden"] and s["page"][0] == full and "Peek" not in s["windows"])
        a.do("cursor 2 300"); a.do("act sidebar"); still(a); hand.edge(); time.sleep(.4); s1 = a.state()["peek"]; hand.leave(); hand.edge(); time.sleep(.4)
        say("hidden with the pointer at the edge, it waits for it to move off first", (s1, a.state()["peek"]) == (False, True))
        a.quit(); b = Wisp(a.data, keep=True); s = b.state(); b.quit()
        say("hidden is remembered", s["hidden"] and s["page"][0] <= 1)


def check_resize():
    """The sidebar's edge: wider, narrower, icons, back, double click, and while it peeks."""
    with start("resize") as a:
        hand = Hand(a); z = a.state()["scale"]; w0 = a.state()["sidebar_width"]
        def drag(x0, xs):
            hand.move(x0, 400); hand.send(0x201, x0, 400, 1); off = []
            for x in xs:
                hand.move(x, 400, True); time.sleep(.03); s = a.state()
                off.append(abs((s["page"][0] / z if not s["peek"] else s["sidebar_width"]) - x))
            hand.send(0x202, xs[-1], 400); still(a); return off
        off = drag(w0, range(w0 + 5, 400, 9)); w1 = a.state()["sidebar_width"]
        say("the edge follows the pointer", max(off) <= 3 and w1 > 380, f"{w0} -> {w1} units, at most {max(off):.1f} away")
        drag(w1, range(w1 - 5, 180, -9)); w2 = a.state()["sidebar_width"]; drag(w2, [600]); w3 = a.state()["sidebar_width"]
        say("it gets narrower, and stops at its widest", w2 < 190 and w3 == 480, f"{w2} and {w3} units")
        drag(480, [300, 150, 90]); s = a.state(); say("pulled in far it becomes the column of icons", s["folded"] and s["page"][0] == round(48 * z) + 1, f"page starts at {s['page'][0]} px")
        drag(48, [100, 130, 260]); s = a.state(); say("and back again", not s["folded"] and s["sidebar_width"] == 260)
        hand.move(260, 400); hand.send(0x203, 260, 400, 1); still(a); say("a double click gives it its usual width", a.state()["sidebar_width"] == 240)
        a.do("act sidebar"); still(a); hand.edge(); a.wait(lambda: a.state()["peek"], 2, .01); still(a)
        off = drag(240, range(245, 330, 8)); s = a.state()
        say("it can be resized while it peeks", s["peek"] and s["sidebar_width"] > 315 and s["page"][0] <= 1, f"{s['sidebar_width']} units, at most {max(off):.1f} away")
        a.quit(); b = Wisp(a.data, keep=True); w4 = b.state()["sidebar_width"]; b.quit()
        say("the width is remembered", w4 == s["sidebar_width"], str(w4))


def check_themes():
    """Light, dark and like Windows, chosen by hand; web pages are told too."""
    with start("themes", 1) as a:
        px = lambda: a.picture().getpixel((60, 650)); got = {}
        ask = "matchMedia('(prefers-color-scheme: dark)').matches"
        for c in ("light", "dark", "light"):
            a.do("colours " + c); still(a); time.sleep(.2); got[c] = (a.state()["dark"], a.js(ask), px())
        say("light and dark can be chosen, and pages follow", got["light"][:2] == (False, False) and got["dark"][:2] == (True, True), str(got))
        a.do("colours dark"); still(a); a.quit(); b = Wisp(a.data, keep=True); s = b.state(); b.quit()
        say("the choice is remembered", s["theme"].lower() == "dark" and s["dark"])


def check_field():
    """The address is readable at every moment of being focused, and picked up from any tab."""
    for side in (False, True):
        with start("field", 2, side) as a:
            r = []
            for i in (0, 1, 0):
                a.do(f"select {i}"); a.loaded(i); still(a); a.do("act field")
                for _ in range(3):
                    n = next(n["r"] for n in a.state()["nodes"] if n["act"] == "Field"); z = a.state()["scale"]
                    lo, hi = a.picture().crop([int(v * z) for v in (n[0] + 40, n[1] + 8, n[0] + 110, n[1] + n[3] - 8)]).convert("L").getextrema()
                    r.append(hi - lo); time.sleep(.06)
                a.do("act escape")
            say(f"the address shows from the first moment, tabs {'down the side' if side else 'across the top'}", min(r) > 60, f"contrast {r}")


def check_rapid():
    """Everything at once and interrupted halfway: nothing may be left over or out of place."""
    with start("rapid", 6) as a:
        import random; r = random.Random(7); n = 0
        acts = ["act layout", "act sidebar", "sidebar icons", "sidebar full", "sidebar hidden", "peek", "panel settings", "act escape", "act finder", "act debug",
                "select 0", "select 1", "colours dark", "colours light", "close 2", "act reopen", "act field", "size 900 600", "size 1100 700", "newtab " + site.url("x"), "close 1"]
        end = time.time() + 20
        while time.time() < end:
            a.do(r.choice(acts)); n += 1; time.sleep(r.choice((0, .01, .03, .08, .15)))
        while len(a.state()["tabs"]) > 1: a.do("close 0"); time.sleep(.02)
        for x in ("act escape", "act escape", "sidebar full", "size 1100 700"): a.do(x); time.sleep(.3)
        if "Debug" in a.state()["windows"]: a.do("act debug")
        if a.state()["layout"] != "side": a.do("act layout")
        still(a, 6); time.sleep(.5); s = a.state()
        say("nothing left over after rapid changes", not s["windows"] and s["page"][0] == round(s["sidebar_width"] * s["scale"]) + 1 and not s["moving"], f"{n} commands; popups {s['windows']}, page {s['page']}, moving {s['moving']}")
        a.picture(OUT / "rapid.png")


def check_smooth():
    """Real time: how long each movement takes and how evenly its frames come, with 40 tabs open."""
    with start("smooth", 40, side=False) as a:
        a.do("budget off"); a.do("sidebar full"); time.sleep(1.5); bad = []
        for name, cmd in (("switch layout", "act layout"), ("hide the sidebar", "act sidebar"), ("peek", "peek"), ("pin", "act sidebar"), ("icons", "sidebar icons"), ("full", "sidebar full"),
                          ("open settings", "panel settings"), ("close settings", "act escape"), ("open a tab", "bgtab " + site.url("new")), ("close a tab", "close 5"), ("select", "select 3"),
                          ("theme", "colours dark"), ("switch layout", "act layout"), ("open a tab", "bgtab " + site.url("new2")), ("close a tab", "close 5")):
            a.do("frames"); t = time.time(); a.do(cmd); call = (time.time() - t) * 1000; time.sleep(.04); still(a); took = (time.time() - t) * 1000
            f = a.state()["frames"]; g = sorted(f["gaps"]) or [0]; late = sum(x > 25 for x in g)
            print(f"      {name:17} {took:4.0f} ms, first response {call:4.1f} ms; {len(g):3} frames, {statistics.median(g):.1f} ms apart, 95 % within {g[int(len(g) * .95)]:.1f}, worst {g[-1]:.1f}; painting {f['avg_ms']:.1f} ms, worst {f['worst_ms']:.1f}", flush=True)
            if late > 1 or statistics.median(g) > 17 or took > 900: bad.append(name)
        tab = 2; a.do("sidebar full"); time.sleep(1); a.do("frames")
        for i in range(60): a.do(f"drag {tab} {200 + 10 * i} {200 + 3 * i}"); time.sleep(.008)
        f = a.state()["frames"]; g = sorted(f["gaps"]) or [0]; a.do("act escape"); still(a)
        print(f"      {'carry a tab':17} {len(g):3} frames, {statistics.median(g):.1f} ms apart, 95 % within {g[int(len(g) * .95)]:.1f}, worst {g[-1]:.1f}; painting {f['avg_ms']:.1f} ms, worst {f['worst_ms']:.1f}", flush=True)
        if statistics.median(g) > 17 or sum(x > 25 for x in g) > 2: bad.append("carry a tab")
        say("every movement is even and short", not bad, f"uneven: {bad}" if bad else "")
        t = ctypes.c_ulonglong; h = k.OpenProcess(0x1000, False, a.p.pid); v = [t() for _ in range(4)]
        def cpu(): k.GetProcessTimes(ctypes.c_void_p(h), *[ctypes.byref(x) for x in v]); return (v[2].value + v[3].value) / 1e4
        time.sleep(2); each = []
        for _ in range(10):
            c = cpu(); time.sleep(1); each.append(round(cpu() - c))
        # Single seconds may have some: a new memory figure or favicon glides in as well.
        say("no work while nothing moves", statistics.median(each) == 0 and still(a, 2), f"processor time in ten seconds one by one: {each} ms; own memory {a.state()['own_mb']:.1f} MB")


if __name__ == "__main__":
    for n in sys.argv[2:]:
        try:
            globals()["check_" + n]()
        except Exception as e:
            say(n, False, f"{type(e).__name__}: {e} (line {e.__traceback__.tb_next.tb_lineno if e.__traceback__.tb_next else '?'})")
    sys.exit(not all(results))
