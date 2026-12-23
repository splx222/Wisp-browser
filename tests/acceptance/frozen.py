"""Does Wisp still answer while Edge's own process doesn't? And is the memory it shows the real one?

    frozen.py answers COMMAND ...    stops Edge's browser process for 2.5 s right after each command
    frozen.py number                 compares with the private working set Windows reports

Wisp runs on a desktop of its own here, so it has the keyboard without taking it from anybody.
"""
import ctypes, statistics, subprocess, sys, threading, time
import wispctl
from wispctl import Wisp, k, os, u, w
from site_ import Site

USUAL = ["newtab URL", "act split", "exts", "panel passwords", "act layout", "newtab", "newtabs 10", "act finder", "select 1",
         "unload 0", "close 0", "size 1000 700", "go URL", "panel settings", "act field"]


class Startup(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("r", w.LPWSTR), ("desk", w.LPWSTR), ("t", w.LPWSTR)] + [(f"x{i}", w.DWORD) for i in range(8)] + \
               [("show", w.WORD), ("c2", w.WORD)] + [(n, ctypes.c_void_p) for n in "pioe"]


class Info(ctypes.Structure):
    _fields_ = [("h", ctypes.c_void_p), ("t", ctypes.c_void_p), ("pid", w.DWORD), ("tid", w.DWORD)]


def hidden_desktop():
    """subprocess can't say which desktop a program starts on, so this does."""
    name = f"WispTest{os.getpid()}"
    u.CreateDesktopW.restype = ctypes.c_void_p; u.SetThreadDesktop.argtypes = [ctypes.c_void_p]
    d = u.CreateDesktopW(name, None, None, 0, 0x10000000, None); assert d and u.SetThreadDesktop(d)

    def start(args):
        si, pi = Startup(), Info(); si.cb = ctypes.sizeof(si); si.desk = name
        line = ctypes.create_unicode_buffer(subprocess.list2cmdline(args))
        assert k.CreateProcessW(None, line, None, None, False, 0, None, None, ctypes.byref(si), ctypes.byref(pi)), ctypes.GetLastError()
        return wispctl.Process(pi.pid)
    wispctl.subprocess = type("SP", (), {"Popen": staticmethod(start), "TimeoutExpired": subprocess.TimeoutExpired})


def freeze(pid, on):
    nt = ctypes.WinDLL("ntdll"); k.OpenProcess.restype = ctypes.c_void_p; h = ctypes.c_void_p(k.OpenProcess(0x0800, False, pid))
    assert (nt.NtSuspendProcess if on else nt.NtResumeProcess)(h) == 0; k.CloseHandle(h)


def answers(commands):
    site = Site(); slow = []
    with Wisp(args=[site.url("one")]) as a:
        a.loaded(0); a.do("unloadafter Never")
        for cmd in commands:
            while (n := len(a.state()["tabs"])) < 2:
                a.do("newtab " + site.url("two")); time.sleep(.2); a.loaded(n); a.do("select 0"); a.loaded(0)
            time.sleep(.5); a.do("act escape"); time.sleep(.3)
            edge = a.wait(lambda: next((p["pid"] for p in a.state()["processes"] if p["kind"] == "Browser"), None), 5); freeze(edge, True)
            try:
                t = time.time(); th = threading.Thread(target=a.do, args=(cmd.replace("URL", site.url("three")),), daemon=True); th.start()
                th.join(2.5); ms = (time.time() - t) * 1000; time.sleep(max(0, 2.5 - ms / 1000))
            finally:
                freeze(edge, False)
            time.sleep(.4); print(f"      {cmd:16} answered in {ms:5.0f} ms", flush=True)
            if ms > 250: slow.append(cmd)
    return not slow, f"slow: {slow}" if slow else ""


def number():
    with Wisp(args=["https://www.youtube.com/watch?v=aqz-KE-bpKQ"]) as a:
        a.loaded(0, 30); time.sleep(24); s = a.state()  # Past the clean-up, or it would drop in between.
        pids = [p["pid"] for p in s["processes"]] + [a.p.pid]
        ask = "Get-CimInstance Win32_PerfRawData_PerfProc_Process | ? {$_.IDProcess -in " + ",".join(map(str, pids)) + "} | % {$_.WorkingSetPrivate}"
        real = sum(int(x) for x in subprocess.run(["powershell", "-NoProfile", "-c", ask], capture_output=True, text=True).stdout.split()) / 2**20
        shown = statistics.mean((s["total_mb"], a.state()["total_mb"]))
    return abs(shown / real - 1) < .06, f"Wisp says {shown:.0f} MB, Windows {real:.0f} MB"


if __name__ == "__main__":
    if sys.argv[1] == "number": name, (ok, why) = "the memory shown is the real one", number()
    else: hidden_desktop(); name, (ok, why) = "Wisp answers while Edge's process hangs", answers(sys.argv[2:] or USUAL)
    print(f"{'PASS' if ok else 'FAIL'}  {name}  {why}"); sys.exit(not ok)
