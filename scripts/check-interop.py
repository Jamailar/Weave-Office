"""Check files written by the actual app using independent readers.

Install python-docx, openpyxl, python-pptx, pypdf and reportlab in a virtual
environment. Run python scripts/check-interop.py PATH_TO_WEAVE_OFFICE.
Install msoffcrypto-tool to include the protected workbook test.
Add --soffice PATH_TO_SOFFICE to render the edits with LibreOffice and
round-trip them via OpenDocument, using a private LibreOffice profile.
The release smoke test stays dependency-free. This suite uses synthetic data
in a temporary directory, including for old binaries that may overwrite files.
"""

import argparse
import csv
import io
import json
import os
import subprocess
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from zipfile import ZipFile

from docx import Document
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.shared import Pt
from openpyxl import Workbook, load_workbook
from openpyxl.comments import Comment
from openpyxl.styles import Font, PatternFill, Protection
from openpyxl.worksheet.datavalidation import DataValidation
from openpyxl.worksheet.table import Table
from pptx import Presentation
from pptx.util import Inches
from pypdf import PdfReader
from reportlab.lib.pdfencrypt import StandardEncryption
from reportlab.pdfgen import canvas


class Documents(unittest.TestCase):
    binary: Path
    soffice: Path | None = None

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)

    def cli(self, *args, stdin=b"", success=True):
        result = subprocess.run(
            [self.binary, "--json", *args],
            cwd=self.folder,
            check=False,
            input=stdin,
            capture_output=True,
            timeout=120,
            env=dict(os.environ, PDFCRAFT_SYSTEM_FONTS="0"),
        )
        self.assertEqual(
            result.returncode == 0,
            success,
            (args, result.returncode, result.stdout[:500], result.stderr[:500]),
        )
        reply = json.loads(result.stdout)
        self.assertIs(reply["ok"], success)
        return reply["data" if success else "error"]

    def edited_copy(self, source, verb, *args, steps=None):
        before = source.read_bytes(), source.stat().st_mtime_ns
        target = self.folder / ("副本 " + source.name)
        stdin = b"" if steps is None else json.dumps(steps).encode()
        self.cli(verb, source, *args, "--out", target, stdin=stdin)
        self.assertEqual((source.read_bytes(), source.stat().st_mtime_ns), before)
        if source.suffix != ".pdf":
            with ZipFile(target) as package:
                self.assertIsNone(package.testzip())
        return target

    def office_round_trip(self, source):
        """Exercise an independent rendering engine and import/export filters."""
        before = source.read_bytes(), source.stat().st_mtime_ns
        profile = (self.folder / "profile").as_uri()

        def convert(path, extension):
            # Separate destinations prevent overwriting the input or accepting stale output.
            destination = self.folder / extension
            destination.mkdir()
            result = subprocess.run(
                [
                    self.soffice,
                    "-env:UserInstallation=" + profile,
                    "--headless", "--nologo", "--nodefault", "--norestore",
                    "--convert-to", extension, "--outdir", destination, path,
                ],
                cwd=self.folder,
                capture_output=True,
                timeout=120,
            )
            output = destination / path.with_suffix("." + extension).name
            # A filter failure can still give exit code zero.
            self.assertTrue(
                result.returncode == 0 and output.is_file() and output.stat().st_size > 0,
                (output, result.returncode, result.stdout[-500:], result.stderr[-500:]),
            )
            return output

        pdf = PdfReader(convert(source, "pdf"))
        pages = [" ".join(p.extract_text().split()) for p in pdf.pages]
        self.assertTrue(any(pages))
        intermediate = {".docx": "odt", ".xlsx": "ods", ".pptx": "odp"}[source.suffix]
        restored = convert(convert(source, intermediate), source.suffix[1:])
        with ZipFile(restored) as package:
            self.assertIsNone(package.testzip())
        self.cli("view", restored, "text")
        self.assertEqual((source.read_bytes(), source.stat().st_mtime_ns), before)
        return restored, pages

    def test_word_delete_heading(self):
        path = self.folder / "报告 中文.docx"
        doc = Document()
        doc.add_heading("Remove this", 2)
        para = doc.add_paragraph()
        para.alignment = WD_ALIGN_PARAGRAPH.RIGHT
        para.paragraph_format.space_after = Pt(17)
        para.add_run("保留段落").bold = True
        para.add_run(" Important").italic = True
        doc.add_table(2, 2).cell(1, 1).text = "表格"
        doc.add_heading("第三节", 1)
        doc.add_paragraph("正文二")
        doc.sections[0].footer.paragraphs[0].text = "保留页脚"
        doc.save(path)
        result = self.edited_copy(path, "remove", "/body/p[1]")
        read = Document(result)
        self.assertEqual([p.text for p in read.paragraphs], ["保留段落 Important", "第三节", "正文二"])
        first = read.paragraphs[0]
        self.assertEqual(first.style.name, "Normal")
        self.assertEqual(first.alignment, WD_ALIGN_PARAGRAPH.RIGHT)
        self.assertEqual(first.paragraph_format.space_after, Pt(17))
        left, right = [r for r in first.runs if r.text]
        self.assertTrue(left.bold and right.italic)
        self.assertEqual(read.tables[0].cell(1, 1).text, "表格")
        self.assertEqual(read.sections[0].footer.paragraphs[0].text, "保留页脚")
        self.assertEqual(read.paragraphs[1].style.name, "Heading 1")
        if self.soffice:
            restored, pages = self.office_round_trip(result)
            self.assertIn("Important", " ".join(pages))
            self.assertNotIn("Remove this", " ".join(pages))
            doc = Document(restored)
            self.assertEqual([p.text for p in doc.paragraphs], [p.text for p in read.paragraphs])
            self.assertEqual(doc.tables[0].cell(1, 1).text, "表格")

    def test_word_table_paths(self):
        path = self.folder / "发货单.docx"
        doc = Document()
        doc.add_heading("发货单", 1)
        table = doc.add_table(4, 4)
        table.style = "Table Grid"
        for i in range(4):
            for j in range(4):
                table.cell(i, j).text = f"R{i + 1}C{j + 1}"
        table.cell(0, 0).merge(table.cell(0, 1)).text = "水平合并"
        table.cell(1, 0).merge(table.cell(2, 0)).text = "纵向合并"
        table.cell(1, 1).add_paragraph("第二段")
        table.cell(3, 3).add_table(1, 1).cell(0, 0).text = "保留内部表格"
        doc.add_paragraph("正文结尾")
        doc.save(path)
        root = "/body/table[1]"
        row = self.cli("get", path, root + "/row[1]")
        self.assertEqual(row["cells"][1]["gridColumn"], 3)
        original = path.read_bytes()
        for text, suffix in [("R1C3", "/row[1]/cell[2]/p[1]"),
                             ("第二段", "/row[2]/cell[2]/p[2]"),
                             ("纵向合并", "/row[2]/cell[1]/p[1]")]:
            hits = self.cli("find", path, text)["matches"]
            self.assertEqual([h["path"] for h in hits], [root + suffix])
            self.assertEqual(self.cli("get", path, hits[0]["path"])["text"], text)
        self.assertEqual(self.cli("find", path, "保留内部表格")["count"], 0)
        self.assertEqual(path.read_bytes(), original)
        for cell in ["/row[2]/cell[2]", "/row[3]/cell[1]/p[1]", "/row[4]/cell[4]"]:
            self.cli("set", path, root + cell, "text=ambiguous", success=False)
        self.assertEqual(path.read_bytes(), original)
        result = self.edited_copy(path, "batch", steps=[
            {"set": row["cells"][1]["path"], "props": {"text": "订单号 000001"}},
            {"set": root + "/row[2]/cell[1]", "props": {"text": "负责人"}},
            {"set": root + "/row[2]/cell[2]/p[2]", "props": {
                "text": "部署🚀\r\n复核报告\n结果", "bold": True, "color": "1643CE", "align": "center",
            }},
            {"set": root + "/row[4]/cell[4]/p[1]", "props": {"text": "首段"}},
        ])
        read = Document(result)
        self.assertEqual([p.text for p in read.paragraphs], ["发货单", "正文结尾"])
        self.assertEqual(read.paragraphs[0].style.name, "Heading 1")
        table = read.tables[0]
        self.assertEqual((len(table.rows), len(table.columns)), (4, 4))
        for i in [0, 1]:
            self.assertEqual(table.cell(0, i).text, "水平合并")
            self.assertEqual(table.cell(i + 1, 0).text, "负责人")
        self.assertEqual(table.cell(0, 2).text, "订单号 000001")
        self.assertEqual(table.cell(1, 1).text, "R2C2\n部署🚀\n复核报告\n结果")
        self.assertEqual(table.cell(3, 3).tables[0].cell(0, 0).text, "保留内部表格")
        self.assertEqual(table.cell(3, 3).paragraphs[0].text, "首段")
        for para in table.cell(1, 1).paragraphs[1:]:
            self.assertEqual(para.alignment, WD_ALIGN_PARAGRAPH.CENTER)
            for run in para.runs:
                if run.text:
                    self.assertTrue(run.bold)
                    self.assertEqual(str(run.font.color.rgb), "1643CE")

    def test_workbook_formula_and_formatting(self):
        path = self.folder / "财务 中文.xlsx"
        book = Workbook()
        sheet = book.active
        sheet.title = "预算 2026"
        sheet.append(["类别", "预算", "执行", "差额"])
        sheet.append(["A", 1, 4, "=B2-C2"])
        sheet.append(["B", 2, 7, "=B3-C3"])
        sheet.merge_cells("B6:D6")
        sheet["B6"] = "不变"
        sheet["A10"] = datetime(2025, 3, 17)
        sheet["A10"].number_format = "yyyy-mm-dd"
        sheet.freeze_panes = "B2"
        sheet["A2"].comment = Comment("备注内容", "Team")
        sheet["B2"].number_format = "#,##0.00"
        sheet["B2"].font = Font(bold=True)
        sheet["C2"].fill = PatternFill("solid", fgColor="FF00DD11")
        sheet["F11"].hyperlink = "https://example.org/document?id=2"
        validation = DataValidation(type="whole", operator="between", formula1=0, formula2=99999)
        sheet.add_data_validation(validation)
        validation.add("B2:C3")
        sheet.add_table(Table(displayName="Budget_2026", ref="A1:D3"))
        book.create_sheet("留档")["A1"] = "隐藏"
        book["留档"].sheet_state = "hidden"
        book.save(path)
        result = self.edited_copy(
            path,
            "batch",
            steps=[
                {"set": "/sheet[1]/C3:B2", "props": {"values": [[760, 688], [825, 701]]}},
                {"get": "/sheet[1]/B2:D3"},
            ],
        )
        saved = load_workbook(result)
        s = saved.worksheets[0]
        values = load_workbook(result, data_only=True).worksheets[0]
        self.assertEqual(
            [[c.value for c in row] for row in s["B2:D3"]], [[760, 688, "=B2-C2"], [825, 701, "=B3-C3"]]
        )
        self.assertEqual([values["D2"].value, values["D3"].value], [72, 124])
        self.assertIn("B6:D6", s.merged_cells)
        self.assertEqual(s["B6"].value, "不变")
        self.assertEqual(s["A10"].value, datetime(2025, 3, 17))
        self.assertEqual(saved["留档"].sheet_state, "hidden")
        self.assertEqual(saved["留档"]["A1"].value, "隐藏")
        self.assertTrue(s["B2"].font.bold)
        self.assertEqual(s["B2"].number_format, "#,##0.00")
        self.assertEqual(s["C2"].fill.fgColor.rgb, "FF00DD11")
        self.assertEqual(s["F11"].hyperlink.target, "https://example.org/document?id=2")
        self.assertIn("备注内容", s["A2"].comment.text)
        self.assertEqual(s.freeze_panes, "B2")
        self.assertEqual(len(s.data_validations.dataValidation), 1)
        self.assertEqual(s.tables["Budget_2026"].ref, "A1:D3")
        if self.soffice:
            restored, pages = self.office_round_trip(result)
            sheet = load_workbook(restored, data_only=True).worksheets[0]
            self.assertEqual(
                [[c.value for c in row] for row in sheet["B2:D3"]],
                [[760, 688, 72], [825, 701, 124]],
            )
            self.assertEqual(load_workbook(restored).worksheets[0]["D3"].value, "=B3-C3")
            for value in ("72", "124"):
                self.assertIn(value, " ".join(pages))

    def test_slide_local_shape_id(self):
        path = self.folder / "发布 说明.pptx"
        doc = Presentation()
        first = doc.slides.add_slide(doc.slide_layouts[0])
        first.shapes.title.text = "Before"
        first.placeholders[1].text = "Subtitle 子标题"
        first.notes_slide.notes_text_frame.text = "自己的备注"
        second = doc.slides.add_slide(doc.slide_layouts[6])
        box = second.shapes.add_textbox(Inches(1), Inches(1), Inches(4), Inches(0.5))
        box.text_frame.text = "第二页"
        self.assertEqual(box.shape_id, first.shapes.title.shape_id)
        doc.save(path)
        address = "/slide[2]/shape[1]"
        self.assertEqual(self.cli("find", path, "第二页")["matches"][0]["path"], address)
        notes = self.cli("find", path, "自己的备注")["matches"]
        self.assertEqual([(h["path"], h["field"]) for h in notes], [("/slide[1]", "notes")])
        detail = self.cli("get", path, address)["detail"]
        self.assertEqual(detail["text"]["paragraphs"][0]["runs"][0]["text"], "第二页")
        result = self.edited_copy(path, "set", address, "text=After 修改")
        read = Presentation(result)
        self.assertEqual(
            [[shape.text for shape in s.shapes if shape.has_text_frame] for s in read.slides],
            [["Before", "Subtitle 子标题"], ["After 修改"]],
        )
        self.assertIn("自己的备注", read.slides[0].notes_slide.notes_text_frame.text)
        if self.soffice:
            restored, pages = self.office_round_trip(result)
            self.assertEqual(len(pages), 2)
            self.assertIn("Before", pages[0])
            self.assertIn("After", pages[1])
            slides = Presentation(restored).slides
            self.assertEqual(len(slides), 2)
            for slide, expected in zip(slides, ("Before", "After 修改")):
                self.assertIn(expected, [s.text for s in slide.shapes if s.has_text_frame])

    def test_slide_tables_and_groups_keep_their_parent_paths(self):
        path = self.folder / "分组与表格.pptx"
        doc = Presentation()
        slide = doc.slides.add_slide(doc.slide_layouts[6])
        group = slide.shapes.add_group_shape()
        for n in range(2):
            shape = group.shapes.add_textbox(Inches(1), Inches(1 + n), Inches(3), Inches(1))
            shape.text_frame.text = f"Group Atlas {n}"
        table = slide.shapes.add_table(2, 3, Inches(1), Inches(4), Inches(6), Inches(2)).table
        table.cell(1, 2).text = "订单 Atlas"
        doc.save(path)
        before = path.read_bytes()
        result = self.cli("find", path, "Atlas", "--limit=3")
        self.assertFalse(result["truncated"])
        self.assertEqual([(m["path"], m["field"]) for m in result["matches"]], [
            ("/slide[1]/shape[1]", "children[1].text"),
            ("/slide[1]/shape[1]", "children[2].text"),
            ("/slide[1]/shape[2]", "table.cells[2][3]"),
        ])
        self.assertEqual(path.read_bytes(), before)

    def test_diff_omits_hidden_sheets_and_protected_formula_text(self):
        files = []
        for name, secret in (("old", "RZ-0815"), ("new", "ZX-2016")):
            path = self.folder / f"{name}.xlsx"
            book = Workbook()
            sheet = book.active
            sheet["A1"] = f'=LEN("{secret}")'
            sheet["A1"].protection = Protection(locked=True, hidden=True)
            sheet["B1"] = f"={len(files) + 1}+2"
            sheet.protection.sheet = True
            archive = book.create_sheet("Archive")
            archive.sheet_state = "hidden"
            archive["A1"] = secret
            archive["B2"] = f'=LEN("{secret}")'
            book.save(path)
            files.append(path)
        before = [(p.read_bytes(), p.stat().st_mtime_ns) for p in files]
        reply = self.cli("diff", *files, "--formulas")
        self.assertEqual(reply["changes"], [{
            "path": "/sheet[1]/B1", "field": "formula", "op": "change",
            "before": "=1+2", "after": "=2+2",
        }])
        for result in [reply, self.cli("diff", *files)]:
            for secret in ("RZ-0815", "ZX-2016", "/sheet[2]"):
                self.assertNotIn(secret, json.dumps(result))
        self.assertEqual(before, [(p.read_bytes(), p.stat().st_mtime_ns) for p in files])

    def test_pdf_search_respects_copy_permission(self):
        path = self.folder / "复制权限.pdf"
        for allow in [False, True]:
            with self.subTest(copy=allow):
                permissions = StandardEncryption(
                    userPassword="reader", ownerPassword="test fixture only",
                    canCopy=int(allow), strength=128,
                )
                pdf = canvas.Canvas(str(path), pagesize=(612, 792), encrypt=permissions)
                pdf.drawString(45, 640, "Private reference RZ-0815")
                pdf.save()
                before = path.read_bytes()
                reply = self.cli("find", path, "private", "--password", "reader", success=allow)
                if allow:
                    self.assertEqual(reply["count"], 1)
                    self.assertIn("RZ-0815", reply["matches"][0]["preview"])
                else:
                    self.assertEqual(reply["code"], "permission_denied")
                    self.assertNotIn("RZ-0815", json.dumps(reply))
                diff = self.cli("diff", path, path, "--password", "reader", success=allow)
                if allow:
                    self.assertTrue(diff["equal"])
                else:
                    self.assertEqual(diff["code"], "permission_denied")
                self.assertNotIn("RZ-0815", json.dumps(diff))
                for mode in ("text", "outline"):
                    page = self.cli("view", path, mode, "--password", "reader", success=allow)
                    self.assertEqual("RZ-0815" in json.dumps(page), allow)
                output = self.folder / f"提取-{allow}.txt"
                reply = self.cli("export", path, output, "--password", "reader", success=allow)
                self.assertEqual(output.exists(), allow)
                if allow:
                    self.assertIn(b"RZ-0815", output.read_bytes())
                else:
                    self.assertNotIn("RZ-0815", json.dumps(reply))
                self.assertEqual(path.read_bytes(), before)

    def test_pdf_text_keeps_blank_pages_and_original_order(self):
        path = self.folder / "批次明细.pdf"
        doc = canvas.Canvas(str(path), pagesize=(612, 792))
        pages = []
        for i in range(1, 52):
            blank = i in (1, 10, 11, 51)
            message = "" if blank else f"Invoice {i:04d} / ZX-{i * 37}"
            if not blank:
                doc.drawString(45, 640, message)
            pages.append(message)
            doc.showPage()
        doc.save()
        before = path.read_bytes(), path.stat().st_mtime_ns
        expected = "\n\f\n".join(pages)
        self.assertEqual(self.cli("view", path, "text"), expected)
        self.assertEqual(
            self.cli("view", path, "outline"),
            [f'/page[{i}] 612x792pt "{line}"' for i, line in enumerate(pages, 1)],
        )
        dest = self.folder / "批次明细.txt"
        self.cli("export", path, dest)
        self.assertEqual(dest.read_bytes(), expected.encode())
        self.assertEqual(before, (path.read_bytes(), path.stat().st_mtime_ns))

    def test_pdf_single_page_rotation(self):
        path = self.folder / "多页 合同.pdf"
        doc = canvas.Canvas(str(path), pagesize=(612, 792))
        for i in range(1, 4):
            doc.drawString(45, 640, f"Weave sample {i}")
            doc.showPage()
        doc.save()
        hits = self.cli("find", path, "weave SAMPLE", "--whole-word", "--limit=2")
        self.assertTrue(hits["truncated"])
        self.assertEqual([h["path"] for h in hits["matches"]], ["/page[1]", "/page[2]"])
        read = PdfReader(self.edited_copy(path, "set", "/page[2]", "rotate=90"))
        self.assertEqual([p.rotation for p in read.pages], [0, 90, 0])
        for i, page in enumerate(read.pages, 1):
            self.assertIn(f"Weave sample {i}", page.extract_text())

    def test_literal_import(self):
        path = self.folder / "orders.xlsx"
        self.cli("create", path)
        row = ["00123", "6222000000001234567", "2.500", "05.04.2026", "=1+1",
               "+A1", "-A1", "TRUE", "'keep", True, 123.75, None, "单\n号"]
        self.cli("set", path, "/Sheet1/M1:A1", "values:=" + json.dumps([row]), "literal=true")
        self.cli("set", path, "/Sheet1/A2", "text=0000042", "bold=true")
        self.cli("set", path, "/Sheet1/B2", "value==K1*2")
        sheet = load_workbook(path).active
        self.assertEqual([c.value for c in sheet[1]], row)
        for cell, source in zip(sheet[1], row):
            if isinstance(source, str):
                self.assertEqual(cell.data_type, "s", cell.coordinate)
        self.assertTrue(sheet["M1"].alignment.wrap_text)
        self.assertEqual(sheet["A2"].value, "0000042")
        self.assertTrue(sheet["A2"].font.bold)
        self.assertEqual(sheet["B2"].value, "=K1*2")
        self.assertEqual(load_workbook(path, data_only=True).active["B2"].value, 247.5)
        if self.soffice:
            restored, _ = self.office_round_trip(path)
            # Calc may store a boolean as =TRUE(). Its cached value must still be a boolean.
            values = load_workbook(restored, data_only=True).active
            self.assertEqual([c.value for c in values[1]], row)
            self.assertIs(values["J1"].value, True)
            self.assertEqual(values["B2"].value, 247.5)
            for cell, source in zip(load_workbook(restored).active[1], row):
                if isinstance(source, str):
                    self.assertEqual(cell.data_type, "s", cell.coordinate)

    def test_protected_workbook(self):
        try:
            from msoffcrypto.format.ooxml import OOXMLFile
        except ImportError:
            self.skipTest("install msoffcrypto-tool to exercise password-protected input")

        password = "synthetic test workbook"
        source = self.folder / "protected.xlsx"
        copy = self.folder / "copy.xlsx"
        book = Workbook()
        book.active["A1"] = "00007"
        book.active["B1"] = 1
        data = io.BytesIO()
        book.save(data)
        data.seek(0)
        with source.open("wb") as output:
            OOXMLFile(data).encrypt(password, output)
        original = source.read_bytes()
        hits = self.cli("find", source, "00007", "--password", password)["matches"]
        self.assertEqual([h["path"] for h in hits], ["/sheet[1]/A1"])
        self.assertEqual(source.read_bytes(), original)
        args = ("set", source, "/sheet[1]/B1", "value=20", "--password", password)
        error = self.cli(*args, success=False)
        self.assertEqual(error["code"], "unsupported_format")
        self.assertNotIn(password, json.dumps(error))
        self.assertEqual(source.read_bytes(), original)
        self.cli(*args, "--out", copy)
        self.assertEqual(source.read_bytes(), original)
        with copy.open("rb") as data:
            sheet = load_workbook(data).active
        self.assertEqual([cell.value for cell in sheet[1]], ["00007", 20])

    def test_delimited_fields(self):
        header = ["编号", "标签", "金额", "备注", ""]
        items = ["000123", "6222000000001234567", "4.00", '=TEXT(A1,"0")', ""]
        for ext, delimiter, encoding in [
            ("csv", ",", "utf-8-sig"),
            ("csv", ";", "utf-16"),
            ("tsv", "\t", "utf-8"),
        ]:
            with self.subTest(delimiter=delimiter, encoding=encoding):
                path = self.folder / f"订单.{ext}"
                with path.open("w", encoding=encoding, newline="") as out:
                    writer = csv.writer(out, delimiter=delimiter)
                    writer.writerows([header, items, [], ["a\nb", "", "003.50", "x", ""]])
                original = path.read_bytes()
                book = self.folder / "编号.xlsx"
                self.cli("export", path, book, "--csv-as-text")
                with book.open("rb") as stream:
                    sheet = load_workbook(stream).active
                self.assertEqual([c.value for c in sheet[2][:4]], items[:4])
                self.assertEqual([c.data_type for c in sheet[2][:4]], ["s"] * 4)
                self.assertEqual(sheet["A4"].value, "a\nb")
                self.assertEqual(path.read_bytes(), original)
                replacement = f'新{delimiter}值\n带"引号"'
                self.cli("set", path, "/sheet[1]/D4", f"text={replacement}")
                with path.open("r", encoding=encoding, newline="") as stream:
                    rows = list(csv.reader(stream, delimiter=delimiter, strict=True))
                self.assertEqual(rows, [header, items, [], ["a\nb", "", "003.50", replacement, ""]])

    def test_cli_boundaries(self):
        path = self.folder / "budget.xlsx"
        self.cli("create", path)
        self.cli("set", path, "/Sheet1/A1", "values:=[[1,2,3],[4,5,6],[7,8,9]]")
        original = path.read_bytes()
        with self.subTest("reverse"):
            self.cli("set", path, "/Sheet1/B2:A1", "values:=[[11,12],[21,22]]")
            sheet = load_workbook(path).active
            self.assertEqual(
                [[c.value for c in row] for row in sheet["A1:C3"]],
                [[11, 12, 3], [21, 22, 6], [7, 8, 9]],
            )
        for args in [
            ("A1:B1", "values:=[[100,200,300]]"),
            ("XFD1048576", "values:=[[1,2]]"),
            ("XFD1048576", "values:=[[1],[2]]"),
            ("A1", "value=dry", "--password", "--dry-run"),
            ("A1", "value=first", "value=second"),
            ("B1", "values:=[[],[1]]"),
            ("B1", "values:=[[{}]]"),
        ]:
            with self.subTest(args=args):
                path.write_bytes(original)
                self.cli("set", path, "/Sheet1/" + args[0], *args[1:], success=False)
                self.assertEqual(path.read_bytes(), original)
        for steps in [
            b'[{"remove":"/Sheet1/A1","if":false}]',
            rb'[{"set":"/Sheet1/A1","props":{"value":11,"val\u0075e":22}}]',
        ]:
            with self.subTest(steps=steps):
                path.write_bytes(original)
                self.cli("batch", path, stdin=steps, success=False)
                self.assertEqual(path.read_bytes(), original)
        if os.name == "posix":
            with self.subTest("copy alias"):
                path.write_bytes(original)
                alias = self.folder / "alias.xlsx"
                target = self.folder / "other.txt"
                target.write_bytes(b"private")
                alias.symlink_to(target)
                self.cli("set", path, "/Sheet1/A1", "value=other", "--out", alias, success=False)
                self.assertEqual(target.read_bytes(), b"private")
                self.assertEqual(path.read_bytes(), original)

    def test_cli_text_encodings(self):
        path = self.folder / "note.txt"
        for encoding, bom, text in [
            ("utf-16-le", b"\xff\xfe", "第一行\n第二行\n"),
            ("utf-16-be", b"\xfe\xff", "第一行\r\n第二行\r\n"),
            ("gbk", b"", "第一行\n下一行"),
            ("utf-8-sig", b"", "Alpha\nBeta\r\nLast\rEnd"),
        ]:
            with self.subTest(encoding=encoding):
                path.write_bytes(bom + text.encode(encoding))
                self.cli("set", path, "/body/p[1]", "text=更新")
                expected = text.replace("第一行", "更新", 1).replace("Alpha", "更新", 1)
                self.assertEqual(path.read_bytes(), bom + expected.encode(encoding))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--soffice", type=Path, help="also render and convert using LibreOffice")
    args = parser.parse_args()
    Documents.binary = args.executable.resolve(strict=True)
    if args.soffice:
        Documents.soffice = args.soffice.resolve(strict=True)
    unittest.main(argv=["check-interop"], verbosity=2)
