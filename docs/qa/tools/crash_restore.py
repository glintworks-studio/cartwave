"""Crash recovery and the command line, proved like a person (BA22).

    factory display run --x11 -- python3 crash_restore.py --app <cartwave binary> --basics <factory cli/basics> --out <dir>

Runs only inside the private display (the factory's `basics` library refuses anything else). It starts Cartwave itself,
drives it with real input (XTEST), and stops or kills only the process it started.

1. The command line: `--help`, `--version` and an unknown flag print text and exit, with no window, no data folder and
   no state file.
2. Crash recovery: open a saved song, add tracks with real keys (structural changes, autosaved at once), kill the app,
   start it again, check the plain-words offer, click RESTORE, check the song (unsaved, its own file name), save with
   Ctrl+S, compare the saved file with the recovery file taken just before the kill (bytes) and the song with what was
   on screen before the kill (tracks, clips, tempo). Then quit cleanly from File > Exit: the recovery file and the session
   marker are gone and the next start offers nothing.

Writes <out>/result.txt (one line per check, PASS/FAIL), <out>/restore-offer.png and the app logs.
"""
import argparse
import filecmp
import os
import shutil
import subprocess
import sys
import time

CRASH = "Cartwave closed unexpectedly. Restore the song you were working on?"
SONG = "v7_studio_demo.cartwave"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--app", required=True)
    ap.add_argument("--basics", required=True, help="the factory's cli/basics folder (basics.py, xin.py)")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    sys.path.insert(0, a.basics)
    import basics  # noqa: E402
    import xin  # noqa: E402
    from screens.menus import pick  # noqa: E402

    out = os.path.abspath(a.out)
    shutil.rmtree(out, ignore_errors=True)
    os.makedirs(out)
    lines = []

    def check(name, ok, detail=""):
        lines.append(f"{'PASS' if ok else 'FAIL'}\t{name}\t{detail}")
        print(lines[-1], flush=True)
        return ok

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
            f.write(f"$ cartwave {' '.join(flags)}\nexit {r.returncode} in {dt:.2f} s\n--- stdout\n{r.stdout}--- stderr\n{r.stderr}")
        check(f"cli {flags[0]}", r.returncode == code and text.startswith(starts) and not os.path.exists(data)
              and not os.path.exists(state),
              f"exit {r.returncode} in {dt:.2f} s; {stream} starts {text[:40]!r}; data folder made: {os.path.exists(data)}; "
              f"state file (a window) made: {os.path.exists(state)}")

    # 2. Crash recovery.
    repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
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
        app.p.kill()
        app.p.wait()
        check("killed the app it started", app.p.returncode == -9, f"pid {pid}, exit {app.p.returncode}")
        check("the session marker survived the kill", os.path.exists(lock))
        app.err.close()

        # Start again as a person does: same data folder, no file named.
        app.project = None
        app.start(keep_data=True)
        s = app.wait(lambda s: s["recovery"], 5) or app.state()
        check("the restore offer shows in plain words", s.get("recovery") == CRASH, repr(s.get("recovery")))
        xin.shot(os.path.join(out, "restore-offer.png"))
        r = s["regions"].get("restore-key")
        check("the RESTORE key is on screen", r is not None, str(r))
        if r:
            app.x.glide(r[0] + r[2] // 2, r[1] + r[3] // 2, steps=6)
            app.x.click(r[0] + r[2] // 2, r[1] + r[3] // 2)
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
        check("saved file is byte-identical to the recovery file taken before the kill", filecmp.cmp(song, snap, shallow=False),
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
    finally:
        app.stop()
    with open(os.path.join(out, "result.txt"), "w") as f:
        f.write("\n".join(lines) + "\n")
    fails = [x for x in lines if x.startswith("FAIL")]
    print(f"{len(lines) - len(fails)} passed, {len(fails)} failed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
