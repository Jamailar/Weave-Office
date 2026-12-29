#!/usr/bin/env python3
"""Compare two Weave Office versions on 122 read-only CLI requests.

Use a v0.1.6 or later baseline. Requires python-docx, openpyxl, python-pptx
and reportlab (also used by check-interop.py). All files are synthetic.
"""
import argparse
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile

from docx import Document
from openpyxl import Workbook
from pptx import Presentation
from reportlab.lib.pdfencrypt import StandardEncryption
from reportlab.pdfgen.canvas import Canvas


COMMON = ("info", "view outline", "view text", "view json")
TABLE = "/body/table[1]/row[2]"
DELIMITED = ("get /sheet[1]/A2:D2", "get /sheet[1]/A2:D2 --csv-as-text",
             "view cells", "view cells --csv-as-text")
EXTRA = {
    ".docx": ("get /body", "get /body/p[1]", "get /body/p[20]", "get /body/table[1]",
              f"get {TABLE}", f"get {TABLE}/cell[2]", "get /body/p[999]"),
    ".xlsx": ("get /sheet[1]/B2", "get /采购/B4", "get /采购/D10", "get /sheet[2]/BZ153",
              "get /sheet[2]/A1:B2", "view cells", "view cells /sheet[1]/A1:D10",
              "view cells /复核记录", "get /sheet[27]/A1"),
    ".pptx": ("get /slide[1]", "get /slide[1]/shape[1]", "get /slide[2]/shape[1]",
              "get /slide[3]/shape[2]", "get /slide[4]"),
    ".pdf": ("get /page[1]", "get /page[5]", "get /page[6]", "get /page[7]"),
    ".csv": DELIMITED,
    ".tsv": DELIMITED,
}
INVALID = {"get /body/p[999]", "get /sheet[27]/A1", "get /slide[4]", "get /page[7]"}
ORDER = ["0001", "1.250", "雪", "2026-12-25"]


def fixtures(folder):
    for name, amount in [("一月", 480), ("二月", 530)]:
        doc = Document()
        doc.add_heading("采购明细", level=1)
        for i in range(1, 22):
            doc.add_paragraph(f"条款 {i}  经通知后于规定时间内付款。")
        table = doc.add_table(rows=2, cols=2)
        for i, text in enumerate(["项目", "金额", "安装费", f"{amount} 元"]):
            table.cell(i // 2, i % 2).text = text
        doc.save(folder / f"{name}.docx")

        book = Workbook()
        sheet = book.active
        sheet.title = "采购"
        sheet.append(["项目", "金额"])
        sheet.append(["纸张", amount])
        sheet.append(["图册", 6])
        sheet["B4"] = "=SUM(B2:B3)"
        sheet["D7"] = "00100"
        sheet["D10"] = "=2+1" if name == "一月" else "=1+2"
        book.create_sheet("复核记录")["BZ153"] = f"={amount}+1"
        hidden = book.create_sheet("存档")
        hidden.sheet_state = "hidden"
        hidden["A1"] = "存档资料"
        book.save(folder / f"{name}.xlsx")

        deck = Presentation()
        for i in range(1, 4):
            slide = deck.slides.add_slide(deck.slide_layouts[1])
            slide.shapes.title.text = "Weave Office"
            slide.placeholders[1].text = f"Page {i}, {amount}"
            if i == 3:
                slide.notes_slide.notes_text_frame.text = "本月备注"
        deck.save(folder / f"{name}.pptx")

        pdf = Canvas(str(folder / f"{name}.pdf"), pagesize=(612, 792))
        for i in range(1, 7):
            pdf.drawString(55, 690, f"Monthly adjustments / {i}")
            if i == 5:
                pdf.drawString(51, 560, f"Amount {amount}")
            pdf.showPage()
        pdf.save()

    locked = Canvas(str(folder / "限制.pdf"), pagesize=(612, 792),
                    encrypt=StandardEncryption("", ownerPassword="fixture", canCopy=0, strength=128))
    locked.drawString(40, 610, "NO-COPY-CONTENT")
    locked.save()
    for ext, sep in [("csv", ","), ("tsv", "\t")]:
        for codec in ["utf-8-sig", "utf-16"]:
            with (folder / f"{codec}.{ext}").open("w", encoding=codec, newline="") as stream:
                writer = csv.writer(stream, delimiter=sep)
                writer.writerow(["编号", "金额", "备注", "日期"])
                writer.writerow(ORDER)
                writer.writerow(["000002", "+50", "line 1\r\nline 2", "TRUE"])


def stamp(path):
    return path.stat().st_mtime_ns, hashlib.sha256(path.read_bytes()).digest()


def read(binary, path, command):
    action, *options = command.split()
    child = subprocess.run([binary, action, path.name, *options, "--json"], cwd=path.parent,
                           env=dict(os.environ, PDFCRAFT_SYSTEM_FONTS="0"),
                           capture_output=True, timeout=60)
    result = json.loads(child.stdout)
    if child.returncode < 0 or result["ok"] is not (child.returncode == 0):
        raise ValueError(f"inconsistent CLI status for {path.name} {command}")
    if path.name == "限制.pdf" and b"NO-COPY-CONTENT" in child.stdout + child.stderr:
        raise ValueError("copy-protected text appeared in CLI output")
    return child.returncode, result


def verify_extension(path, command, data):
    if command.endswith(" --csv-as-text"):
        if command.startswith("get "):
            return data["values"] == [ORDER]
        cells = data["sheets"][0]["cells"]
        values = {c["cell"]: c["value"] for c in cells if c["formula"] is None}
        return (len(values) == 12 and [values[c + "2"] for c in "ABCD"] == ORDER
                and values["A3"] == "000002" and values["B3"] == "+50" and values["D3"] == "TRUE")
    if command.startswith(f"get {TABLE}"):
        amount = "480 元" if path.stem == "一月" else "530 元"
        if command.endswith("/cell[2]"):
            return data["text"] == amount and data["paragraphs"][0]["text"] == amount
        return [cell["text"] for cell in data["cells"]] == ["安装费", amount]
    return False


def same(a, b):
    # Preserve the distinction between JSON booleans, numbers and strings.
    return json.dumps(a, sort_keys=True, allow_nan=False) == json.dumps(b, sort_keys=True, allow_nan=False)


def comparison(path, command, before, after):
    old_status, old = before
    status, new = after
    denied = path.name == "限制.pdf" and command not in ("info", "view json")
    if denied or command in INVALID:
        if status and same(before, after):
            return "same error"
        raise ValueError("unexpected response for a restricted or missing field")
    if status:
        raise ValueError(f"candidate refused a valid query: {new['error']['code']}")
    if command.endswith(" --csv-as-text") or command.startswith(f"get {TABLE}"):
        if not verify_extension(path, command, new["data"]):
            raise ValueError("unexpected field values")
        if old_status:
            return "newly supported"
    if same(before, after):
        return "same result"
    if path.suffix == ".docx" and command == "info" and not old_status:
        for obj in [old, new]:
            elapsed = obj["data"].pop("layoutMs")
            if not math.isfinite(elapsed) or elapsed < 0:
                raise ValueError("invalid layout time")
        if same(old, new):
            return "layout time only"
    raise ValueError("read-only response changed")


def compare(binaries, folder):
    fixtures(folder)
    original = {p: stamp(p) for p in folder.iterdir()}
    totals = {}
    for path in sorted(original):
        for command in COMMON + EXTRA[path.suffix]:
            replies = []
            try:
                for binary in binaries:
                    replies.append(read(binary, path, command))
                    if stamp(path) != original[path]:
                        raise ValueError("input bytes or timestamps changed")
                outcome = comparison(path, command, *replies)
            except Exception as exc:
                raise RuntimeError(f"{path.name} {command}: {exc}") from exc
            totals[outcome] = totals.get(outcome, 0) + 1
    if {p: stamp(p) for p in folder.iterdir()} != original:
        raise ValueError("unexpected files or input changes")
    print(f"Compared {len(original)} documents and {sum(totals.values())} queries per version.")
    print(json.dumps(totals, sort_keys=True))
    print("Input bytes and modification times preserved.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        compare([args.baseline.resolve(strict=True), args.candidate.resolve(strict=True)], Path(temp))
