"""The checks that measure memory. Run them one at a time on an otherwise quiet machine.

Usage: memory.py OUT flat|budget
"""
import sys, time
from pathlib import Path
from wispctl import Wisp, shot

OUT = Path(sys.argv[1])
URLS = """https://en.wikipedia.org/wiki/Memory
https://en.wikipedia.org/wiki/Windows_11
https://en.wikipedia.org/wiki/Cat
https://en.wikipedia.org/wiki/Paris
https://en.wikipedia.org/wiki/Jazz
https://github.com/rust-lang/rust
https://github.com/microsoft/terminal
https://github.com/driceroland/Search
https://github.com/torvalds/linux
https://old.reddit.com/r/rust/
https://www.reddit.com/r/programming/
https://www.youtube.com/watch?v=aqz-KE-bpKQ
https://www.theguardian.com/international
https://edition.cnn.com/
https://www.bbc.com/news
https://apnews.com/
https://www.npr.org/
https://arstechnica.com/
https://www.theverge.com/
https://news.ycombinator.com/
https://doc.rust-lang.org/book/
https://doc.rust-lang.org/std/
https://docs.python.org/3/
https://developer.mozilla.org/en-US/docs/Web/HTML
https://learn.microsoft.com/en-us/microsoft-edge/webview2/
https://docs.rs/serde/latest/serde/
https://stackoverflow.com/questions
https://www.gutenberg.org/
https://www.openstreetmap.org/about
https://en.wikipedia.org/wiki/Web_browser""".split()


def settle(a, secs=16):
    """The middle of several readings: a live page's use moves a little all the time."""
    time.sleep(secs - 8); v = []
    for _ in range(5):
        s = a.state(); v.append((s["total_mb"], s["own_mb"])); time.sleep(2)
    return sorted(v)[2], a.state()


def split(s):
    out = {}
    for p in s["processes"]:
        out[p["kind"]] = round(out.get(p["kind"], 0) + p["mb"])
    return out


def flat():
    one = URLS[-1]
    with Wisp(OUT / "wisp-one") as a:
        a.do("go " + one); a.loaded(0); (m1, o1), s = settle(a, 45)
        print(f"only that tab:        {m1} MB  own {o1:.1f}  {split(s)}", flush=True)
    a = Wisp(OUT / "wisp-flat"); a.do("unloadafter 15 s")
    bad = []
    for i, x in enumerate(URLS):
        a.do(("newtab " if i else "go ") + x)
        try: a.loaded(i, 12)
        except TimeoutError: bad.append(x)
        time.sleep(.4)
    a.wait(lambda: sum(t["view"] for t in a.state()["tabs"]) == 1, 40)
    # Edge keeps renderers and caches of closed pages for up to half a minute.
    (m30, o30), s = settle(a, 45); st = [t["state"] for t in s["tabs"]]; urls = [t["url"] for t in s["tabs"]]
    print(f"1 live + {st.count('Unloaded')} unloaded: {m30} MB  own {o30:.1f}  {split(s)}  peak {s['peak_mb']} MB, still loading when left: {bad}")
    shot(a.h, OUT / "flat.png"); saved = (a.data / "session.json").read_bytes()
    for i in range(29): a.do("close 0")
    (mc, _), s = settle(a, 20)
    print(f"the same session after closing those 29: {mc} MB  {split(s)}")
    print(f"{'PASS' if abs(m30 / mc - 1) <= .15 else 'FAIL'}  3 flat memory, against the same session with only that tab: {100 * (m30 / mc - 1):+.1f} %")
    print(f"{'PASS' if abs(m30 / m1 - 1) <= .15 else 'FAIL'}  3 flat memory, against a freshly started Wisp with only that tab: {100 * (m30 / m1 - 1):+.1f} %", flush=True)
    a.quit(); (a.data / "session.json").write_bytes(saved)
    a = Wisp(OUT / "wisp-flat", keep=True); a.loaded(29); (mr, own), s = settle(a, 45)
    st = [t["state"] for t in s["tabs"]]
    ok = [t["url"] for t in s["tabs"]] == urls and st.count("Unloaded") == 29 and abs(mr / m1 - 1) <= .15
    print(f"{'PASS' if ok else 'FAIL'}  10 session restore: {len(st)} tabs back, {st.count('Unloaded')} unloaded, {mr} MB ({100 * (mr / m1 - 1):+.1f} %)  own {own:.1f}  {split(s)}", flush=True)
    for i in range(20): a.do("bgtab https://example.com/?%d" % i)
    a.do("act layout"); time.sleep(1); a.do("act layout")
    (_, own), s = settle(a, 12); idle = [p for p in s["processes"] if p["kind"] == "Renderer" and not p["pages"]]
    print(f"{'PASS' if own < 30 and not idle else 'FAIL'}  15 own process with {len(s['tabs'])} tabs: {own:.1f} MB, renderers without a page: {idle}")
    a.quit()


HEAVY = """https://edition.cnn.com/
https://www.theverge.com/
https://www.reddit.com/r/programming/
https://www.theguardian.com/international
https://www.bbc.com/news
https://github.com/rust-lang/rust
https://www.youtube.com/
https://apnews.com/
https://arstechnica.com/
https://www.npr.org/
https://www.twitch.tv/
https://www.nytimes.com/
https://www.washingtonpost.com/
https://www.wired.com/
https://www.imdb.com/
https://www.ebay.com/
https://www.espn.com/
https://weather.com/
https://www.forbes.com/
https://www.theguardian.com/uk/sport""".split()


def budget():
    a = Wisp(OUT / "wisp-budget"); a.do("budget 600"); live = True; log = []
    for i, x in enumerate(HEAVY):
        a.do(("newtab " if i else "go ") + x); end = time.time() + 1.2
        while time.time() < end:
            s = a.state(); log.append(s["total_mb"]); t = s["tabs"][i]
            live &= t["active"] and t["internal"] in ("Live", "Reviving"); time.sleep(.2)
    t0 = time.time(); after = []
    while time.time() - t0 < 30:
        s = a.state(); after.append((round(time.time() - t0, 1), s["total_mb"], split(s), [(p["pid"], round(p["mb"])) for p in s["processes"] if p["kind"] == "Renderer" and not p["pages"]])); live &= s["tabs"][-1]["internal"] in ("Live", "Reviving"); time.sleep(.5)
    over = [x for x in after if x[1] > 600]; last = over[-1][0] if over else 0
    print(f"while opening: highest {max(log)} MB; after the last:"); [print("  ", x) for x in after[::4]]
    print(f"{'PASS' if last < 10 and live else 'FAIL'}  4 budget 600 MB: last time over it {last} s after the last tab, live tab never unloaded: {live}, states {[t['state'] for t in s['tabs']].count('Unloaded')} unloaded")
    print(split(s)); a.quit()


globals()[sys.argv[2]]()
