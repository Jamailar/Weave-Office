#!/usr/bin/env python3
"""Measure a real window close with many clean files under a private Xvfb.

Requires python-xlib. Example:
    xvfb-run -a dbus-run-session -- python3 scripts/bench-tab-close.py old new

Open time ends when the final file appears in the window title. After a
500 ms pause only the process we launched receives WM_DELETE_WINDOW. Close
time includes event delivery, settings sync and normal process exit.
"""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time


def wait_for_files(connection, process, last):
    from Xlib import X, error

    pid = connection.intern_atom("_NET_WM_PID")
    name = connection.intern_atom("_NET_WM_NAME")
    until = time.monotonic() + 60
    while time.monotonic() < until and process.poll() is None:
        for window in connection.screen().root.query_tree().children:
            try:
                owner = window.get_full_property(pid, X.AnyPropertyType)
                if owner is None or list(owner.value) != [process.pid]:
                    continue
                title = window.get_full_property(name, X.AnyPropertyType)
                if title and title.value.decode("utf-8", "replace").startswith(last.name):
                    return window
            except error.BadWindow:
                pass
        time.sleep(0.005)
    raise RuntimeError(f"Did not see {last.name} in a window for {process.pid} (exit {process.poll()})")


def measure(connection, binary, folder, files):
    from Xlib import X, protocol

    with tempfile.TemporaryDirectory(dir=folder) as home:
        root = Path(home)
        env = dict(os.environ, HOME=home, XDG_SESSION_TYPE="x11", LIBGL_ALWAYS_SOFTWARE="1")
        env.pop("WAYLAND_DISPLAY", None)
        env.pop("WEAVE_RECOVERY_DIR", None)
        for key in ("CONFIG_HOME", "CACHE_HOME", "STATE_HOME", "DATA_HOME", "RUNTIME_DIR"):
            path = root / key.lower()
            path.mkdir(mode=0o700)
            env["XDG_" + key] = str(path)
        opened = time.perf_counter()
        with subprocess.Popen([binary, *files], cwd=home, env=env) as process:
            try:
                window = wait_for_files(connection, process, files[-1])
                opening = 1000 * (time.perf_counter() - opened)
                time.sleep(0.5)
                event = protocol.event.ClientMessage(
                    window=window,
                    client_type=connection.intern_atom("WM_PROTOCOLS"),
                    data=(32, [connection.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]),
                )
                start = time.perf_counter()
                window.send_event(event)
                connection.flush()
                # Popen.wait(timeout) can poll only every 50ms at the end.
                while process.poll() is None:
                    if time.perf_counter() - start > 120:
                        raise TimeoutError("Close did not finish in two minutes")
                    time.sleep(0.001)
                duration = 1000 * (time.perf_counter() - start)
                if process.returncode:
                    raise RuntimeError(f"{binary} exited with {process.returncode}")
            finally:
                if process.poll() is None:
                    process.kill()
        settings = root / "config_home/weave-office/settings.json"
        recent = json.loads(settings.read_bytes())["recent"]
        if recent != [str(path) for path in reversed(files[-16:])]:
            raise RuntimeError(f"Expected unmodified, normally closed tabs, got {recent}")
        return round(opening, 2), round(duration, 2)


def describe(binary, samples):
    version = subprocess.check_output([binary, "--version"], text=True, timeout=15).strip()
    digest = hashlib.sha256()
    with binary.open("rb") as stream:
        for data in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(data)
    opens, closes = zip(*samples)
    return dict(
        version=version, sha256=digest.hexdigest(),
        open_ms=opens, close_ms=closes,
        median_open_ms=round(statistics.median(opens), 3), median_close_ms=round(statistics.median(closes), 3),
    )


def verify(report):
    results = report["results"]
    if not (1 <= report["files"] <= 2000 and report["rounds"] > 0 and results):
        raise ValueError("Missing or invalid run parameters")
    for row in results:
        if len(bytes.fromhex(row["sha256"])) != 32 or not row["version"]:
            raise ValueError("Missing binary identity")
    for action in ("open", "close"):
        key = f"{action}_ms"
        for row in results:
            samples = row[key]
            if len(samples) != report["rounds"] or not all(math.isfinite(v) and v > 0 for v in samples):
                raise ValueError("Expected one positive timing for each round")
            median = round(statistics.median(samples), 3)
            if row["median_" + key] != median:
                raise ValueError("Median does not match samples")
            print(f"{row['version']} {action} median {median:.3f} ms", file=sys.stderr)
        if len(results) == 2:
            ratio = results[0]["median_" + key] / results[1]["median_" + key]
            print(f"{action} median ratio {ratio:.2f}x", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="*", type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument("--files", default=120, type=int)
    parser.add_argument("--rounds", default=5, type=int)
    parser.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if args.verify:
        if args.binaries:
            parser.error("Do not supply binaries with --verify")
        verify(json.loads(args.verify.read_bytes()))
        return
    if not args.binaries or len(set(args.binaries)) != len(args.binaries):
        parser.error("Provide distinct executable paths")
    if not 1 <= args.files <= 2000 or args.rounds <= 0:
        parser.error("Use 1 to 2000 files and at least one round")
    from Xlib import display

    order = args.binaries
    results = {binary: [] for binary in order}
    connection = display.Display()
    try:
        with tempfile.TemporaryDirectory(prefix="weave-close-") as directory:
            root = Path(directory).resolve()
            files = [root / f"文档 {i:04d}.txt" for i in range(args.files)]
            for path in files:
                path.write_text(f"Clean text • {path.name}\n", encoding="utf-8")
            for binary in order:
                measure(connection, binary, root, files)
            for trial in range(args.rounds):
                for binary in order:
                    value = measure(connection, binary, root, files)
                    results[binary].append(value)
                    print(f"{binary} round {trial + 1} open/close {value} ms", file=sys.stderr, flush=True)
                order = order[::-1]
            for path in files:
                if path.read_text(encoding="utf-8") != f"Clean text • {path.name}\n":
                    raise RuntimeError(f"{path} was modified")
        report = dict(
            files=args.files, rounds=args.rounds,
            results=[describe(binary, times) for binary, times in results.items()],
        )
        verify(report)
        print(json.dumps(report, indent=2))
    finally:
        connection.close()


if __name__ == "__main__":
    main()
