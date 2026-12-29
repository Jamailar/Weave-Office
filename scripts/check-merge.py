#!/usr/bin/env python3
"""Verify three-way merges with independently generated, separated source edits.

Run python3 scripts/check-merge.py ./weave-office --cases 1000.
No display, third-party packages or pre-existing user documents are used.
"""
import argparse
import json
from pathlib import Path
import random
import subprocess
import tempfile


ENCODINGS = [
    ("utf-8", b""), ("utf-8", b"\xef\xbb\xbf"),
    ("utf-16-le", b"\xff\xfe"), ("utf-16-be", b"\xfe\xff"),
]
ENDINGS = ("\r\n", "\n", "\r")
SAMPLES = ("中文", "नमस्ते", "👩🏽‍💻", "a\tb", "العربية", "e\u0301", "Süß", "😀", "🙌")


def encode(lines, fmt):
    codec, bom = fmt
    return bom + "".join(text + end for text, end in lines).encode(codec)


def make_case(rng, number):
    """Use unique anchors so a minimal edit cannot realign a change to another block."""
    sources = [[], [], []]
    expected = []
    changes = []
    defaults = [rng.choice(ENDINGS) for _ in sources]
    formats = [rng.choice(ENCODINGS) for _ in sources]
    local_end = defaults[1]
    for lines, end in zip(sources, defaults):
        lines.append(("标题", end))
    expected.append(("标题", local_end))
    conflicts = 0
    blocks = rng.randint(2, 17)
    for block in range(blocks):
        tag = f"{block:03d}"
        marker = f"{tag} -- {rng.choice(SAMPLES)}"
        for lines, end in zip(sources, defaults):
            lines.append((marker, end))
        expected.append((marker, local_end))

        def group(name, minimum):
            return [f"{tag}.{name}.{j} {rng.choice(SAMPLES)}"
                    for j in range(rng.randint(minimum, 4))]

        before = group("orig", 0)
        edit = group("A", 0 if before else 1)
        # Guarantee clean and conflicting cases, including conflicts after --limit 1.
        mode = rng.choice(["local", "identical", "other"])
        if number % 3 == 0 and block == blocks - 1:
            mode = "conflict"
        elif number % 7 == 0 and block > 0 and rng.getrandbits(1):
            mode = "conflict"
        if mode == "local":
            left, right = edit, before
        elif mode == "other":
            left, right = before, edit
        elif mode == "identical":
            left = right = edit
        else:
            left, right = edit, group("B", 1)
            conflicts += 1

        change = {"kind": mode}
        local_styles = []
        for side, lines, text, ending in zip(("base", "local", "other"), sources,
                                            (before, left, right), defaults):
            change[side] = {"line": len(lines) + 1, "lines": len(text),
                            "text": "".join(word + "\n" for word in text)}
            for i, word in enumerate(text):
                # At most one non-default ending per block keeps the majority
                # unambiguous while exercising deletion and replacement maps.
                end = rng.choice(ENDINGS) if i == 0 and rng.getrandbits(1) else ending
                lines.append((word, end))
                if side == "local":
                    local_styles.append(end)
        changes.append(change)
        result = right if mode == "other" else left
        for i, word in enumerate(result):
            expected.append((word, local_styles[i] if i < len(local_styles) else local_end))

    final_newline = rng.getrandbits(1)
    for lines, end in zip(sources, defaults):
        lines.append(("尾行", end if final_newline else ""))
    expected.append(("尾行", local_end if final_newline else ""))
    originals = [encode(lines, fmt) for lines, fmt in zip(sources, formats)]
    return originals, changes, conflicts, encode(expected, formats[1])


def check(binary, root, rng, number):
    sources, changes, conflicts, expected = make_case(rng, number)
    files = [root / name for name in ["原稿.md", "Local draft.txt", "Other.html"]]
    dest = root / "合并.txt"
    for path, content in zip(files, sources):
        path.write_bytes(content)
    times = [p.stat().st_mtime_ns for p in files]
    limit = 1 if number % 5 == 0 else 100
    preview = number % 11 == 1
    args = [binary, "merge", *files, "--json", f"--limit={limit}"]
    if not preview:
        args.extend(["--out", dest])
    result = subprocess.run(args, capture_output=True, timeout=30)
    reply = json.loads(result.stdout)
    failed = bool(conflicts and not preview)
    if result.returncode != int(failed) or reply["ok"] == failed:
        raise ValueError((result.returncode, result.stdout[:300], result.stderr[:300]))
    if failed:
        if reply["error"]["code"] != "merge_conflict":
            raise ValueError(reply["error"]["code"])
        data = reply["error"]["details"]
    else:
        data = reply["data"]
    if (data["changes"] != changes[:limit] or data["total"] != len(changes)
            or data["count"] != min(limit, len(changes))
            or data["truncated"] != (len(changes) > limit)
            or data["conflicts"] != conflicts or data["clean"] != (conflicts == 0)):
        raise ValueError("merge report disagrees with the generated source edits")
    published = not preview and not failed
    if data["written"] != published or dest.exists() != published:
        raise ValueError("inconsistent publication status")
    if published:
        if dest.read_bytes() != expected or data["outputBytes"] != len(expected):
            raise ValueError("output text, encoding or line breaks differ")
        dest.unlink()
    if set(root.iterdir()) != set(files):
        raise ValueError("unexpected output or staging remnants")
    if sources != [p.read_bytes() for p in files] or times != [p.stat().st_mtime_ns for p in files]:
        raise ValueError("input bytes or timestamps were modified")
    return len(changes), conflicts, int(published), int(failed), int(preview)


def check_limits(binary):
    """Keep the displayed report short even when thousands of changes must be applied."""
    def run(name, sources, expected=None, *, changes=None, error=None):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            files = [root / f"{side}.txt" for side in ("base", "local", "other")]
            dest = root / "result.txt"
            for path, content in zip(files, sources, strict=True):
                path.write_bytes(content)
            times = [path.stat().st_mtime_ns for path in files]
            result = subprocess.run([binary, "merge", *files, "--out", dest, "--limit=1", "--json"],
                                    capture_output=True, timeout=30)
            reply = json.loads(result.stdout)
            if result.returncode != int(error is not None) or reply["ok"] != (error is None):
                raise ValueError((name, result.returncode, result.stdout[:200], result.stderr[:200]))
            if error:
                if reply["error"]["code"] != error or dest.exists():
                    raise ValueError(f"{name}: expected {error} without an output file")
            else:
                data = reply["data"]
                if (not data["written"] or data["outputBytes"] != len(expected)
                        or dest.read_bytes() != expected):
                    raise ValueError(f"{name}: result differs from the independently edited text")
                dest.unlink()
            if changes is not None:
                data = reply["error"]["details"] if error else reply["data"]
                if (data["count"] != 1 or len(data["changes"]) != 1 or data["total"] != changes
                        or not data["truncated"] or data["conflicts"] != int(error is not None)):
                    raise ValueError(f"{name}: the display limit affected the change count")
            if (set(root.iterdir()) != set(files) or sources != [p.read_bytes() for p in files]
                    or times != [p.stat().st_mtime_ns for p in files]):
                raise ValueError(f"{name}: unexpected files, staged output or modified inputs")

    repeated = b"unchanged\n" * 99_999
    run("repeated lines", [repeated + b"unchanged\n", b"L\n" + repeated, repeated + b"R\n"],
        b"L\n" + b"unchanged\n" * 99_998 + b"R\n", changes=2)

    def rows(left, right):
        words = [left, "line", right, "line"]
        return "".join(f"{i:06} | {words[i % 4]}\n" for i in range(100_000)).encode()

    base, local, other = rows("line", "line"), rows("L", "line"), rows("line", "R")
    run("interleaved edits", [base, local, other], rows("L", "R"), changes=50_000)
    final_conflict = other.replace(b"099996 | line", b"099996 | alternate")
    run("conflict after limit", [base, local, final_conflict], error="merge_conflict", changes=50_000)
    run("line limit", [base, local, other + b"x\n"], error="too_large")

    full = b"x" * (4 * 1024**2 - 4) + b"\ny\nz"
    run("byte limit", [full, full[:-1] + b"Z", b"A" + full[1:]], b"A" + full[1:-1] + b"Z",
        changes=2)
    run("one byte over", [full, full, full + b"z"], error="too_large")
    run("decoded size", [b"X", b"Y", b"\xff\xfe" + b"\x00\x4e" * 1_500_000], error="too_large")
    print("Verified seven boundary cases including 50,000 changes with --limit=1.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--cases", type=int, default=128)
    parser.add_argument("--seed", type=int, default=401199)
    parser.add_argument("--limits", action="store_true",
                        help="Also check 4 MiB and 100,000 lines, including conflicts past --limit")
    args = parser.parse_args()
    if args.cases < 1:
        parser.error("pass a positive case count")
    binary = args.binary.resolve(strict=True)
    totals = [0] * 5
    with tempfile.TemporaryDirectory() as folder:
        for number in range(args.cases):
            try:
                counts = check(binary, Path(folder), random.Random(args.seed + number), number)
            except Exception as error:
                raise RuntimeError(f"seed={args.seed}, case={number}") from error
            totals = [a + b for a, b in zip(totals, counts)]
    changes, conflicts, published, blocked, previews = totals
    print(f"Verified {args.cases} triples with {changes} changes and {conflicts} conflicts. "
          f"{published} exact copies, {blocked} blocked writes, {previews} previews. "
          "Input bytes and times preserved.")
    if args.limits:
        check_limits(binary)


if __name__ == "__main__":
    main()
