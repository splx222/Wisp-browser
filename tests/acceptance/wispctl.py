"""Drives a Wisp started with --automation, without touching the mouse, keyboard or focus.

Commands go in over WM_COPYDATA, the state comes back as a JSON file, screenshots are taken with
PrintWindow. Needs Python 3 and Pillow. Uses its own data folder, never the real profile.
"""
import ctypes, json, os, shutil, subprocess, sys, tempfile, time
from ctypes import wintypes as w
from pathlib import Path
from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parents[2]
EXE = ROOT / "target" / "release" / "wisp.exe"
u, g, k = ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32"), ctypes.WinDLL("kernel32")
u.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
u.SendMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.SendMessageW.restype = ctypes.c_ssize_t
u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.GetDC.restype = g.CreateCompatibleDC.restype = g.CreateCompatibleBitmap.restype = g.SelectObject.restype = ctypes.c_void_p
u.GetDC.argtypes = [w.HWND]; u.ReleaseDC.argtypes = [w.HWND, ctypes.c_void_p]
g.CreateCompatibleDC.argtypes = g.DeleteDC.argtypes = g.DeleteObject.argtypes = [ctypes.c_void_p]
g.CreateCompatibleBitmap.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
g.SelectObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
u.PrintWindow.argtypes = [w.HWND, ctypes.c_void_p, w.UINT]
g.GetDIBits.argtypes = [ctypes.c_void_p, ctypes.c_void_p, w.UINT, w.UINT, ctypes.c_void_p, ctypes.c_void_p, w.UINT]
ENUM = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)


class COPY(ctypes.Structure):
    _fields_ = [("dwData", ctypes.c_size_t), ("cbData", w.DWORD), ("lpData", ctypes.c_void_p)]


def shot(hwnd, path=None):
    r = w.RECT(); u.GetWindowRect(hwnd, ctypes.byref(r))
    W, H = r.right - r.left, r.bottom - r.top
    dc = u.GetDC(None); m = g.CreateCompatibleDC(dc); b = g.CreateCompatibleBitmap(dc, W, H)
    old = g.SelectObject(m, b); u.PrintWindow(hwnd, m, 2); g.SelectObject(m, old)
    bi = (ctypes.c_byte * 40)()
    ctypes.memmove(bi, b"".join(x.to_bytes(4, "little", signed=True) for x in (40, W, -H)) + b"\x01\x00\x20\x00", 16)
    px = ctypes.create_string_buffer(W * H * 4)
    g.GetDIBits(m, b, 0, H, px, bi, 0)
    g.DeleteObject(b); g.DeleteDC(m); u.ReleaseDC(None, dc)
    im = Image.frombuffer("RGB", (W, H), px.raw, "raw", "BGRX", 0, 1)
    if path:
        im.save(path)
    return im


class Process:
    """A process this script didn't start itself, with the parts of Popen used here."""
    def __init__(self, pid):
        k.OpenProcess.restype = ctypes.c_void_p
        self.pid, self.h, self.returncode = pid, ctypes.c_void_p(k.OpenProcess(0x100001, False, pid)), None

    def poll(self):
        if k.WaitForSingleObject(self.h, 0) == 0:
            self.returncode = 0
        return self.returncode

    def wait(self, secs):
        if k.WaitForSingleObject(self.h, int(secs * 1000)) != 0:
            raise subprocess.TimeoutExpired("wisp", secs)
        self.returncode = 0

    def kill(self):
        k.TerminateProcess(self.h, 1)


class Wisp:
    def __init__(self, data=None, args=(), keep=False, exe=EXE):
        self.data = Path(data) if data else Path(tempfile.mkdtemp(prefix="wisp-test-"))
        if not keep and self.data.exists():
            assert "wisp" in self.data.name.lower()
            shutil.rmtree(self.data, ignore_errors=True)
        self.data.mkdir(parents=True, exist_ok=True)
        self.p = subprocess.Popen([str(exe), "--automation", f"--data-dir={self.data}", *args])
        try:
            self.h = self.wait(lambda: self.windows("WispWindow"), 15)[0]
            self.wait(lambda: self.state()["tabs"], 15)
        except BaseException:
            self.p.kill()
            raise

    def windows(self, cls=""):
        out = []
        def cb(h, _):
            pid = w.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(pid))
            n = ctypes.create_unicode_buffer(99); u.GetClassNameW(h, n, 99)
            if pid.value == self.p.pid and n.value.startswith(cls) and u.IsWindowVisible(h):
                out.append(h)
            return True
        u.EnumWindows(ENUM(cb), 0)
        return out

    def children(self, cls):
        """The child windows whose class starts like this."""
        out = []
        def cb(h, _):
            n = ctypes.create_unicode_buffer(99); u.GetClassNameW(h, n, 99)
            if n.value.startswith(cls): out.append(h)
            return True
        u.EnumChildWindows(self.h, ENUM(cb), 0)
        return out

    def popups(self):
        """The open popups by kind, as window handles."""
        return self.state()["windows"]

    def layers(self):
        """The popups as pictures. Wisp hands them over itself: PrintWindow loses transparency."""
        f = self.data / "layers.json"
        self.do(f"layers {f}")
        out = []
        for i, v in enumerate(json.loads(f.read_text())):
            im = Image.frombuffer("RGBA", v["full"], Path(f"{f}.{i}").read_bytes(), "raw", "BGRA", 0, 1)
            (x, y), (W, H) = v["from"], v["size"]
            out.append((v, im.crop((x, y, x + W, y + H)).point(lambda c, a=v["alpha"]: c * a // 255)))
        return out

    def picture(self, path=None):
        """The whole window with everything that floats over it."""
        im = shot(self.h).convert("RGB")
        r = w.RECT(); u.GetWindowRect(self.h, ctypes.byref(r))
        # The tint of the half a tab would open in: one colour with one opacity, no picture.
        for h in self.windows("WispPopup"):
            a, f = ctypes.c_ubyte(), w.DWORD()
            if u.GetLayeredWindowAttributes(h, None, ctypes.byref(a), ctypes.byref(f)) and f.value & 2 and a.value > 8:
                g = shot(h); u.GetWindowRect(h, ctypes.byref(q := w.RECT())); box = (q.left - r.left, q.top - r.top)
                im.paste(Image.blend(im.crop((*box, box[0] + g.width, box[1] + g.height)), g, a.value / 255), box)
        for v, p in self.layers():
            box = (v["at"][0] - r.left, v["at"][1] - r.top)
            under = im.crop((*box, box[0] + p.width, box[1] + p.height))
            a = Image.merge("RGB", [p.getchannel("A")] * 3)
            im.paste(ImageChops.add(ImageChops.multiply(under, ImageChops.invert(a)), p.convert("RGB")), box)
        if path:
            im.save(path)
        return im

    def click(self, x, y):
        """A real click into the visible page, in pixels. Only this counts as the user's own."""
        kids = []
        def cb(h, _):
            n = ctypes.create_unicode_buffer(99); u.GetClassNameW(h, n, 99)
            if n.value == "Chrome_RenderWidgetHostHWND" and u.IsWindowVisible(h):
                kids.append(h)
            return True
        u.EnumChildWindows(self.h, ENUM(cb), 0)
        for m, b in ((0x200, 0), (0x201, 1), (0x202, 0)):
            u.PostMessageW(kids[0], m, b, y << 16 | x); time.sleep(0.05)

    def do(self, line):
        b = line.encode()
        buf = ctypes.create_string_buffer(b, len(b))
        c = COPY(0x57495351, len(b), ctypes.cast(buf, ctypes.c_void_p))
        u.SendMessageW(self.h, 0x4A, 0, ctypes.addressof(c))

    def state(self):
        f = self.data / "dump.json"
        f.unlink(missing_ok=True)
        self.do(f"dump {f}")
        for _ in range(100):
            if f.exists():
                return json.loads(f.read_text(encoding="utf8"))
            time.sleep(0.02)
        raise RuntimeError("Wisp didn't answer")

    def wait(self, f, secs=30, step=0.1):
        end = time.time() + secs
        while time.time() < end:
            v = f()
            if v:
                return v
            if self.p.poll() is not None:
                raise RuntimeError(f"Wisp exited with {self.p.returncode}")
            time.sleep(step)
        raise TimeoutError("condition not met")

    def tab(self, i):
        return self.state()["tabs"][i]

    def js(self, code, secs=10):
        self.do("script " + code)
        return json.loads(self.wait(lambda: self.state()["script"], secs) or "null")

    def loaded(self, i, secs=40):
        """Waits until tab i is Live and has stopped loading."""
        return self.wait(lambda: (lambda t: t["internal"] == "Live" and not t["busy"] and t)(self.tab(i)), secs)

    def follow(self, secs=20):
        """Waits until this Wisp has gone and carries on with the one that starts in its place."""
        n = ctypes.create_unicode_buffer(99); u.GetClassNameW(self.h, n, 99); old = self.p.pid
        self.p.wait(secs); u.FindWindowW.restype = w.HWND
        end = time.time() + secs
        while time.time() < end:
            h, pid = u.FindWindowW(n.value, None), w.DWORD()
            if h and u.GetWindowThreadProcessId(h, ctypes.byref(pid)) and pid.value != old:
                self.h, self.p = h, Process(pid.value)
                return self.wait(lambda: self.state()["tabs"], 15)
            time.sleep(.05)
        raise TimeoutError("Wisp didn't start again")

    def quit(self):
        if self.p.poll() is None:
            self.do("quit")
            try:
                self.p.wait(10)
            except subprocess.TimeoutExpired:
                self.p.kill()

    def __enter__(self):
        return self

    def __exit__(self, *a):
        self.quit()
