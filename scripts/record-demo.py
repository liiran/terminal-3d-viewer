"""Record the README demo: the viewer in a real Windows Terminal window that
is resized while it runs, so the picture can be seen following the size.

Windows only. Needs Windows Terminal (wt.exe), ffmpeg, Python 3 with numpy,
and a release build (cargo build --release).

    python scripts/record-demo.py --ffmpeg C:/path/to/ffmpeg.exe

What it does, step by step:

1. Picks a monitor: a secondary one if there is one (the main monitor is
   where people usually have their own work open), and a fixed rectangle in
   its middle, big enough for the terminal at its largest.
2. Privacy backdrop: opens a plain borderless window of one dark colour that
   covers exactly that rectangle and stays on top. The recording is taken of
   that rectangle only, so nothing else on the desktop (other windows, the
   wallpaper, notifications) can end up in a frame.
3. Opens a new Windows Terminal window running the viewer, with a title of
   its own so it can be found, and puts it on top of the backdrop.
4. Starts ffmpeg's screen grabber (gdigrab) on the rectangle, without the
   mouse pointer.
5. Resizes the terminal smoothly: small, then large, then medium. The viewer
   notices each new size and draws a bigger or smaller picture.
6. Closes the terminal, the backdrop and ffmpeg, whatever happened.
7. Checks every frame: the margin between the largest terminal and the edge
   of the rectangle must be backdrop colour only (or the terminal's shadow
   on it), and the middle must show the terminal. If either fails, nothing
   is kept.
8. Writes docs/media/demo.mp4 (H.264) and docs/media/demo.gif, and a few
   still frames to out/demo-check/ (git-ignored) to look at by eye before
   committing. The raw capture is deleted.
"""

import argparse
import ctypes
import os
import shutil
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TITLE = "terminal-3d-viewer demo"
BACKDROP_TITLE = "record-demo backdrop"
BACKDROP_RGB = (30, 33, 41)
FAILED_FRAME = os.environ.get("RECORD_DEMO_FAILED_FRAME")  # debugging aid

# The recorded rectangle, and the terminal's largest size inside it.
CAPTURE_W, CAPTURE_H = 1280, 800
MARGIN = 24
FPS = 30

# (seconds, window width, window height): the window size at each moment;
# in between, it moves smoothly from one to the next. Small, large, medium.
SMALL = (480, 300)  # Windows Terminal will not go narrower than 480
LARGE = (CAPTURE_W - 2 * MARGIN, CAPTURE_H - 2 * MARGIN)
MEDIUM = (860, 540)
SCHEDULE = [
    (0.0, *SMALL),
    (1.8, *SMALL),
    (5.0, *LARGE),
    (6.6, *LARGE),
    (8.4, *MEDIUM),
    (10.4, *MEDIUM),
]

user32 = ctypes.windll.user32
HWND_TOPMOST = wintypes.HWND(-1)
SWP_SHOWWINDOW = 0x0040
SWP_NOACTIVATE = 0x0010
SW_RESTORE = 9
WM_CLOSE = 0x0010


def dpi_aware():
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
    except Exception:
        user32.SetProcessDPIAware()


# ---------------------------------------------------------------- monitors

class MONITORINFO(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("rcMonitor", wintypes.RECT),
                ("rcWork", wintypes.RECT), ("dwFlags", wintypes.DWORD)]


def monitors():
    """[(left, top, right, bottom, is_primary)] for every monitor."""
    found = []
    proc_type = ctypes.WINFUNCTYPE(ctypes.c_int, wintypes.HMONITOR, wintypes.HDC,
                                   ctypes.POINTER(wintypes.RECT), wintypes.LPARAM)

    def callback(handle, _hdc, _rect, _data):
        info = MONITORINFO()
        info.cbSize = ctypes.sizeof(info)
        user32.GetMonitorInfoW(handle, ctypes.byref(info))
        r = info.rcWork
        found.append((r.left, r.top, r.right, r.bottom, bool(info.dwFlags & 1)))
        return 1

    user32.EnumDisplayMonitors(None, None, proc_type(callback), 0)
    return found


def capture_rect():
    """A CAPTURE_W x CAPTURE_H rectangle in the middle of a secondary
    monitor's work area, or of the main one if it is the only one."""
    mons = monitors()
    secondary = [m for m in mons if not m[4]]
    left, top, right, bottom, _ = (secondary or mons)[0]
    if right - left < CAPTURE_W or bottom - top < CAPTURE_H:
        sys.exit(f"monitor work area {right - left}x{bottom - top} is smaller than {CAPTURE_W}x{CAPTURE_H}")
    x = left + (right - left - CAPTURE_W) // 2
    y = top + (bottom - top - CAPTURE_H) // 2
    return x, y


# ----------------------------------------------------------------- windows

def windows_titled(title):
    found = []
    proc_type = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)

    def callback(hwnd, _data):
        length = user32.GetWindowTextLengthW(hwnd)
        if length:
            buffer = ctypes.create_unicode_buffer(length + 1)
            user32.GetWindowTextW(hwnd, buffer, length + 1)
            if buffer.value == title:
                found.append(hwnd)
        return True

    user32.EnumWindows(proc_type(callback), 0)
    return found


def wait_for_window(title, timeout):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        found = windows_titled(title)
        if found:
            return found[0]
        time.sleep(0.1)
    raise RuntimeError(f"no window titled {title!r} appeared within {timeout} s")


def place(hwnd, x, y, w, h):
    user32.SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE)


user32.WindowFromPoint.argtypes = [wintypes.POINT]
user32.WindowFromPoint.restype = wintypes.HWND
user32.GetAncestor.argtypes = [wintypes.HWND, ctypes.c_uint]
user32.GetAncestor.restype = wintypes.HWND


def on_top_at(hwnd, x, y):
    """Is `hwnd` the window a person would see at screen point (x, y)?"""
    under = user32.GetAncestor(user32.WindowFromPoint(wintypes.POINT(x, y)), 2)  # GA_ROOT
    return under == hwnd


def viewer_pids():
    out = subprocess.run(["tasklist", "/FI", "IMAGENAME eq terminal-3d-viewer.exe", "/FO", "CSV", "/NH"],
                         capture_output=True, text=True).stdout
    return {line.split('","')[1] for line in out.splitlines() if line.startswith('"terminal-3d-viewer')}


def run_backdrop(x, y, w, h):
    """The privacy backdrop: one plain colour, no border, always on top.
    Runs in its own process so the recorder can always kill it."""
    import tkinter
    dpi_aware()
    root = tkinter.Tk()
    root.title(BACKDROP_TITLE)
    root.overrideredirect(True)
    root.configure(background="#%02x%02x%02x" % BACKDROP_RGB, cursor="none")
    root.geometry(f"{w}x{h}+{x}+{y}")
    root.attributes("-topmost", True)
    root.after(60_000, root.destroy)  # never outlive a stuck recorder
    root.mainloop()


# ----------------------------------------------------------------- recording

def size_at(t):
    """The window size at time t, easing between the schedule's points."""
    for (t0, w0, h0), (t1, w1, h1) in zip(SCHEDULE, SCHEDULE[1:]):
        if t <= t1:
            f = 0.0 if t1 == t0 else max(0.0, (t - t0) / (t1 - t0))
            f = f * f * (3 - 2 * f)  # smooth start and stop
            return round(w0 + (w1 - w0) * f), round(h0 + (h1 - h0) * f)
    return SCHEDULE[-1][1:]


def record(ffmpeg, model, raw_path):
    """Make the raw capture. Returns how many seconds to cut from its start."""
    cx, cy = capture_rect()
    if windows_titled(TITLE) or windows_titled(BACKDROP_TITLE):
        sys.exit(f"a window titled {TITLE!r} is already open; close it first")
    pids_before = viewer_pids()
    backdrop = terminal = grabber = None
    try:
        backdrop = subprocess.Popen([sys.executable, os.path.abspath(__file__), "--backdrop",
                                     str(cx), str(cy), str(CAPTURE_W), str(CAPTURE_H)])
        wait_for_window(BACKDROP_TITLE, 10)
        time.sleep(0.5)

        w, h = size_at(0)
        x, y = cx + (CAPTURE_W - w) // 2, cy + (CAPTURE_H - h) // 2
        exe = os.path.join(ROOT, "target", "release", "terminal-3d-viewer.exe")
        subprocess.run(["wt.exe", "-w", "new", "--pos", f"{x},{y}", "--title", TITLE,
                        "--suppressApplicationTitle", "-d", ROOT, exe, model], check=True, timeout=20)
        terminal = wait_for_window(TITLE, 15)
        centre = (cx + CAPTURE_W // 2, cy + CAPTURE_H // 2)
        # Windows Terminal is still setting itself up when its window first
        # appears and may move or re-stack it, so keep placing it until it
        # is settled on top of the backdrop.
        end = time.monotonic() + 3.0
        while time.monotonic() < end or not on_top_at(terminal, *centre):
            if time.monotonic() > end + 10:
                raise RuntimeError("the terminal window would not come in front of the backdrop")
            user32.ShowWindow(terminal, SW_RESTORE)
            place(terminal, x, y, w, h)
            time.sleep(0.2)

        lead = 1.0
        grabber = subprocess.Popen(
            [ffmpeg, "-hide_banner", "-loglevel", "error", "-y",
             "-f", "gdigrab", "-framerate", str(FPS), "-draw_mouse", "0",
             "-offset_x", str(cx), "-offset_y", str(cy), "-video_size", f"{CAPTURE_W}x{CAPTURE_H}",
             "-t", f"{lead + SCHEDULE[-1][0] + 0.3:.2f}", "-i", "desktop",
             "-c:v", "libx264rgb", "-preset", "ultrafast", "-qp", "0", raw_path],
            stdin=subprocess.DEVNULL)
        time.sleep(lead)

        start = time.monotonic()
        while (t := time.monotonic() - start) <= SCHEDULE[-1][0]:
            w, h = size_at(t)
            place(terminal, cx + (CAPTURE_W - w) // 2, cy + (CAPTURE_H - h) // 2, w, h)
            if not on_top_at(terminal, *centre):
                raise RuntimeError(f"something covered the terminal {t:.1f} s into the recording")
            time.sleep(1 / FPS)
        grabber.wait(timeout=30)
        if grabber.returncode != 0:
            raise RuntimeError(f"ffmpeg failed with code {grabber.returncode}")
        # ffmpeg's clock starts with its first grabbed frame, a little after
        # it is launched, so cut slightly less than the wait before resizing.
        return max(0.0, lead - 0.5)
    finally:
        if grabber and grabber.poll() is None:
            grabber.kill()
        if terminal:
            user32.PostMessageW(terminal, WM_CLOSE, 0, 0)
        if backdrop and backdrop.poll() is None:
            backdrop.kill()
        time.sleep(1.0)
        for pid in viewer_pids() - pids_before:
            subprocess.run(["taskkill", "/F", "/PID", pid], capture_output=True)


def check_margins(ffmpeg, raw_path):
    """Every frame's margin, outside the terminal at its largest, must be
    the backdrop colour. Returns the number of frames checked."""
    import numpy as np
    decoder = subprocess.Popen([ffmpeg, "-hide_banner", "-loglevel", "error", "-i", raw_path,
                                "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], stdout=subprocess.PIPE)
    size = CAPTURE_W * CAPTURE_H * 3
    edge = MARGIN - 2  # leave the terminal's own thin border alone
    frames = 0
    try:
        while chunk := decoder.stdout.read(size):
            if len(chunk) < size:
                break
            frame = np.frombuffer(chunk, np.uint8).reshape(CAPTURE_H, CAPTURE_W, 3).astype(int)
            margin = np.ones((CAPTURE_H, CAPTURE_W), bool)
            margin[edge:-edge, edge:-edge] = False
            # The terminal's drop shadow darkens the backdrop around it, so a
            # margin pixel may be the backdrop colour times a factor from
            # 0.4 to 1, but nothing else.
            back = np.array(BACKDROP_RGB)
            k = np.clip((frame * back).sum(axis=2) / (back * back).sum(), 0.4, 1.0)
            off = margin & (np.abs(frame - k[..., None] * back).max(axis=2) > 3)
            if off.any():
                ys, xs = np.nonzero(off)
                if FAILED_FRAME:
                    from PIL import Image
                    Image.fromarray(frame.astype(np.uint8)).save(FAILED_FRAME)
                raise RuntimeError(f"frame {frames}: {off.sum()} margin pixels are not backdrop colour, "
                                   f"within x {xs.min()}-{xs.max()}, y {ys.min()}-{ys.max()}")
            # And the terminal must really be there, in the middle.
            middle = frame[CAPTURE_H // 2 - 20:CAPTURE_H // 2 + 20, CAPTURE_W // 2 - 20:CAPTURE_W // 2 + 20]
            if (np.abs(middle - BACKDROP_RGB).max(axis=2) <= 3).mean() > 0.5:
                raise RuntimeError(f"frame {frames}: the terminal is missing from the middle")
            frames += 1
    finally:
        decoder.kill()
        decoder.wait()  # it holds the raw file open; let go before deleting
    return frames


def main():
    if len(sys.argv) == 6 and sys.argv[1] == "--backdrop":
        run_backdrop(*map(int, sys.argv[2:]))
        return
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--ffmpeg", default=shutil.which("ffmpeg") or "ffmpeg")
    parser.add_argument("--model", default=os.path.join("models", "Avocado.glb"))
    parser.add_argument("--gif-width", type=int, default=800)
    parser.add_argument("--gif-fps", type=int, default=12)
    args = parser.parse_args()
    dpi_aware()

    media = os.path.join(ROOT, "docs", "media")
    check = os.path.join(ROOT, "out", "demo-check")
    os.makedirs(media, exist_ok=True)
    shutil.rmtree(check, ignore_errors=True)
    os.makedirs(check)
    scratch = tempfile.mkdtemp(prefix="record-demo-")
    try:
        raw = os.path.join(scratch, "raw.mkv")
        cut = record(args.ffmpeg, os.path.join(ROOT, args.model), raw)
        print(f"privacy check: {check_margins(args.ffmpeg, raw)} frames, margins all backdrop colour")
        length = f"{SCHEDULE[-1][0]:.2f}"
        trim = ["-ss", f"{cut:.2f}", "-t", length, "-i", raw]
        ff = [args.ffmpeg, "-hide_banner", "-loglevel", "error", "-y"]
        subprocess.run(ff + trim + ["-vf", "fps=1", os.path.join(check, "frame-%02d.png")], check=True)
        subprocess.run(ff + trim + ["-c:v", "libx264", "-preset", "slow", "-crf", "22", "-tune", "animation",
                                    "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-an",
                                    os.path.join(media, "demo.mp4")], check=True)
        scale = f"fps={args.gif_fps},scale={args.gif_width}:-1:flags=lanczos"
        subprocess.run(ff + trim + ["-vf", f"{scale},split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];"
                                    "[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
                                    os.path.join(media, "demo.gif")], check=True)
    finally:
        # Never leave the raw capture behind.
        for _ in range(10):
            shutil.rmtree(scratch, ignore_errors=True)
            if not os.path.exists(scratch):
                break
            time.sleep(0.5)
        else:
            print(f"could not delete the raw capture in {scratch}; delete it by hand", file=sys.stderr)
    for name in ("demo.gif", "demo.mp4"):
        print(f"{name}: {os.path.getsize(os.path.join(media, name)) / 1e6:.2f} MB")
    print(f"look at the frames in {check} before committing")


if __name__ == "__main__":
    main()
