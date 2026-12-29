#!/usr/bin/env python3
"""Check find --source in a built executable against a separate Unicode reference.

Only temporary files and Python's standard library are used. An error reports
the seed and case, so reducing --cases to the failing case reproduces it.
"""
import argparse
import itertools
import json
from pathlib import Path
import random
import subprocess
import tempfile


ENCODINGS = [
    ("utf-8", b"", "UTF-8"),
    ("utf-8", b"\xef\xbb\xbf", "UTF-8"),
    ("utf-16-le", b"\xff\xfe", "UTF-16 LE"),
    ("utf-16-be", b"\xfe\xff", "UTF-16 BE"),
]
TOKENS = ["a", "AB", "1", "_", "/", " ", "\n", "\r", "\r\n", "\t", "İ", "I",
          "i\u0307", "ǆ", "Σ", "ς", "K", "😃", "👩🏽‍💻", "工作", "订单", "中",
          "k", "==", "abc", "--json", "--", "a=b", "Atlas", "atlas", "Αβ"]


def reference(source, query, case, whole):
    """Map lowercase-string boundaries back to the original code points."""
    parts = [c if case else c.lower() for c in source]
    text = "".join(parts)
    needle = query if case else "".join(c.lower() for c in query)
    boundaries = {0: 0}
    for i, end in enumerate(itertools.accumulate(map(len, parts)), 1):
        boundaries[end] = i

    def word(i):
        return 0 <= i < len(source) and (source[i] == "_" or source[i].isalnum())

    cursor = 0
    while (at := text.find(needle, cursor)) >= 0:
        cursor = at + 1
        end = at + len(needle)
        if at not in boundaries or end not in boundaries:
            continue
        a, b = boundaries[at], boundaries[end]
        if whole and (word(a - 1) or word(b)):
            continue
        cursor = end
        prefix = source[:a].replace("\r\n", "\n").replace("\r", "\n")
        line = prefix.count("\n") + 1
        column = len(prefix.rsplit("\n", 1)[-1]) + 1
        yield line, column, len(source[:a].encode()), len(source[:b].encode())


def check(binary, root, number, rng):
    codec, bom, label = ENCODINGS[(number - 1) % len(ENCODINGS)]
    path = root / "项目 空格.rs"
    value = "".join(rng.choices(TOKENS, k=rng.randint(0, 320)))
    if number % 11 == 0:
        query = "订单👩🏽‍💻" * 40
        value += " " + query + " "
    elif number % 7 == 0 and value:
        start = rng.randrange(len(value))
        query = value[start:start + rng.randint(1, 8)]
    else:
        query = rng.choice(TOKENS)
    original = bom + value.encode(codec)
    path.write_bytes(original)
    modified = path.stat().st_mtime_ns
    limit = rng.choice([1, 2, 3, 10, 100])
    checked = 0
    for case, whole in itertools.product((False, True), repeat=2):
        args = [binary, "--json", "find", path.name, "--source", f"--limit={limit}"]
        if case:
            args.append("--match-case")
        if whole:
            args.append("--whole-word")
        args.extend(["--", query])
        p = subprocess.run(args, capture_output=True, cwd=root, timeout=30)
        if p.returncode:
            raise RuntimeError((args, p.returncode, p.stdout[:500], p.stderr[:500]))
        data = json.loads(p.stdout)["data"]
        expected = list(reference(value, query, case, whole))
        summary = (data["encoding"], data["bom"], data["kind"], data["count"],
                   data["limit"], data["truncated"])
        if summary != (label, bool(bom), "source", min(limit, len(expected)),
                       limit, len(expected) > limit):
            raise ValueError((args, summary, expected[:limit]))
        actual = []
        for hit in data["matches"]:
            start, end = hit["startByte"], hit["endByte"]
            actual.append((hit["line"], hit["column"], start, end))
            sample = hit["preview"].encode()
            part = sample[hit["previewStartByte"]:hit["previewEndByte"]].decode()
            selected = value.encode()[start:end].decode()
            visible = selected if len(selected) <= 80 else selected[:80] + "…"
            if (part != visible or (hit["path"], hit["field"]) != ("/", "source")
                    or len(hit["preview"]) > 139):
                raise ValueError((args, visible, hit))
            checked += 1
        if actual != expected[:limit]:
            raise ValueError((args, expected[:limit], actual, value))
        if path.read_bytes() != original or path.stat().st_mtime_ns != modified:
            raise ValueError(f"Input changed on search {args!r}")
    return checked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--seed", type=int, default=2065127)
    parser.add_argument("--cases", type=int, default=128)
    args = parser.parse_args()
    if args.cases < 1:
        parser.error("--cases must be positive")
    binary = args.executable.resolve(strict=True)
    rng = random.Random(args.seed)
    matches = 0
    with tempfile.TemporaryDirectory() as folder:
        for case in range(1, args.cases + 1):
            try:
                matches += check(binary, Path(folder), case, rng)
            except Exception as error:
                raise RuntimeError(f"seed={args.seed}, case={case}") from error
    print(f"Checked {4 * args.cases} queries and {matches} ranges with seed {args.seed}.")


if __name__ == "__main__":
    main()
