"""Pictures of every tab state, layout, scale and panel, in light and dark.

Usage: looks.py OUT light|dark [dpi] [width in units]
"""
import os, signal, sys, time
from wispctl import Wisp
from site_ import Site

out, theme = sys.argv[1], sys.argv[2]
dpi = int(sys.argv[3]) if len(sys.argv) > 3 else 120
wide = int(sys.argv[4]) if len(sys.argv) > 4 else 800
site = Site()
with Wisp(f"{out}/wisp-looks-{theme}-{dpi}-{wide}") as a:
    def pic(n):
        a.wait(lambda: not a.state()["moving"], 5, .02); time.sleep(.1)
        a.picture()  # A first PrintWindow can catch the address field halfway through its repaint.
        a.picture(f"{out}/{theme}-{dpi}-{wide}-{n}.png")
    a.do("theme " + theme); a.do(f"dpi {dpi}"); a.do("unloadafter Never"); a.do(f"cursor {wide - 60} 400")
    a.do(f"size {round(wide * dpi / 96)} {round(560 * dpi / 96)}")
    a.do("go " + site.url("unloaded")); a.loaded(0)
    a.do("newtab " + site.url("broken")); a.loaded(1); time.sleep(1)
    pid = next(p["pid"] for p in a.wait(lambda: [p for p in a.state()["processes"] if a.tab(1)["id"] in p["pages"]], 15))
    os.kill(pid, signal.SIGTERM)
    a.wait(lambda: a.tab(1)["internal"] == "Crashed", 10); time.sleep(.3); pic("crash-stage")
    a.do("newtab " + site.url("sound", "/audio")); a.loaded(2); a.js("a.play();1")
    a.wait(lambda: a.tab(2)["audio"], 10)
    a.do("newtab " + site.url("keep")); a.loaded(3); a.do("keepalive 3")
    a.do("newtab " + site.url("paused")); a.loaded(4)
    a.do("newtab " + site.url("live")); a.loaded(5); a.do("unload 0"); time.sleep(1.5)
    print([t["says"] for t in a.state()["tabs"]])
    pic("top"); a.do("act layout"); pic("side")
    a.do("sidebar icons"); pic("icons")
    a.do("sidebar hidden"); pic("hidden"); a.do("cursor 40 300"); a.do("peek"); pic("peek")
    a.do(f"cursor {wide - 60} 400"); a.do("sidebar full"); a.do("act layout")
    for p in ("settings", "history", "downloads", "extensions"):
        a.do("panel " + p); pic("panel-" + p); a.do("act escape")
    for p in ("finder", "debug"):
        a.do("act " + p); time.sleep(.6); pic(p); a.do("act " + ("escape" if p == "finder" else p))
    n = next(n for n in a.state()["nodes"] if "Unloaded" in n["name"])
    a.do(f"hover {int(n['r'][0] + 30)} {int(n['r'][1] + 10)}"); time.sleep(1.2); pic("card")
    for i in range(14):
        a.do("bgtab " + site.url(f"extra{i}"))
    pic("many"); a.do("act layout"); pic("many-side"); a.do("act field"); pic("field")
