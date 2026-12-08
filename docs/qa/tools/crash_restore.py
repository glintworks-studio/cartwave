"""Crash recovery and the command line, proved like a person (BA22; the launch dialog, Run 16 §3.2).

    factory display run --x11 -- python3 crash_restore.py --app <cartwave binary> --basics <factory cli/basics> --out <dir>

Runs only inside the private display (the factory's `basics` library refuses anything else). It starts Cartwave itself,
drives it with real input (XTEST), and stops or kills only the process it started, through its own process handle.

1. The command line: `--help`, `--version` and an unknown flag print text and exit, with no window, no data folder and
   no state file.
2. Restore: open a saved song, add tracks with real keys (structural changes, autosaved at once), kill the app, start
   it again: the restore dialog (Restore the white default, Don't Restore beside it; the status line doesn't say
   "Saved"). Enter presses Restore; check the song (unsaved, its own file name), save with Ctrl+S, compare the saved
   file with the recovery file taken just before the kill (bytes) and the song with what was on screen before the kill
   (tracks, clips, tempo). Then quit cleanly from File > Exit: the recovery file and the session marker are gone and
   the next start offers nothing.
3. Don't Restore: the same crash, then a real click on Don't Restore: the song isn't restored, the recovery copy and
   its note are gone (the work kept aside as recovery-declined.cartwave), the song's own file is untouched, and a
   crash after that offers nothing.
   Then Esc (the owner, Run 17): the same crash, Esc is Don't Restore, with the same results.
4. The dialog left open: a click on the dimmed window answers nothing; the app is killed with the dialog open:
   the copy is untouched and offered again; the window is closed (what a window manager sends for its close button)
   with the dialog open: the copy is kept and offered again; then Restore brings the song back.

Writes <out>/result.txt (one line per check, PASS/FAIL), <out>/restore-offer.png and the app logs. A check that can't
run (a missing file, any exception) is a FAIL line; the next section still runs and result.txt is always written.
"""
import argparse
import ctypes
import filecmp
import os
import shutil
import subprocess
import sys
import time

CRASH = "Cartwave closed unexpectedly. Restore the song you were working on?"
SONG = "v7_studio_demo.cartwave"
DIALOG = {"name": "restore", "buttons": ["Restore", "Don't Restore"], "default": "Restore"}


class _ClientMessage(ctypes.Structure):
    _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
                ("display", ctypes.c_void_p), ("window", ctypes.c_ulong), ("message_type", ctypes.c_ulong),
                ("format", ctypes.c_int), ("data", ctypes.c_long * 5)]


class _XEvent(ctypes.Union):
    _fields_ = [("xclient", _ClientMessage), ("pad", ctypes.c_long * 24)]


def close_window(x):
    """What a window manager sends when a person clicks the window's close button (WM_DELETE_WINDOW): the private
    display has no window manager, so this sends it to the app's top-level window itself."""
    lib = x.x11
    lib.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    lib.XInternAtom.restype = ctypes.c_ulong
    lib.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
    w = x.app_window()
    ev = _XEvent()
    ev.xclient.type = 33  # ClientMessage
    ev.xclient.window = w
    ev.xclient.message_type = lib.XInternAtom(x.d, b"WM_PROTOCOLS", 0)
    ev.xclient.format = 32
    ev.xclient.data[0] = lib.XInternAtom(x.d, b"WM_DELETE_WINDOW", 0)
    lib.XSendEvent(x.d, w, 0, 0, ctypes.byref(ev))
    lib.XFlush(x.d)


def same(a, b):
    """Whether two files hold the same bytes; a missing file is a mismatch (a FAIL line), never an exception."""
    return os.path.isfile(a) and os.path.isfile(b) and filecmp.cmp(a, b, shallow=False)


def dialog_of(s):
    d = s.get("dialog") or {}
    return {k: d.get(k) for k in DIALOG}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", required=True)
    ap.add_argument("--basics", required=True, help="the factory's cli/basics folder (basics.py, xin.py)")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    sys.path.insert(0, a.basics)
    import basics  # noqa: E402
    import xin  # noqa: E402
    import procs  # noqa: E402
    from screens.menus import pick  # noqa: E402

    out = os.path.abspath(a.out)
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    lines = []
    repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))

    def scrub(text):
        """The report names no one's folders (PV1): the output folder <out>, the repository <repo>, home ~."""
        for d, label in ((out, "<out>"), (repo, "<repo>"), (os.path.expanduser("~"), "~")):
            for v in {d, d.replace("\\", "\\\\"), d.replace("\\", "/")}:
                if v and v not in ("/", "~"):
                    text = text.replace(v, label)
        return text

    def check(name, ok, detail=""):
        lines.append(scrub(f"{'PASS' if ok else 'FAIL'}\t{name}\t{detail}"))
        print(lines[-1], flush=True)
        return ok

    try:
        # 1. The command line.
        for flags, code, stream, starts in (
            (["--help"], 0, "stdout", "Usage: cartwave"),
            (["--version"], 0, "stdout", "Cartwave "),
            (["--no-such-flag"], 2, "stderr", "cartwave: unknown option '--no-such-flag'"),
        ):
            data = os.path.join(out, "cli-data")
            state = os.path.join(out, "cli-state.json")
            env = dict(os.environ, CARTWAVE_DATA_DIR=data, CARTWAVE_AUDIO="0", CARTWAVE_DEV="1", CARTWAVE_STATE_OUT=state)
            t0 = time.time()
            r = subprocess.run([a.app] + flags, env=env, capture_output=True, text=True, timeout=20)
            dt = time.time() - t0
            text = r.stdout if stream == "stdout" else r.stderr
            with open(os.path.join(out, f"cli{flags[0]}.txt"), "w") as f:
                f.write(scrub(f"$ cartwave {' '.join(flags)}\nexit {r.returncode} in {dt:.2f} s\n--- stdout\n{r.stdout}--- stderr\n{r.stderr}"))
            check(f"cli {flags[0]}", r.returncode == code and text.startswith(starts) and not os.path.exists(data)
                  and not os.path.exists(state),
                  f"exit {r.returncode} in {dt:.2f} s; {stream} starts {text[:40]!r}; data folder made: {os.path.exists(data)}; "
                  f"state file (a window) made: {os.path.exists(state)}")

        # 2. Crash recovery.
        song = os.path.join(out, "my song.cartwave")
        shutil.copy(os.path.join(repo, "docs", "songs", "v10", SONG), song)
        original = open(song, "rb").read()
        app = basics.App(a.app, out, name="crash", project=song)
        try:
            app.start()
            s = app.settle()
            rec = os.path.join(app.data, "recovery.cartwave")
            lock = os.path.join(app.data, "session.lock")
            n0 = s["project"]["tracks"]
            check("opened the song", s["project"]["path"] == song and not s["project"]["dirty"], f"{n0} tracks, path {s['project']['path']!r}")
            # Real keys: two new tracks (Ctrl+Shift+T), structural changes. The autosave interval is the default (2 min):
            # only the structural change makes the recovery file appear within seconds.
            for _ in range(2):
                app.x.key("ctrl+shift+t", 0.3)
            s = app.wait(lambda s: s["project"]["tracks"] == n0 + 2 and s["project"]["dirty"], 3)
            check("edits made with real keys", s is not None, f"tracks {n0} -> {app.state()['project']['tracks']}")
            t0 = time.time()
            while time.time() - t0 < 10 and not (os.path.exists(rec) and open(os.path.join(app.data, "recovery.txt")).read().startswith("unsaved")):
                time.sleep(0.1)
            time.sleep(0.5)
            s = app.settle()
            before = (s["project"]["tracks"], s["project"]["clips"], s["arrangement"]["clips"], s["transport"]["bpm"])
            check("autosaved at once after the structural change", os.path.exists(rec), f"recovery file after {time.time() - t0:.1f} s")
            snap = os.path.join(out, "recovery-before-kill.cartwave")
            shutil.copy(rec, snap)
            # Kill: only the process this script started, with SIGKILL (no chance to clean up).
            pid = app.p.pid
            app.p.kill()  # its own child, by handle; never by name
            app.p.wait()
            procs.forget(app.p.pid)
            check("killed the app it started", app.p.returncode == -9, f"pid {pid}, exit {app.p.returncode}")
            check("the session marker survived the kill", os.path.exists(lock))
            app.err.close()

            # Start again as a person does: same data folder, no file named.
            app.project = None
            app.start(keep_data=True)
            s = app.wait(lambda s: s["recovery"], 5) or app.state()
            check("the restore offer shows in plain words", s.get("recovery") == CRASH, repr(s.get("recovery")))
            s = app.settle()
            xin.shot(os.path.join(out, "restore-offer.png"))
            check("it is a dialog: Restore the white default, Don't Restore beside it", dialog_of(s) == DIALOG
                  and "restore-key" in s["regions"] and "dont-restore-key" in s["regions"], f"{dialog_of(s)}")
            check("the status line doesn't say Saved while it is open", "Saved" not in s.get("status_line", "Saved"),
                  repr(s.get("status_line")))
            # Enter presses the default button (a real key).
            app.x.key("Return", 0.3)
            s = app.wait(lambda s: not s["recovery"] and s["project"]["tracks"] == before[0], 3) or app.settle()
            after = (s["project"]["tracks"], s["project"]["clips"], s["arrangement"]["clips"], s["transport"]["bpm"])
            check("restored song equals the song before the kill", after == before, f"before {before[:2]} bpm {before[3]}; after {after[:2]} bpm {after[3]}")
            check("restored song is unsaved, with its own file name", s["project"]["dirty"] and s["project"]["path"] == song,
                  f"dirty {s['project']['dirty']}, path {s['project']['path']!r}, title {s['window']['title']!r}")
            check("status line says so", "Restored" in s["status"], repr(s["status"]))
            app.x.key("ctrl+s", 0.5)
            s = app.wait(lambda s: not s["project"]["dirty"], 3) or app.settle()
            check("Ctrl+S saved to the song's own file", not s["project"]["dirty"], f"title {s['window']['title']!r}")
            shutil.copy(song, os.path.join(out, "my song.saved.cartwave"))
            check("saved file is byte-identical to the recovery file taken before the kill", same(song, snap),
                  f"{os.path.getsize(song)} vs {os.path.getsize(snap)} bytes")
            check("saved file differs from the song as first opened (the edits are in it)", open(song, "rb").read() != original)
            # The recovery file follows the saved state: the note says "saved" (a crash now would offer nothing).
            time.sleep(0.5)
            note = open(os.path.join(app.data, "recovery.txt")).read().splitlines()
            check("after the save the note says saved", note[:1] == ["saved"], repr(note))

            # Clean quit from the menu: the recovery file, its note and the marker go.
            pick(app, "File", "Exit")
            t0 = time.time()
            while time.time() - t0 < 5 and app.p.poll() is None:
                time.sleep(0.1)
            check("File > Exit quit the app", app.p.poll() is not None, f"exit {app.p.poll()}")
            left = sorted(f for f in os.listdir(app.data) if f.startswith(("recovery", "session")))
            check("a clean quit leaves no recovery file and no marker", left == [], repr(left))
            app.err.close()
            app.p = None
            app.start(keep_data=True)
            time.sleep(1.0)
            s = app.settle()
            check("the next start offers nothing", not s["recovery"] and "restore-key" not in s["regions"], repr(s["recovery"]))
        except Exception as e:  # a check that can't run is a FAIL; the next section still runs
            check("restore: the section ran to its end", False, repr(e))
        finally:
            app.stop()

        def crash_after_edit(app, name):
            """Open the song, add a track with real keys, wait for the recovery copy, kill the app (its own handle)."""
            shutil.copy(os.path.join(repo, "docs", "songs", "v10", SONG), song)
            app.project = song
            app.start()
            s = app.settle()
            n0 = s["project"]["tracks"]
            app.x.key("ctrl+shift+t", 0.3)
            note = os.path.join(app.data, "recovery.txt")
            t0 = time.time()
            while time.time() - t0 < 10 and not (os.path.exists(note) and open(note).read().startswith("unsaved")):
                time.sleep(0.1)
            time.sleep(0.5)
            s = app.settle()
            snap = os.path.join(out, f"{name}-recovery-before-kill.cartwave")
            shutil.copy(os.path.join(app.data, "recovery.cartwave"), snap)
            app.p.kill()  # its own child, by handle; never by name
            app.p.wait()
            procs.forget(app.p.pid)
            check(f"{name}: edited with real keys and killed the app it started", s["project"]["tracks"] == n0 + 1
                  and app.p.returncode == -9, f"tracks {n0} -> {s['project']['tracks']}, exit {app.p.returncode}")
            app.err.close()
            app.project = None
            return n0, s["project"]["tracks"], snap

        # 3. Don't Restore.
        app = basics.App(a.app, out, name="decline")
        try:
            n0, n1, snap = crash_after_edit(app, "dont-restore")
            app.start(keep_data=True)
            s = app.wait(lambda s: s["recovery"], 5) or app.state()
            check("dont-restore: the dialog shows", dialog_of(s) == DIALOG, f"{dialog_of(s)}")
            r = s["regions"].get("dont-restore-key")
            if r:
                app.x.glide(r[0] + r[2] // 2, r[1] + r[3] // 2, steps=6)
                app.x.click(r[0] + r[2] // 2, r[1] + r[3] // 2)
            s = app.wait(lambda s: not s["recovery"], 3) or app.settle()
            s = app.settle()
            check("dont-restore: a real click on Don't Restore closes the dialog", r is not None and not s["recovery"]
                  and not s.get("dialog"), f"region {r}, dialog {s.get('dialog')}")
            check("dont-restore: the song isn't restored", s["project"]["tracks"] != n1 and s["project"]["path"] == "",
                  f"tracks {s['project']['tracks']} (the edited song had {n1}), path {s['project']['path']!r}")
            # The copy of the crashed work is gone from recovery.cartwave. The new session's own autosave may already
            # have written its (clean, empty) song there; its note then says "saved", so nothing is offered for it.
            rec = os.path.join(app.data, "recovery.cartwave")
            note = os.path.join(app.data, "recovery.txt")
            gone = not os.path.exists(rec) or not same(rec, snap)
            noted = open(note).read().splitlines()[:1] if os.path.exists(note) else []
            check("dont-restore: the recovery copy is gone after the choice (nothing left to offer)",
                  gone and noted in ([], ["saved"]),
                  f"recovery.cartwave holds the crashed work: {not gone}; note {noted}")
            check("dont-restore: the work is kept aside, the song's own file untouched",
                  same(os.path.join(app.data, "recovery-declined.cartwave"), snap)
                  and open(song, "rb").read() == original)
            check("dont-restore: the status line says so", "Not restored" in s["status_line"], repr(s["status_line"]))
            app.p.kill()  # its own child, by handle; never by name
            app.p.wait()
            procs.forget(app.p.pid)
            app.err.close()
            app.start(keep_data=True)
            time.sleep(1.0)
            s = app.settle()
            check("dont-restore: a crash after the choice offers nothing", not s["recovery"] and not s.get("dialog"),
                  repr(s["recovery"]))
        except Exception as e:  # a check that can't run is a FAIL; the next section still runs
            check("dont-restore: the section ran to its end", False, repr(e))
        finally:
            app.stop()

        # 3b. Esc is Don't Restore (the owner, Run 17).
        app = basics.App(a.app, out, name="esc")
        try:
            n0, n1, snap = crash_after_edit(app, "esc")
            app.start(keep_data=True)
            s = app.wait(lambda s: s["recovery"], 5) or app.state()
            check("esc: the dialog shows", dialog_of(s) == DIALOG, f"{dialog_of(s)}")
            app.x.key("Escape", 0.3)
            s = app.wait(lambda s: not s["recovery"], 3) or app.settle()
            s = app.settle()
            check("esc: Esc closes the dialog", not s["recovery"] and not s.get("dialog"), f"dialog {s.get('dialog')}")
            check("esc: the song isn't restored", s["project"]["tracks"] != n1 and s["project"]["path"] == "",
                  f"tracks {s['project']['tracks']} (the edited song had {n1}), path {s['project']['path']!r}")
            check("esc: the work is kept aside as recovery-declined.cartwave",
                  same(os.path.join(app.data, "recovery-declined.cartwave"), snap))
            check("esc: the status line says so", "Not restored" in s["status_line"], repr(s["status_line"]))
        except Exception as e:  # a check that can't run is a FAIL; the next section still runs
            check("esc: the section ran to its end", False, repr(e))
        finally:
            app.stop()

        # 4. The dialog left open: a crash, then a quit, with it open.
        app = basics.App(a.app, out, name="open")
        try:
            n0, n1, snap = crash_after_edit(app, "left-open")
            app.start(keep_data=True)
            s = app.wait(lambda s: s["recovery"], 5) or app.state()
            check("left-open: the dialog shows", dialog_of(s) == DIALOG and s["recovery"] == CRASH, f"{dialog_of(s)}")
            app.x.click(8, s["window"]["h"] - 60)  # the dimmed window, away from the dialog
            time.sleep(2.5)
            s = app.settle()
            check("left-open: a click on the dimmed window answers nothing", dialog_of(s) == DIALOG
                  and s["project"]["tracks"] != n1, f"{dialog_of(s)}, tracks {s['project']['tracks']}")
            app.p.kill()  # its own child, by handle; never by name
            app.p.wait()
            procs.forget(app.p.pid)
            app.err.close()
            rec = os.path.join(app.data, "recovery.cartwave")
            check("left-open: killed with the dialog open, the copy is untouched", os.path.exists(rec)
                  and same(rec, snap))
            app.start(keep_data=True)
            s = app.wait(lambda s: s["recovery"], 5) or app.state()
            check("left-open: offered again after the crash", dialog_of(s) == DIALOG and s["recovery"] == CRASH,
                  repr(s["recovery"]))
            close_window(app.x)
            t0 = time.time()
            while time.time() - t0 < 5 and app.p.poll() is None:
                time.sleep(0.1)
            code = app.p.poll()
            check("left-open: the window's close button quits with the dialog open", code == 0, f"exit {code}")
            if code is None:
                app.stop()
            else:
                procs.forget(app.p.pid)
                app.err.close()
                app.p = None
            left = sorted(f for f in os.listdir(app.data) if f.startswith(("recovery", "session")))
            check("left-open: the copy, its note and the marker are kept", left == ["recovery.cartwave", "recovery.txt", "session.lock"]
                  and same(rec, snap), repr(left))
            app.start(keep_data=True)
            s = app.wait(lambda s: s["recovery"], 5) or app.state()
            check("left-open: offered again after the quit", dialog_of(s) == DIALOG and s["recovery"] == CRASH,
                  repr(s["recovery"]))
            app.x.key("Return", 0.3)
            s = app.wait(lambda s: not s["recovery"] and s["project"]["tracks"] == n1, 3) or app.settle()
            check("left-open: then Restore brings the song back", s["project"]["tracks"] == n1 and s["project"]["dirty"]
                  and s["project"]["path"] == song, f"tracks {s['project']['tracks']} (want {n1}), path {s['project']['path']!r}")
        except Exception as e:  # a check that can't run is a FAIL; the next section still runs
            check("left-open: the section ran to its end", False, repr(e))
        finally:
            app.stop()
    except Exception as e:  # outside any section: still a FAIL line, and result.txt is still written
        check("the run reached its end", False, repr(e))
    finally:
        with open(os.path.join(out, "result.txt"), "w") as f:
            f.write("\n".join(lines) + "\n")
    fails = [x for x in lines if x.startswith("FAIL")]
    print(f"{len(lines) - len(fails)} passed, {len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
