#!/usr/bin/env python3
"""Measure PDF text operations in real Linux CLI processes, with a known output.

Requires reportlab for the synthetic input. Run with the CPUs you want to test:
    taskset -c 0-3 python3 scripts/bench-pdf-text.py old new > result.json
    python3 scripts/bench-pdf-text.py --check result.json

Each child reports the peak resident set of exactly one CLI invocation. PDF
generation, verification, and the Python helper's startup are outside the timer.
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


MODES = ("text", "outline", "export")
PAGES = 512
ROWS = 44


def invoice(n):
    yield f"PURCHASES  /  BATCH  {n:05}"
    for j in range(ROWS):
        yield (
            f"2026-12-29    Item {n * 100 + j:06}     Parts    "
            f"{j + 1:03} x {25 + n}.00      {(j + 1) * (25 + n):07}.00"
        )


def fixture(path):
    from reportlab.pdfgen.canvas import Canvas

    canvas = Canvas(str(path), pageCompression=1, invariant=1, pagesize=(612, 792))
    for i in range(1, PAGES + 1):
        lines = invoice(i)
        canvas.setFont("Helvetica-Bold", 17)
        canvas.drawString(40, 760, next(lines))
        canvas.setFont("Courier", 10)
        for j, row in enumerate(lines):
            canvas.drawString(40, 720 - j * 15, row)
        canvas.showPage()
    canvas.save()


def expected(mode):
    if mode == "outline":
        lines = []
        for n in range(1, PAGES + 1):
            preview = " ".join(" ".join(invoice(n)).split())[:60]
            lines.append(f'/page[{n}] 612x792pt "{preview}…"')
        return ("\n".join(lines) + "\n").encode()
    body = "\n\f\n".join("\n".join(invoice(n)) for n in range(1, PAGES + 1))
    return (body + ("\n" if mode == "text" else "")).encode()


def sample(binary, mode, pdf):
    import resource

    with tempfile.TemporaryDirectory() as dest:
        target = Path(dest) / "export.txt"
        command = ("export", pdf, target) if mode == "export" else ("view", pdf, mode)
        start = time.perf_counter_ns()
        run = subprocess.run(
            [binary, *command], cwd=dest, capture_output=True, check=True, timeout=120,
            env=dict(os.environ, PDFCRAFT_SYSTEM_FONTS="0"),
        )
        ms = round((time.perf_counter_ns() - start) / 1e6, 3)
        rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        actual = target.read_bytes() if mode == "export" else run.stdout
        if actual != expected(mode):
            raise ValueError(f"{binary} returned incorrect {mode} bytes")
        return [ms, rss]


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def describe(path):
    return {
        "version": subprocess.check_output([path, "--version"], text=True, timeout=15).strip(),
        "sha256": sha(path), "samples": {mode: [] for mode in MODES},
    }


def measure(binaries, rounds):
    import reportlab

    if sys.platform != "linux":
        raise ValueError("the peak RSS units and affinity in this benchmark are Linux-specific")
    results = [describe(path) for path in binaries]
    with tempfile.TemporaryDirectory() as root:
        pdf = Path(root).resolve() / "purchases.pdf"
        fixture(pdf)
        before = sha(pdf)
        for mode in MODES:
            for i in range(-1, rounds):
                for index in ((1, 0) if i % 2 else (0, 1)):
                    record = json.loads(subprocess.check_output(
                        [sys.executable, __file__, "--sample", binaries[index], mode, pdf],
                        timeout=150,
                    ))
                    if i >= 0:
                        results[index]["samples"][mode].append(record)
        if sha(pdf) != before:
            raise ValueError("input PDF changed")
    return dict(
        pages=PAGES, rows=ROWS, rounds=rounds, cpus=sorted(os.sched_getaffinity(0)),
        reportlab=reportlab.Version, pdf_sha256=before,
        expected_sha256={mode: hashlib.sha256(expected(mode)).hexdigest() for mode in MODES},
        units=["wall_ms", "peak_rss_kiB"], results=results,
    )


def check(data):
    if data["pages"] != PAGES or data["rows"] != ROWS:
        raise ValueError("unexpected invoice dimensions")
    if data["expected_sha256"] != {k: hashlib.sha256(expected(k)).hexdigest() for k in MODES}:
        raise ValueError("wrong expected output digest")
    rounds = data["rounds"]
    if type(rounds) is not int or rounds < 1 or len(data["results"]) != 2:
        raise ValueError("missing sample pairs")
    if data["units"] != ["wall_ms", "peak_rss_kiB"] or not data["cpus"] or not data["reportlab"]:
        raise ValueError("missing measurements or environment")
    if len(bytes.fromhex(data["pdf_sha256"])) != 32:
        raise ValueError("missing input digest")
    for result in data["results"]:
        if len(bytes.fromhex(result["sha256"])) != 32 or not result["version"]:
            raise ValueError("missing executable identity")
        for mode in MODES:
            rows = result["samples"][mode]
            if len(rows) != rounds or any(
                len(pair) != 2 or any(type(v) not in (float, int) or not math.isfinite(v) or v <= 0
                                      for v in pair) for pair in rows
            ):
                raise ValueError(f"invalid {mode} samples")
            ms, kib = map(statistics.median, zip(*rows))
            print(f"{result['version']} {mode}  {ms:.2f} ms  {kib / 1024:.2f} MiB", file=sys.stderr)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--sample"]:
        print(json.dumps(sample(*sys.argv[2:])))
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("binaries", type=Path, nargs="*")
        parser.add_argument("--rounds", type=int, default=8)
        parser.add_argument("--check", type=Path)
        args = parser.parse_args()
        if args.check:
            check(json.loads(args.check.read_text(encoding="utf-8")))
        else:
            if len(args.binaries) != 2 or args.rounds < 1:
                parser.error("pass two executables and a positive number of rounds")
            values = measure([path.resolve(strict=True) for path in args.binaries], args.rounds)
            check(values)
            print(json.dumps(values, indent=2))
