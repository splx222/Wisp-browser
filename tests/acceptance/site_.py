"""A small local website for the checks: coloured favicons, a form, a login page, sound.

Pages answer on any name under .localhost, so each name counts as its own site.
"""
import colorsys, http.server, io, math, struct, threading, wave
from PIL import Image, ImageDraw

FORM = '''<h1>Form</h1><form action=/post method=post>
<input id=q type=search placeholder=Search><input name=who><textarea id=notes></textarea>
<select id=pick><option>one<option>two<option>three</select><input id=ok type=checkbox>
<input id=pw type=password><input id=card autocomplete=cc-number><input id=code autocomplete=one-time-code>
<input id=hid type=hidden value=""><button>Send</button></form>'''


def wav(seconds=60):
    b = io.BytesIO()
    with wave.open(b, "wb") as f:
        f.setnchannels(1); f.setsampwidth(2); f.setframerate(8000)
        f.writeframes(b"".join(struct.pack("<h", int(6000 * math.sin(i * 0.345))) for i in range(8000 * seconds)))
    return b.getvalue()


SOUND = wav()


def icon(name):
    if name in ("black", "white"):  # A ring in one flat colour on nothing, lost on a background like it.
        im = Image.new("RGBA", (64, 64)); ImageDraw.Draw(im).ellipse((4, 4, 60, 60), outline=name, width=14)
        b = io.BytesIO(); im.save(b, "PNG")
        return b.getvalue()
    hue = sum(map(ord, name)) * 0.137 % 1
    im = Image.new("RGBA", (64, 64)); d = ImageDraw.Draw(im)
    d.rounded_rectangle((2, 2, 62, 62), 14, tuple(int(255 * c) for c in colorsys.hsv_to_rgb(hue, 0.75, 0.85)))
    d.text((32, 32), name[0].upper(), fill="white", anchor="mm", font_size=40)
    b = io.BytesIO(); im.save(b, "PNG")
    return b.getvalue()


class Handler(http.server.BaseHTTPRequestHandler):
    hits = []
    crx = b""

    def reply(self, body, kind="text/html; charset=utf-8", code=200):
        body = body.encode() if isinstance(body, str) else body
        self.send_response(code)
        self.send_header("Content-Type", kind); self.send_header("Content-Length", str(len(body)))
        self.end_headers(); self.wfile.write(body)

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        Handler.hits.append("POST " + self.path)
        if self.path == "/in":
            return self.do_GET()
        self.reply("<title>Posted</title><h1>Thanks</h1>")

    def do_GET(self):
        name = self.headers.get("Host", "x").split(".")[0].split(":")[0]
        Handler.hits.append("GET " + name + self.path)
        path = self.path.split("?")[0]
        head = f"<!doctype html><title>{name.title()} page</title><link rel=icon href=/icon.png><style>body{{font:18px sans-serif;margin:40px}}</style>"
        if path == "/icon.png":
            self.reply(icon(name), "image/png")
        elif path == "/a.wav":
            self.reply(SOUND, "audio/wav")
        elif path == "/audio":
            self.reply(head + "<h1>Sound</h1><audio id=a src=/a.wav controls loop></audio>")
        elif path == "/login":  # Remembers the visitor in a cookie that ends with the browser, and the tab in session storage.
            who = "in" if "who=me" in self.headers.get("Cookie", "") else "out"
            self.reply(head + f"""<h1 id=who>{who}</h1><p id=tab></p><form action=/in method=post><input id=u name=u type=email autocomplete=username>
<input id=p name=p type=password><button id=go>Sign in</button></form><script>tab.textContent=sessionStorage.tab||'none'</script>""")
        elif path == "/in":
            self.send_response(200); self.send_header("Set-Cookie", "who=me; HttpOnly; Path=/"); self.send_header("Content-Type", "text/html")
            body = b"<title>Welcome</title><h1>Welcome</h1><script>sessionStorage.tab='signed-in'</script>"
            self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
        elif path == "/strip":  # Goes up to the very top, with something to press and to type in there.
            self.reply(head + """<style>body{margin:0;background:#234;color:#fff}#b,#i,#a{position:absolute;top:4px;height:20px}#b{left:200px;width:120px}#i{left:400px;width:120px}#a{left:560px}</style>
<button id=b>Press</button><input id=i><a id=a href=/>link</a><h1 style=padding:60px>Video</h1><script>n=0;m=0;b.onclick=()=>document.title='pressed '+ ++n;setInterval(()=>m++,50)</script>""")
        elif path.startswith("/crx/"):
            self.reply(Handler.crx, "application/x-chrome-extension")
        elif path == "/form":
            self.reply(head + FORM + "<div style=height:4000px></div>")
        elif path == "/slow":
            threading.Event().wait(3); self.reply(head + "<h1>Slow</h1>")
        elif path == "/noscript":
            self.reply(head + "<p id=js>Page</p><noscript>Scripts are off</noscript><script>document.body.append(' ran')</script>")
        elif path == "/popup":
            self.reply(head + "<h1>Opener</h1>")
        elif path == "/download":
            self.send_response(200); self.send_header("Content-Type", "application/octet-stream"); self.send_header("Content-Length", "600000")
            self.send_header("Content-Disposition", "attachment; filename=wisp-test.bin"); self.end_headers()
            try:
                for _ in range(6): self.wfile.write(b"x" * 100000); self.wfile.flush(); threading.Event().wait(1)
            except OSError: pass
        elif path == "/media":
            self.reply(head + """<canvas id=c width=9 height=9></canvas><video id=v muted></video><video id=w muted autoplay></video><audio id=a src=/a.wav></audio><script>
c.getContext("2d").fillRect(0,0,9,9);const s=c.captureStream(5),out=[],put=x=>{out.push(x);document.title=out.join(", ")};
v.srcObject=s;w.srcObject=s;v.play().then(()=>put("muted played"),e=>put("muted "+e.name));a.play().then(()=>put("loud played"),e=>put("loud "+e.name));
setTimeout(()=>put("attr "+(w.paused?"paused":"plays")),900);document.onclick=()=>v.play().then(()=>put("clicked ok"),e=>put("clicked "+e.name))</script>""")
        elif path == "/iframe":
            self.reply(head + "<h1>Frames</h1><iframe src=https://ad.doubleclick.net/x></iframe>")
        elif path == "/":
            text = "".join(f"<p>Paragraph {i}. The quick brown fox jumps over the lazy dog.</p>" for i in range(200))
            self.reply(head + f"<h1>{name.title()}</h1>{text}")
        else:
            self.reply("not here", code=404)

    def log_message(self, *a):
        pass


class Site:
    def __init__(self):
        self.s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.hits = Handler.hits
        threading.Thread(target=self.s.serve_forever, daemon=True).start()

    def url(self, name, path="/"):
        return f"http://{name}.localhost:{self.s.server_port}{path}"
