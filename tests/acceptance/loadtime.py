"""Page load time with and without the domain filter. Usage: loadtime.py OUT"""
import sys, time
from pathlib import Path
from statistics import median
from wispctl import Wisp

SITES = ["https://www.theguardian.com/international", "https://arstechnica.com/", "https://en.wikipedia.org/wiki/World_War_II"]
with Wisp(Path(sys.argv[1]) / "wisp-load") as a:
    a.do("go https://example.com/"); a.loaded(0)
    out = {(s, m): [] for s in SITES for m in ("on", "off")}
    for run in range(5):
        for s in SITES:
            for m in ("on", "off") if run % 2 else ("off", "on"):
                a.do("blocker " + m); a.do("go about:blank"); time.sleep(.3); a.do("go " + s)
                try:
                    v = a.wait(lambda: a.js("location.href!='about:blank'&&performance.timing.loadEventEnd>0&&[performance.timing.loadEventEnd-performance.timing.navigationStart,performance.getEntriesByType('resource').length]"), 15, .15)
                    if run: out[s, m].append((v[0], v[1], a.tab(0)["blocked"]))
                except TimeoutError: print("no load event:", s, m)
    for (s, m), v in out.items():
        print(f"{s:46} filter {m:3} load {median(x[0] for x in v):5.0f} ms  requests {median(x[1] for x in v):4.0f}  blocked {median(x[2] for x in v):3.0f}  runs {[x[0] for x in v]}")
