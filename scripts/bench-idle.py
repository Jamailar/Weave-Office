#!/usr/bin/env python3
"""Measure Weave Office process CPU time on an isolated Linux Xvfb display."""

import argparse
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tempfile
import time


CASES = ("home", "txt", "md", "html", "docx", "xlsx", "pptx", "pdf")
WARMUP, SECONDS = 3, 5


def profile(directory):
    home = Path(directory)
    env = dict(os.environ, HOME=directory, XDG_CONFIG_HOME=str(home / "config"),
               XDG_STATE_HOME=str(home / "state"), XDG_CACHE_HOME=str(home / "cache"),
               WEAVE_RECOVERY_DIR=str(home / "recovery"), LIBGL_ALWAYS_SOFTWARE="1",
               WINIT_UNIX_BACKEND="x11", LC_ALL="C.UTF-8")
    for variable in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(variable, None)
    return env


def mapped(title):
    env = dict(os.environ, LC_ALL="C.UTF-8")
    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], encoding="utf-8", env=env, timeout=5)
    match = re.search(r'(?m)^\s*(0x[0-9a-f]+) "' + re.escape(title) + '"', tree)
    if not match:
        return False
    info = subprocess.check_output(["xwininfo", "-id", match[1]], env=env, timeout=5)
    return int(match[1], 16) if b"Map State: IsViewable" in info else None


def focus_window(connection, window_id, pid):
    """Focus only the child we started, on the explicitly selected test display."""
    from Xlib import X, Xatom
    window = connection.create_resource_object("window", window_id)
    owner = window.get_full_property(connection.intern_atom("_NET_WM_PID"), Xatom.CARDINAL)
    if not owner or list(owner.value) != [pid]:
        raise RuntimeError("Cannot verify the owner of the test window")
    window.set_input_focus(X.RevertToParent, X.CurrentTime)
    connection.sync()
    return window


def ticks(process):
    if process.poll() is not None:
        raise RuntimeError(f"Exited during measurement with code {process.returncode}")
    # Fields 14 and 15. The parenthesized process name can itself contain spaces.
    fields = Path(f"/proc/{process.pid}/stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def measure(binary, path, connection, warmup):
    title = f"{path.name} — Weave Office" if path else "Weave Office"
    args = [binary, path] if path else [binary]
    if mapped(title):
        raise RuntimeError("Use a fresh display with xvfb-run -a")
    with tempfile.TemporaryDirectory() as directory:
        with subprocess.Popen(args, env=profile(directory), cwd=directory, stdout=sys.stderr) as process:
            try:
                deadline = time.monotonic() + 45
                while not (window_id := mapped(title)):
                    if process.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError(f"Window did not open: {title}")
                    time.sleep(0.1)
                if connection:
                    window = focus_window(connection, window_id, process.pid)
                time.sleep(warmup)
                if connection and connection.get_input_focus().focus != window:
                    raise RuntimeError(f"Window did not gain focus: {title}")
                start = time.monotonic_ns()
                cpu = ticks(process)
                time.sleep(SECONDS)
                delta = ticks(process) - cpu
                elapsed = time.monotonic_ns() - start
                if connection and connection.get_input_focus().focus != window:
                    raise RuntimeError(f"Window lost focus: {title}")
                if mapped(title) != window_id:
                    raise RuntimeError(f"Window did not stay visible: {title}")
                return [delta, elapsed]
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(10)
                    except subprocess.TimeoutExpired:
                        process.kill()


def report(samples, rounds, hz, focus, warmup):
    if not isinstance(samples, dict) or samples.keys() != set(CASES) or type(hz) is not int or hz <= 0:
        raise ValueError("Expected all window types and the system clock frequency")
    summary = {}
    for case, pair in samples.items():
        if not isinstance(pair, list) or len(pair) != 2 or any(
            not isinstance(batch, list) or len(batch) != rounds for batch in pair
        ):
            raise ValueError(f"Missing samples for {case}")
        for batch in pair:
            for cpu, ns in batch:
                if type(cpu) is not int or cpu < 0 or type(ns) is not int or ns < SECONDS * 10**9:
                    raise ValueError(f"Invalid CPU ticks or elapsed time for {case}")
        summary[case] = [round(statistics.median(cpu * 10**9 / (hz * ns) for cpu, ns in batch), 4)
                         for batch in pair]
    data = dict(clock_ticks_per_second=hz, warmup_seconds=warmup, sample_seconds=SECONDS,
                rounds=rounds, samples_ticks_ns=samples, median_cores=summary)
    if focus:
        data["focused"] = True
    return data


def benchmark(binaries, rounds, connection, warmup):
    samples = {case: [[], []] for case in CASES}
    with tempfile.TemporaryDirectory() as directory:
        for case in CASES:
            path = Path(directory) / f"sample.{case}" if case != "home" else None
            if case in ("txt", "md", "html"):
                path.write_bytes(b"<p>Hello</p>\n" if case == "html" else b"Hello\n")
            elif path:
                subprocess.run([binaries[0], "create", path, "--json"], check=True, timeout=60,
                               env=profile(directory), stdout=subprocess.DEVNULL)
            original = path.read_bytes() if path else None
            for trial in range(rounds):
                for index in ([1, 0] if trial % 2 else [0, 1]):
                    result = measure(binaries[index], path, connection, warmup)
                    if path and path.read_bytes() != original:
                        raise ValueError(f"Source changed for {case}")
                    samples[case][index].append(result)
                    print(case, trial + 1, index, result, file=sys.stderr, flush=True)
    return report(samples, rounds, os.sysconf("SC_CLK_TCK"), connection is not None, warmup)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", type=Path, nargs="*")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--focus", action="store_true",
                        help="Require keyboard focus during sampling (isolated Xvfb and python-xlib)")
    parser.add_argument("--warmup", type=int, default=WARMUP, help="Seconds to settle before sampling")
    parser.add_argument("--verify", type=Path)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("Use at least one round")
    if args.warmup < 0:
        parser.error("Warmup cannot be negative")
    if args.verify:
        if args.binaries:
            parser.error("--verify takes only the saved report")
        try:
            data = json.loads(args.verify.read_text(encoding="utf-8"))
            if data != report(data["samples_ticks_ns"], args.rounds, data["clock_ticks_per_second"],
                              args.focus, args.warmup):
                raise ValueError("Report does not match samples")
        except (KeyError, OSError, ValueError, TypeError, OverflowError) as error:
            parser.error(f"{args.verify}: {error}")
        print(f"Verified {len(CASES)} idle windows, {args.rounds} pairs each")
    else:
        if len(args.binaries) != 2 or sys.platform != "linux" or not os.environ.get("DISPLAY"):
            parser.error("Run with xvfb-run -a on Linux and supply two executable paths")
        binaries = [path.resolve(strict=True) for path in args.binaries]
        connection = None
        if args.focus:
            try:
                from Xlib.display import Display
            except ImportError:
                parser.error("--focus requires python-xlib")
            connection = Display()
        try:
            print(json.dumps(benchmark(binaries, args.rounds, connection, args.warmup), indent=2))
        finally:
            if connection:
                connection.close()


if __name__ == "__main__":
    main()
