#!/usr/bin/env python3
"""Pair two large_text_perf binaries, including process high-water marks."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys


# Independent checks on the document generation and frame width.
CASES = {
    "source": (24000, 1776000, 1080),
    "plain": (24000, 1752000, 1080),
    "orders": (24000, 2040000, 1080),
    "wrapped": (24000, 2040000, 475),
    "repeated": (24000, 1728000, 1080),
    "markdown": (12000, 852000, 1080),
}
MEASURES = (
    "load_ms", "first_ms", "second_ms", "idle_ms", "jump_ms", "type_ms",
    "settle_ms", "undo_ms", "edit_peak_kib", "select_ms", "copy_ms", "final_peak_kib",
)


def sample(path, case):
    run = subprocess.run([path, case], text=True, stdout=subprocess.PIPE, timeout=120, check=True)
    raw = json.loads(run.stdout)
    if raw.pop("case") != case or tuple(raw.pop(k) for k in ("lines", "bytes", "width")) != CASES[case]:
        raise ValueError(f"{path} used unexpected settings for {case}")
    if set(raw) != set(MEASURES):
        raise ValueError(f"{path} returned unexpected measurements")
    return [raw[key] for key in MEASURES]


def report(samples, cpu, rounds, binaries):
    if type(rounds) is not int or rounds < 1:
        raise ValueError("no sample pairs")
    if type(cpu) is not int or cpu < 0:
        raise ValueError("expected a CPU index")
    if len(binaries) != 2 or any(len(d) != 64 or len(bytes.fromhex(d)) != 32 for d in binaries):
        raise ValueError("expected two SHA-256 digests")
    if set(samples) != set(CASES):
        raise ValueError("different workload list")
    summary = {}
    for case, (before, after) in samples.items():
        if len(before) != rounds or len(after) != rounds:
            raise ValueError(f"missing {case} pairs")
        for row in before + after:
            if len(row) != len(MEASURES) or any(
                type(t) not in (int, float) or not math.isfinite(t) or t <= 0 for t in row
            ):
                raise ValueError(f"invalid {case} sample")
            editing, whole = row[MEASURES.index("edit_peak_kib")], row[MEASURES.index("final_peak_kib")]
            if type(editing) is not int or type(whole) is not int or whole < editing:
                raise ValueError(f"inconsistent {case} memory readings")
        summary[case] = {}
        for i, metric in enumerate(MEASURES):
            a, b = (statistics.median(row[i] for row in series) for series in (before, after))
            summary[case][metric] = dict(before=a, after=b, ratio=a / b)
    return dict(example="large_text_perf", cpu=cpu, warmup_pairs=1, rounds=rounds,
                order=["before", "after"], sha256=binaries, height=760,
                cases={k: dict(lines=v[0], bytes=v[1], width=v[2]) for k, v in CASES.items()},
                measures=list(MEASURES), summary=summary, samples=samples)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", nargs="*", type=Path)
    parser.add_argument("--cpu", type=int, help="logical CPU for both binaries")
    parser.add_argument("--rounds", type=int, default=8)
    parser.add_argument("--verify", type=Path, help="recompute results from a saved report")
    args = parser.parse_args()
    if args.verify:
        if args.binaries:
            parser.error("do not supply binaries in verification mode")
        try:
            saved = json.loads(args.verify.read_bytes())
            cpu = saved["cpu"] if args.cpu is None else args.cpu
            if saved != report(saved["samples"], cpu, args.rounds, saved["sha256"]):
                parser.error("inconsistent summary or settings")
        except (OSError, ValueError, KeyError, TypeError, OverflowError) as exc:
            parser.error(str(exc))
        print(f"Verified {args.rounds} pairs for each of {len(CASES)} large documents.")
        return
    if len(args.binaries) != 2 or args.rounds < 1:
        parser.error("supply two binaries and a positive round count")
    if not sys.platform.startswith("linux"):
        parser.error("these memory measurements require Linux /proc")
    cpu = min(os.sched_getaffinity(0)) if args.cpu is None else args.cpu
    if cpu not in os.sched_getaffinity(0):
        parser.error("CPU is outside the process affinity mask")
    os.sched_setaffinity(0, {cpu})
    paths = [binary.resolve(strict=True) for binary in args.binaries]
    digests = [hashlib.sha256(path.read_bytes()).hexdigest() for path in paths]
    samples = {case: [[], []] for case in CASES}
    for trial in range(args.rounds + 1):
        for case, series in samples.items():
            for i in ([0, 1] if trial % 2 else [1, 0]):
                row = sample(paths[i], case)
                if trial:
                    series[i].append(row)
        print(f"Completed round {trial}/{args.rounds}", file=sys.stderr, flush=True)
    if digests != [hashlib.sha256(path.read_bytes()).hexdigest() for path in paths]:
        parser.error("a binary changed during the run")
    print(json.dumps(report(samples, cpu, args.rounds, digests), indent=2))


if __name__ == "__main__":
    main()
