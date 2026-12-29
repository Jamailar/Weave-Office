#!/usr/bin/env python3
"""Check same-format edits against original bytes and Python's CSV parser."""
import argparse
import codecs
import csv
import io
import itertools
import json
from pathlib import Path
import random
import subprocess
import tempfile


ENCODINGS = [
    ("utf-8", b""), ("utf-8", codecs.BOM_UTF8),
    ("utf-16-le", codecs.BOM_UTF16_LE), ("utf-16-be", codecs.BOM_UTF16_BE),
]
VALUES = [
    "", "00123", '"quotes"', "1.2500", "蓝色🚀", "01234567890123456789",
    "30/04/2026", "false", "+1.0e+2", "x|x", "e\nq", "u\r\nv", "a\rb",
    " ", "去，来", "=SUM(1,2)", 'literal"', "0", "👩‍💻", "abc,xyz",
    "a;b", "a\tb", "\ufeffliteral",
]


def quote_needed(value):
    return value.startswith("\ufeff") or any(c in value for c in ',;\t"\r\n')


def field(value, quoted):
    if quoted or quote_needed(value):
        return '"' + value.replace('"', '""') + '"'
    return value


def check(binary, folder, rng, case):
    delimiter = rng.choice([",", ";", "\t"])
    source = folder / ("records.tsv" if delimiter == "\t" else "records.csv")
    encoding, bom = rng.choice(ENCODINGS)
    height, width = rng.randint(2, 15), rng.randint(2, 10)
    endings = [rng.choice(["\r\n", "\n", "\r"]) for _ in range(height)]
    if rng.choice([True, False]):
        endings[-1] = ""
    rows = [[rng.choice(VALUES) for _ in range(width)] for _ in range(height)]
    quotes = [[rng.choice([True, False]) for _ in row] for row in rows]

    def serialize():
        text = "".join(
            delimiter.join(field(value, quotes[i][j]) for j, value in enumerate(row)) + endings[i]
            for i, row in enumerate(rows)
        )
        return bom + text.encode(encoding)

    before = serialize()
    source.write_bytes(before)
    steps = []
    positions = list(itertools.product(range(height), range(width)))
    rng.shuffle(positions)
    for i, j in positions[:rng.randint(1, 10)]:
        new = f"新{case}_" + rng.choice(VALUES)
        address = f"/sheet[1]/{chr(65 + j)}{i + 1}"
        steps.append({"set": address, "props": {"text": new}})
        quotes[i][j] |= quote_needed(rows[i][j])
        rows[i][j] = new
    dest = folder / "output" / source.name if case % 2 else source
    args = [binary, "batch", source, "--json"]
    if case % 3:
        args.append("--csv-as-text")
    if dest != source:
        args.extend(["--out", dest])
    result = subprocess.run(args, input=json.dumps(steps, ensure_ascii=False).encode(),
                            capture_output=True, timeout=30)
    if result.returncode or not json.loads(result.stdout)["ok"]:
        raise RuntimeError((case, result.returncode, result.stdout[:500], result.stderr[:200]))
    if dest != source and source.read_bytes() != before:
        raise RuntimeError(f"case {case}: --out modified its input")
    actual, expected = dest.read_bytes(), serialize()
    if actual != expected:
        raise RuntimeError(f"case {case}: bytes differ for {encoding}, delimiter {delimiter!r}")
    text = io.StringIO(actual[len(bom):].decode(encoding), newline="")
    if list(csv.reader(text, delimiter=delimiter, strict=True)) != rows:
        raise RuntimeError(f"case {case}: Python CSV reader returned different fields")
    return len(steps), height * width


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--samples", type=int, default=100)
    parser.add_argument("--seed", type=int, default=41686)
    args = parser.parse_args()
    if args.samples < 1:
        parser.error("--samples must be positive")
    binary = args.binary.resolve(strict=True)
    rng = random.Random(args.seed)
    with tempfile.TemporaryDirectory(prefix="weave-csv-") as temp:
        folder = Path(temp)
        (folder / "output").mkdir()
        edits = fields = 0
        for case in range(args.samples):
            changed, count = check(binary, folder, rng, case)
            edits += changed
            fields += count
    print(f"Verified {args.samples} files, {edits} edits and {fields} fields with seed {args.seed}")
