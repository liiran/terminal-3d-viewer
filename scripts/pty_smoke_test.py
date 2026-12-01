"""Run the interactive viewer inside an invisible pseudo-terminal (Windows).

The interactive mode cannot be tested from a script in the normal way: it
refuses to start unless it is attached to a terminal. Windows can create a
"pseudo console": a terminal with no window, whose screen output arrives
on a pipe and whose keyboard is another pipe. This script starts the viewer
in one, presses some keys, and checks that:

- half-block characters in 24-bit colour were drawn,
- pausing with space stops the output and resuming restarts it,
- an arrow key causes a redraw while paused,
- making the terminal larger redraws the picture at the new size,
- `q` ends the program with exit code 0,
- the terminal was put back (alternate screen left, cursor shown again).

Usage:
    python scripts/pty_smoke_test.py target/release/terminal-3d-viewer.exe --demo

Windows 10 version 1809 or later only. Uses nothing outside the standard
library.
"""
import ctypes
import os
import subprocess
import sys
import threading
import time
from ctypes import wintypes

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

COLUMNS, ROWS = 80, 24
EXTENDED_STARTUPINFO_PRESENT = 0x00080000
STARTF_USESTDHANDLES = 0x00000100
PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE = 0x00020016
WAIT_TIMEOUT = 0x102


class COORD(ctypes.Structure):
    _fields_ = [("X", wintypes.SHORT), ("Y", wintypes.SHORT)]


class STARTUPINFOW(ctypes.Structure):
    _fields_ = [
        ("cb", wintypes.DWORD), ("lpReserved", wintypes.LPWSTR), ("lpDesktop", wintypes.LPWSTR),
        ("lpTitle", wintypes.LPWSTR), ("dwX", wintypes.DWORD), ("dwY", wintypes.DWORD),
        ("dwXSize", wintypes.DWORD), ("dwYSize", wintypes.DWORD), ("dwXCountChars", wintypes.DWORD),
        ("dwYCountChars", wintypes.DWORD), ("dwFillAttribute", wintypes.DWORD), ("dwFlags", wintypes.DWORD),
        ("wShowWindow", wintypes.WORD), ("cbReserved2", wintypes.WORD), ("lpReserved2", ctypes.c_void_p),
        ("hStdInput", wintypes.HANDLE), ("hStdOutput", wintypes.HANDLE), ("hStdError", wintypes.HANDLE),
    ]


class STARTUPINFOEXW(ctypes.Structure):
    _fields_ = [("StartupInfo", STARTUPINFOW), ("lpAttributeList", ctypes.c_void_p)]


class PROCESS_INFORMATION(ctypes.Structure):
    _fields_ = [
        ("hProcess", wintypes.HANDLE), ("hThread", wintypes.HANDLE),
        ("dwProcessId", wintypes.DWORD), ("dwThreadId", wintypes.DWORD),
    ]


kernel32.CreatePseudoConsole.argtypes = [COORD, wintypes.HANDLE, wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(ctypes.c_void_p)]
kernel32.CreatePseudoConsole.restype = ctypes.c_long
kernel32.ClosePseudoConsole.argtypes = [ctypes.c_void_p]
kernel32.ResizePseudoConsole.argtypes = [ctypes.c_void_p, COORD]
kernel32.ResizePseudoConsole.restype = ctypes.c_long
kernel32.InitializeProcThreadAttributeList.argtypes = [ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, ctypes.POINTER(ctypes.c_size_t)]
kernel32.UpdateProcThreadAttribute.argtypes = [ctypes.c_void_p, wintypes.DWORD, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_void_p]
kernel32.CreateProcessW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.BOOL, wintypes.DWORD, ctypes.c_void_p, wintypes.LPCWSTR, ctypes.c_void_p, ctypes.POINTER(PROCESS_INFORMATION)]
kernel32.ReadFile.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD), ctypes.c_void_p]
kernel32.WriteFile.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD), ctypes.c_void_p]
kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
kernel32.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
kernel32.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
kernel32.CreatePipe.argtypes = [ctypes.POINTER(wintypes.HANDLE), ctypes.POINTER(wintypes.HANDLE), ctypes.c_void_p, wintypes.DWORD]


def check(ok, what):
    if not ok:
        raise OSError(f"{what} failed: error {ctypes.get_last_error()}")


def pipe():
    read, write = wintypes.HANDLE(), wintypes.HANDLE()
    check(kernel32.CreatePipe(ctypes.byref(read), ctypes.byref(write), None, 0), "CreatePipe")
    return read, write


class Session:
    """The viewer running in a pseudo console."""

    def __init__(self, command):
        keys_read, self.keys_write = pipe()
        self.screen_read, screen_write = pipe()
        self.console = ctypes.c_void_p()
        result = kernel32.CreatePseudoConsole(COORD(COLUMNS, ROWS), keys_read, screen_write, 0, ctypes.byref(self.console))
        if result != 0:
            raise OSError(f"CreatePseudoConsole failed: {result:#x}")
        # The console keeps its own copies of these two ends.
        kernel32.CloseHandle(keys_read)
        kernel32.CloseHandle(screen_write)

        size = ctypes.c_size_t()
        kernel32.InitializeProcThreadAttributeList(None, 1, 0, ctypes.byref(size))
        self.attributes = ctypes.create_string_buffer(size.value)
        check(kernel32.InitializeProcThreadAttributeList(self.attributes, 1, 0, ctypes.byref(size)), "InitializeProcThreadAttributeList")
        check(
            kernel32.UpdateProcThreadAttribute(
                self.attributes, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, self.console, ctypes.sizeof(ctypes.c_void_p), None, None
            ),
            "UpdateProcThreadAttribute",
        )
        startup = STARTUPINFOEXW()
        startup.StartupInfo.cb = ctypes.sizeof(STARTUPINFOEXW)
        # "Use these standard handles", with none given: without this the
        # child would inherit this script's own (possibly redirected) output
        # instead of using the pseudo console.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES
        startup.lpAttributeList = ctypes.cast(self.attributes, ctypes.c_void_p)
        self.process = PROCESS_INFORMATION()
        command_line = ctypes.create_unicode_buffer(subprocess.list2cmdline(command))
        check(
            kernel32.CreateProcessW(None, command_line, None, None, False, EXTENDED_STARTUPINFO_PRESENT, None, None, ctypes.byref(startup), ctypes.byref(self.process)),
            "CreateProcessW",
        )

        self.output = bytearray()
        self.lock = threading.Lock()
        threading.Thread(target=self._read_screen, daemon=True).start()

    def _read_screen(self):
        buffer = ctypes.create_string_buffer(65536)
        got = wintypes.DWORD()
        while kernel32.ReadFile(self.screen_read, buffer, len(buffer), ctypes.byref(got), None) and got.value:
            with self.lock:
                self.output += buffer.raw[: got.value]

    def output_length(self):
        with self.lock:
            return len(self.output)

    def text(self):
        with self.lock:
            return self.output.decode("utf-8", errors="replace")

    def press(self, keys):
        data = keys.encode()
        written = wintypes.DWORD()
        check(kernel32.WriteFile(self.keys_write, data, len(data), ctypes.byref(written), None), "WriteFile")

    def bytes_during(self, seconds):
        """How much screen output arrives in the next `seconds`."""
        before = self.output_length()
        time.sleep(seconds)
        return self.output_length() - before

    def wait_for_exit(self, seconds):
        """The exit code, or None if still running after `seconds`."""
        if kernel32.WaitForSingleObject(self.process.hProcess, int(seconds * 1000)) == WAIT_TIMEOUT:
            return None
        code = wintypes.DWORD()
        kernel32.GetExitCodeProcess(self.process.hProcess, ctypes.byref(code))
        return code.value

    def close(self):
        if self.wait_for_exit(0) is None:
            kernel32.TerminateProcess(self.process.hProcess, 99)
        kernel32.ClosePseudoConsole(self.console)


def main():
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    failures = []

    def expect(ok, what):
        print(("ok    " if ok else "FAIL  ") + what)
        if not ok:
            failures.append(what)

    session = Session([os.path.abspath(sys.argv[1])] + sys.argv[2:])
    try:
        time.sleep(1.5)
        text = session.text()
        expect(session.wait_for_exit(0) is None, "still running after 1.5 s")
        expect("\x1b[?1049h" in text, "switched to the alternate screen")
        expect("\x1b[?25l" in text, "hid the cursor")
        expect(text.count("▀") > 100, f"drew half-block characters ({text.count(chr(0x2580))} seen)")
        expect("\x1b[38;2;" in text and "\x1b[48;2;" in text, "used 24-bit text and background colours")

        spinning = session.bytes_during(1.0)
        expect(spinning > 1000, f"keeps redrawing while spinning ({spinning} bytes in 1 s)")

        session.press(" ")
        time.sleep(0.5)
        paused = session.bytes_during(1.0)
        expect(paused == 0, f"space pauses: no output while paused ({paused} bytes in 1 s)")

        before = session.output_length()
        session.press("\x1b[C")  # right arrow
        time.sleep(0.5)
        expect(session.output_length() > before, "right arrow redraws the model while paused")
        before = session.output_length()
        session.press("+")
        time.sleep(0.5)
        expect(session.output_length() > before, "+ redraws the model (zoom) while paused")
        still = session.bytes_during(1.0)
        expect(still == 0, f"no output once the keys stop ({still} bytes in 1 s)")

        # Make the terminal larger while paused. The old picture had
        # 80 x 24 = 1920 cells; a redraw at the new size has 100 x 30 = 3000.
        before = len(session.text())
        kernel32.ResizePseudoConsole(session.console, COORD(100, 30))
        time.sleep(1.0)
        blocks = session.text()[before:].count("▀")
        expect(blocks > 2500, f"resize redraws the picture at the new size ({blocks} cells drawn)")

        session.press(" ")
        time.sleep(0.3)
        resumed = session.bytes_during(1.0)
        expect(resumed > 1000, f"space resumes the spin ({resumed} bytes in 1 s)")

        session.press("q")
        code = session.wait_for_exit(3.0)
        expect(code == 0, f"q quits with exit code 0 (got {code})")
        time.sleep(0.3)
        tail = session.text()[-400:]
        expect("\x1b[?1049l" in tail, "left the alternate screen on exit")
        expect("\x1b[?25h" in tail, "showed the cursor again on exit")
    finally:
        session.close()

    if failures:
        raise SystemExit(f"{len(failures)} check(s) failed")
    print("all checks passed")


if __name__ == "__main__":
    main()
