#!/usr/bin/env python3
"""Check the public diff command by reconstructing both inputs from every range.

No office libraries required. Run python3 scripts/check-diff.py ./weave-office.
"""
import argparse
import csv
import json
from pathlib import Path
import random
import subprocess
import tempfile


FORMATS = [
    ("utf-8", b""), ("utf-8", b"\xef\xbb\xbf"),
    ("utf-16-le", b"\xff\xfe"), ("utf-16-be", b"\xfe\xff"),
]
WORDS = ["", "", "中文", "a", "a", "---", "👩🏽‍💻", "😀", "\t", "e\u0301", "é", "Σ", "hello"]
ENDINGS = ("\n", "\r", "\r\n")


def invoke(binary, a, b, *options):
    def snapshot(p):
        return p.read_bytes(), p.stat().st_mtime_ns

    before = [snapshot(p) for p in (a, b)]
    result = subprocess.run(
        [binary, "diff", a, b, "--json", "--limit=10000", *options],
        capture_output=True, check=True, timeout=30,
    )
    if before != [snapshot(p) for p in (a, b)]:
        raise ValueError("diff modified an input")
    data = json.loads(result.stdout)["data"]
    if data["truncated"] or data["total"] != data["count"] or data["count"] != len(data["changes"]):
        raise ValueError("inconsistent change counts")
    return data


def write_source(rng, root, name, words, *, keep_final=False):
    ending = rng.choice(ENDINGS)
    raw = "".join(w + (rng.choice(ENDINGS) if rng.getrandbits(1) else ending) for w in words)
    if not keep_final and rng.getrandbits(1):
        raw = raw.rstrip("\n\r")
    codec, bom = rng.choice(FORMATS)
    path = root / name
    path.write_bytes(bom + raw.encode(codec))
    return path, raw.replace("\r\n", "\n").replace("\r", "\n").splitlines(keepends=True)


def check_source(binary, rng, root, case):
    old = rng.choices(WORDS, k=rng.randrange(60))
    new = old.copy()
    for _ in range(rng.randrange(15)):
        at = rng.randrange(len(new) + 1)
        new[at:at + rng.randrange(7)] = rng.choices(WORDS, k=rng.randrange(7))
    if case % 64 == 0:
        # More than the bounded shortest edit trace permits, with a shared anchor.
        old, new = [a * 350 + ["anchor"] + a * 280 for a in (["文"], ["字"])]
    if case % 64 == 1:
        old = ["---"] * 100000
        new = old.copy()
        new[100], new[99900] = "X", "Y"
    a, left = write_source(rng, root, "草稿.md", old, keep_final=case % 64 == 1)
    b, right = write_source(rng, root, "final.rs", new, keep_final=case % 64 == 1)
    data = invoke(binary, a, b)
    if data["equal"] != (left == right) or data["byteEqual"] != (a.read_bytes() == b.read_bytes()):
        raise ValueError("incorrect text or byte equality")
    if data["mode"] != "lines":
        raise ValueError("source mode expected")
    if case % 64 == 1 and data["count"] != 2:
        raise ValueError("two distant edits should have separate excerpts")
    x = y = 0
    for edit in data["changes"]:
        i, j = edit["beforeLine"] - 1, edit["afterLine"] - 1
        m, n = edit["beforeLines"], edit["afterLines"]
        if not (x <= i <= i + m <= len(left) and y <= j <= j + n <= len(right)):
            raise ValueError("out of range or overlapping changes")
        if not m + n or left[x:i] != right[y:j]:
            raise ValueError("missing or empty change")
        x, y = i + m, j + n
        op = "add" if not m else "remove" if not n else "change"
        if edit["op"] != op or (edit["before"], edit["after"]) != (
            "".join(left[i:x]), "".join(right[j:y]),
        ):
            raise ValueError("replacement does not agree with the originals")
    if left[x:] != right[y:]:
        raise ValueError("the final unchanged lines differ")
    return data["count"]


def check_csv(binary, rng, root):
    def write(name, rows):
        path = root / name
        with path.open("w", encoding="utf-8", newline="") as f:
            csv.writer(f).writerows(rows)
        return path, {
            f"/sheet[1]/{chr(65 + col)}{r}": value
            for r, row in enumerate(rows, 1) for col, value in enumerate(row) if value
        }

    values = ["", "", "00120", "✅", "A,B", 'two "words"', "第一行\n第二行", "=1+1", "ß"]
    a, old = write("原稿.csv", [rng.choices(values, k=5) for _ in range(9)])
    b, new = write("修改.csv", [rng.choices(values, k=5) for _ in range(10)])
    reply = invoke(binary, a, b, "--csv-as-text")
    expected = {
        path: (old.get(path), new.get(path)) for path in old | new
        if old.get(path) != new.get(path)
    }
    actual = {c["path"]: (c["before"], c["after"]) for c in reply["changes"]}
    if list(actual) != list(expected):
        raise ValueError("expected changes in original order, then additions in new sheet order")
    if actual != expected or len(expected) != reply["total"] or reply["equal"] != (old == new):
        raise ValueError(f"unmatched CSV cells: {actual.items() ^ expected.items()}")
    return len(actual)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--seed", type=int, default=204214)
    parser.add_argument("--cases", type=int, default=128)
    args = parser.parse_args()
    if args.cases < 1:
        parser.error("pass a positive case count")
    binary = args.binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        changes = fields = 0
        for i in range(args.cases):
            rng = random.Random(args.seed + i)
            try:
                changes += check_source(binary, rng, root, i)
                fields += check_csv(binary, rng, root)
            except Exception as e:
                raise RuntimeError(f"seed={args.seed}, case={i}") from e
    print(f"Verified {args.cases} source pairs ({changes} ranges) and "
          f"{args.cases} CSV pairs ({fields} cells). Input bytes and times preserved.")


if __name__ == "__main__":
    main()
