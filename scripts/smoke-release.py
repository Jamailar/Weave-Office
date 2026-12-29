#!/usr/bin/env python3
"""Exercise the installed binary, its JSON pipes, and the actual files it writes.

Run with python scripts/smoke-release.py PATH_TO_WEAVE_OFFICE.
No source tree, fonts from the build, display, or third-party packages needed.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import xml.etree.ElementTree as ET
import zipfile


def check(binary, folder):
    # Close the read end before launch so this also covers a one-line response.
    if os.name == "posix":
        for args, status in [(("--version",), 1), (("help", "agent"), 1),
                             (("info", "--json"), 2)]:
            read_end, write_end = os.pipe()
            os.close(read_end)
            with os.fdopen(write_end, "wb") as broken:
                result = subprocess.run(
                    [str(binary), *args], cwd=folder, stdout=broken,
                    stderr=subprocess.PIPE, timeout=60,
                )
            if result.returncode != status or b"panicked" in result.stderr:
                raise RuntimeError((args, result.returncode, result.stderr[:500]))

    def run(*args, steps=None, expect=0):
        command = ["--json", *args] if "--" in args else [*args, "--json"]
        result = subprocess.run(
            [str(binary), *command],
            input=json.dumps(steps, ensure_ascii=False).encode("utf-8") if steps else b"",
            capture_output=True,
            timeout=90,
            cwd=folder,
        )
        if result.returncode != expect:
            raise RuntimeError((args, result.returncode, result.stdout[:500], result.stderr[:500]))
        reply = json.loads(result.stdout.decode("utf-8"))
        if reply["ok"] != (expect == 0):
            raise ValueError((args, reply))
        return reply["data" if expect == 0 else "error"]

    def find_one(name, query, path, field, *args):
        original = (folder / name).read_bytes()
        reply = run("find", name, query, "--limit=1", *args)
        if reply["count"] != 1 or reply["truncated"] or len(reply["matches"]) != 1:
            raise ValueError(("Expected one match", name, query, reply))
        hit = reply["matches"][0]
        raw = hit["preview"].encode("utf-8")
        selected = raw[hit["previewStartByte"]:hit["previewEndByte"]].decode("utf-8")
        if ((hit["path"], hit["field"]) != (path, field)
                or query.lower() != selected.lower() or original != (folder / name).read_bytes()):
            raise ValueError(("Search returned an incorrect location or changed the file", name, hit))
        return hit

    book = folder / "预算 2026.xlsx"
    run("create", book.name)
    run("set", book.name, "/Sheet1/A1", "values:=[[1,2,3],[4,5,6],[7,8,9]]")
    run("batch", book.name, steps=[
        {"set": "/sheet[1]/B2:A1", "props": {"values": [[11, 12], [21, 22]]}},
        {"get": "/Sheet1/A1:B2"},
    ])
    expected = [[11, 12, 3], [21, 22, 6], [7, 8, 9]]
    actual = run("get", book.name, "/Sheet1/A1:C3")["values"]
    if actual != expected:
        raise ValueError(f"Cell values on reopen: {actual}")
    with zipfile.ZipFile(book) as archive:
        sheet = ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        cells = {c.attrib["r"]: float(c.findtext("{*}v")) for c in sheet.iterfind(".//{*}c")}
        for row, values in enumerate(expected, 1):
            for col, value in zip("ABC", values):
                if cells[f"{col}{row}"] != value:
                    raise ValueError(f"Incorrect XLSX data in {col}{row}")

    ids = ["6222000000001234567", "=1+1", "'keep", 3.25, True]
    run("set", book.name, "/Sheet1/A4", "text=000123")
    run("batch", book.name, steps=[
        {"set": "/Sheet1/F4:B4", "props": {"values": [ids], "literal": True}},
    ])
    if run("get", book.name, "/Sheet1/A4:F4")["values"] != [["000123", *ids]]:
        raise ValueError("Literal XLSX data changed on reopen")
    with zipfile.ZipFile(book) as archive:
        sheet = ET.fromstring(archive.read("xl/worksheets/sheet1.xml"))
        for ref in ["A4", "B4", "C4", "D4"]:
            cell = sheet.find(f".//{{*}}c[@r='{ref}']")
            if (cell is None or cell.get("t") not in {"s", "inlineStr"}
                    or cell.find("{*}f") is not None):
                raise ValueError(f"Expected literal text in {ref}")

    before = book.read_bytes()
    run("set", book.name, "/Sheet1/A1", "value=1", "--dry-run")
    run("set", book.name, "/Sheet1/B1", "value=1", "--password", "--dry-run", expect=2)
    run("batch", book.name, steps=[
        {"remove": "/Sheet1/A1"},
        {"set": "/Sheet1/A1:B1", "props": {"values": [[1, 2, 3]]}},
    ], expect=1)
    run("batch", book.name, steps=[{"remove": "/Sheet1/A1", "if": False}], expect=1)
    switched = run("batch", book.name, steps=[
        {"command": "file.new"},
        {"set": "/sheet[1]/A1", "props": {"text": "wrong workbook"}},
    ], expect=1)
    if switched["details"]["results"][0]["error"]["code"] != "invalid_params":
        raise ValueError("A document switch in a batch was not caught at the failing step")
    if book.read_bytes() != before:
        raise ValueError("A failed edit or dry run changed the workbook")

    orders = folder / "orders.csv"
    records = '\ufeffid;amount;note;\r\n0007;4.00;"old";\r\n0009;2.10;"two\nlines";\r\n'
    orders.write_bytes(records.encode())
    run("set", orders.name, "/sheet[1]/C2", 'text=new;"item"')
    if orders.read_bytes() != records.replace("old", 'new;""item""').encode():
        raise ValueError("CSV editing changed other fields or the original format")
    run("export", orders.name, "orders.xlsx", "--csv-as-text")
    if run("get", "orders.xlsx", "/sheet[1]/A2:B2")["values"] != [["0007", "4.00"]]:
        raise ValueError("CSV text import converted the ID or amount")
    run("export", "orders.xlsx", "normalized.CSV")
    expected_csv = 'id,amount,note\r\n0007,4.00,"new;""item"""\r\n0009,2.10,"two\nlines"\r\n'
    if (folder / "normalized.CSV").read_bytes() != expected_csv.encode():
        raise ValueError("CSV export changed quoting, multiline fields or typed values")

    literal = "--订单=2026.csv"
    original = "001,王\r\n".encode()
    (folder / literal).write_bytes(original)
    if run("get", "--csv-as-text", "--", literal, "/sheet[1]/A1")["input"] != "001":
        raise ValueError("An option-like file name did not open literally")
    run("set", "--dry-run", "--", literal, "/sheet[1]/B1", "text=draft")
    run("set", "--", literal, "/sheet[1]/B1", "text=draft", "--dry-run", expect=2)
    run("set", "--", literal, "/sheet[1]/B1", "text=draft", "--out=copy.csv", expect=2)
    run("set", "--out=--copy.csv", "--", literal, "/sheet[1]/B1", "text=张")
    if ((folder / literal).read_bytes() != original or (folder / "copy.csv").exists()
            or (folder / "--copy.csv").read_bytes() != "001,张\r\n".encode()):
        raise ValueError("Literal paths or misplaced options changed the wrong CSV")

    sparse = "Sparse.xlsx"
    run("create", sparse)
    run("batch", sparse, steps=[
        {"set": "/Sheet1/A1", "props": {"value": 9}},
        {"set": "/Sheet1/C1", "props": {"value": "=A1+2"}},
        {"set": "/Sheet1/B3", "props": {"value": True}},
        {"set": "/Sheet1/XFD1048576", "props": {"value": "最后"}},
    ])
    data = run("view", sparse, "cells")
    cells = data["sheets"][0]["cells"]
    if (data["count"] != 4
            or [(c["cell"], c["value"]) for c in cells]
            != [("A1", 9), ("C1", 11), ("B3", True), ("XFD1048576", "最后")]
            or cells[1]["formula"] != "=A1+2" or cells[2]["value"] is not True):
        raise ValueError(f"Unexpected sparse sheet result: {data}")
    refused = run("export", sparse, "too-wide.tsv", expect=1)
    if refused["code"] != "range_too_large" or (folder / "too-wide.tsv").exists():
        raise ValueError("Oversized TSV export created a file or reported the wrong error")
    find_one(sparse, "最后", "/sheet[1]/XFD1048576", "text")
    find_one(sparse, "=A1+2", "/sheet[1]/C1", "formula", "--formulas")
    run("set", sparse, "/Sheet1/C1", "value==A1+3", "--out", "Revised.xlsx")
    changes = run("diff", sparse, "Revised.xlsx", "--formulas")
    if changes["changes"] != [{
        "path": "/sheet[1]/C1", "field": "formula", "op": "change",
        "before": "=A1+2", "after": "=A1+3",
    }]:
        raise ValueError(("Unexpected formula changes", changes))

    note = folder / "用户笔记.txt"
    note.write_bytes("开头\r\n保留🐦\r\n".encode("utf-8"))
    run("set", note.name, "/body/p[1]", "text=已编辑")
    saved = "已编辑\r\n保留🐦\r\n".encode("utf-8")
    if note.read_bytes() != saved:
        raise ValueError("The UTF-8 edit changed the line endings or the unselected text")
    hit = find_one(note.name, "🐦", "/", "source", "--source")
    if (hit["line"], hit["column"], hit["startByte"]) != (2, 3, len("已编辑\r\n保留".encode())):
        raise ValueError(("Incorrect Unicode offset", hit))
    other = folder / "副本.md"
    other.write_bytes(b"\xfe\xff" + "已编辑\n保留🐦\n".encode("utf-16-be"))
    changes = run("diff", note.name, other.name)
    if not changes["equal"] or changes["byteEqual"] or note.read_bytes() != saved:
        raise ValueError(("Normalized and binary equality must be separate", changes))
    base = folder / "初稿.md"
    base.write_bytes("开头\n保留🐦\n".encode())
    other.write_bytes(b"\xfe\xff" + "开头\n补充🐦\n".encode("utf-16-be"))
    merged = folder / "合并.md"
    inputs = [base.name, note.name, other.name]
    reply = run("merge", *inputs, "--out", merged.name, "--limit=1")
    expected = "已编辑\r\n补充🐦\r\n".encode()
    if (not reply["written"] or not reply["truncated"] or reply["total"] != 2
            or merged.read_bytes() != expected or note.read_bytes() != saved):
        raise ValueError(("Merge truncated a change or lost a line ending", reply))
    if run("merge", *inputs, "--out", merged.name, expect=1)["code"] != "exists":
        raise ValueError("Merge failed to protect an existing copy")
    other.write_bytes("冲突\n保留🐦\n".encode())
    conflict = run("merge", *inputs, "--out", "conflict.md", expect=1)
    if (conflict["code"] != "merge_conflict" or conflict["details"]["conflicts"] != 1
            or (folder / "conflict.md").exists() or merged.read_bytes() != expected):
        raise ValueError(("Merge wrote an unresolved conflict", conflict))
    marker = run("set", note.name, "/body/p[1]", "text=\ufeffABC", expect=1)
    if marker["code"] != "encoding" or note.read_bytes() != saved:
        raise ValueError("Saving a character that would become a BOM changed the original file")

    marked = "one\r\ntwo\ufffc三\r\n".encode("utf-8")
    note.write_bytes(marked)
    error = run("set", note.name, "/body/p[1]", "text=edited", expect=1)
    if error["code"] != "encoding" or note.read_bytes() != marked:
        raise ValueError("Editing the first paragraph dropped an object marker from another line")

    note.write_bytes(b"\xff\xfe" + "开头\n保留\n".encode("utf-16-le"))
    run("set", note.name, "/body/p[1]", "text=已编辑")
    if note.read_bytes() != b"\xff\xfe" + "已编辑\n保留\n".encode("utf-16-le"):
        raise ValueError("The edit changed the encoding, line endings or trailing newline")

    note.write_bytes(b"\xfe\xff" + "甲\r\nB\nC\rD\r\n".encode("utf-16-be"))
    run("remove", note.name, "/body/p[2]")
    if note.read_bytes() != b"\xfe\xff" + "甲\r\nC\rD\r\n".encode("utf-16-be"):
        raise ValueError("Deleting a line changed the suffix or the UTF-16 byte order")

    # A second application may be publishing the file. POSIX locks are
    # advisory. Windows can reject the read itself before the staged save.
    busy = folder / "busy.txt"
    busy.write_bytes(b"old")
    with busy.open("r+b") as writer:
        if os.name == "nt":
            import msvcrt
            msvcrt.locking(writer.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(writer, fcntl.LOCK_EX | fcntl.LOCK_NB)
        error = run("set", busy.name, "/body/p[1]", "text=new", expect=1)
        if error["code"] != "file_busy":
            raise ValueError(f"Unexpected writer conflict: {error}")
    if busy.read_bytes() != b"old" or list(folder.glob(".weave-*")):
        raise ValueError("Saving over a busy file changed it or leaked staging files")
    run("set", busy.name, "/body/p[1]", "text=new")
    if busy.read_bytes() != b"new":
        raise ValueError("Saving did not recover after releasing the file lock")

    if os.name == "posix":
        other = folder / "draft-\ufffd.txt"
        other.write_bytes(b"unrelated")
        run("set", b"draft-\xff.txt", "/body/p[1]", "text=update", expect=2)
        if other.read_bytes() != b"unrelated":
            raise ValueError("A non-Unicode argument redirected the write")

    doc = "Example.docx"
    run("create", doc)
    run("batch", doc, steps=[
        {"add": "/body", "type": "heading", "props": {"text": "Chapter"}},
        {"add": "/body", "type": "paragraph", "props": {"text": "示例正文"}},
        {"remove": "/body/p[1]"},
    ])
    body = run("get", doc, "/body/p[1]")
    if (body["style"], body["text"]) != ("Normal", "示例正文"):
        raise ValueError("Deleting a heading damaged the next paragraph")
    cell = "/body/table[1]/row[2]/cell[3]"
    run("batch", doc, steps=[
        {"add": "/body", "type": "table", "props": {"rows": 2, "cols": 3}},
        {"set": cell, "props": {"text": "00123\r\n入库", "bold": True, "align": "center"}},
        {"set": cell + "/p[2]", "props": {"text": "发货"}},
    ])
    if run("get", doc, cell)["text"] != "00123\n发货":
        raise ValueError("Reading the saved table cell gave different text")
    with zipfile.ZipFile(folder / doc) as archive:
        root = ET.fromstring(archive.read("word/document.xml"))
        rows = root.findall("./{*}body/{*}tbl/{*}tr")
        target = rows[1].findall("{*}tc")[2]
        paragraphs = target.findall("{*}p")
        text = ["".join(t.text or "" for t in p.iterfind(".//{*}t")) for p in paragraphs]
        if text != ["00123", "发货"] or any(p.find("./{*}pPr/{*}jc") is None for p in paragraphs):
            raise ValueError("The DOCX does not contain both aligned paragraphs in the requested cell")
    saved_doc = (folder / doc).read_bytes()
    find_one(doc, "发货", cell + "/p[2]", "text")
    run("set", doc, cell, "text=ambiguous", expect=1)
    if (folder / doc).read_bytes() != saved_doc:
        raise ValueError("An ambiguous edit changed a multi-paragraph cell")
    run("create", "Slides.pptx")
    run("run", "Slides.pptx", "slide.new", "layout=titleAndContent",
        "title=Report", "body=Annual report")
    matches = run("find", "Slides.pptx", "report", "--limit=1", "--whole-word")
    if matches["count"] != 1 or not matches["truncated"]:
        raise ValueError(("Missing or truncated slide matches", matches))
    find_one("Slides.pptx", "Report", "/slide[2]/shape[1]", "text", "--match-case")
    with zipfile.ZipFile(folder / "Slides.pptx") as slides:
        ET.fromstring(slides.read("ppt/presentation.xml"))
    run("create", "Example.pdf")
    if not (folder / "Example.pdf").read_bytes().startswith(b"%PDF-"):
        raise ValueError("Invalid PDF")
    run("run", "Example.pdf", "page_add_text", "page=1", "text=Invoice", "at:=[72,72]")
    find_one("Example.pdf", "invoice", "/page[1]", "text")
    run("export", "Example.pdf", book.name, expect=1)
    if book.read_bytes() != before:
        raise ValueError("Failed export changed an existing workbook")
    print("Passed XLSX, DOCX, UTF-16, PPTX, PDF, search, diff, merge, JSON pipe, writer lock and rollback checks.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="weave-smoke-") as root:
        check(args.executable.resolve(strict=True), Path(root))
