use super::*;
use std::fs;

#[test]
fn sparse_exports_match_the_engine_for_display_formats_spills_and_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut doc = Doc::blank(Kind::Sheet, None).unwrap();
    let compare = |doc: &mut Doc| {
        for ext in ["csv", "CSV", "tsv", "TSV", "htm", "HTML"] {
            let name = format!("report.{ext}");
            let path = d.join(&name);
            let wb = crate::view::sheet::workbook(doc).unwrap();
            let expected = gridcraft_engine::io::save_bytes(wb, &name).unwrap();
            let result = doc.export(&path, None).unwrap();
            assert_eq!(result["path"], json!(path));
            assert_eq!(result["bytes"], expected.len());
            assert_eq!(fs::read(&path).unwrap(), expected, "{ext}");
        }
    };
    compare(&mut doc);
    for (cell, input) in [
        ("B3", "42"),
        ("C3", "a,b"),
        ("D3", "quoted \"word\""),
        ("E3", "line\nbreak"),
        ("F3", "has\ttab"),
        ("J10", "=SEQUENCE(4,3)"),
        ("A16", "FALSE"),
        ("R18", "=1/0"),
        ("Q25", "23456789012345"),
    ] {
        doc.execute("cell.set", json!({"cell":cell, "input":input}))
            .unwrap();
    }
    doc.execute("home.bold", json!({"range":"W30"})).unwrap();
    compare(&mut doc);
    assert!(
        doc.dirty(),
        "export must not clear unsaved workbook changes"
    );
    let bytes = fs::read_to_string(d.join("report.CSV")).unwrap();
    assert!(bytes.starts_with(&format!("{}\r\n", ",".repeat(22))));
    assert!(bytes.contains(",42,\"a,b\",\"quoted \"\"word\"\"\",\"line\nbreak\",has\ttab,"));
    assert!(bytes.contains(",10,11,12,"));
    assert!(bytes.contains("23456789012345"));
    assert!(bytes.ends_with("\r\n"));
}

#[test]
fn export_keeps_active_sheet_dialect_and_requested_extension() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("original.csv"), "id;amount\n0007;4.00\n").unwrap();
    ok(d, &["export", "original.csv", "explicit.CSV"]);
    assert_eq!(
        fs::read(d.join("explicit.CSV")).unwrap(),
        b"id;amount\r\n7;4\r\n"
    );
    ok(
        d,
        &[
            "set",
            "original.csv",
            "/sheet[1]/B2",
            "format=0.00",
            "--out",
            "formatted.tsv",
        ],
    );
    assert_eq!(
        fs::read(d.join("formatted.tsv")).unwrap(),
        b"id\tamount\r\n7\t4.00\r\n"
    );
    ok(d, &["create", "two.xlsx"]);
    ok(d, &["set", "two.xlsx", "/sheet[1]/A1", "text=first"]);
    ok(d, &["run", "two.xlsx", "home.insertSheet", "name=Second"]);
    ok(d, &["set", "two.xlsx", "/Second/B2", "text=second"]);
    ok(d, &["export", "two.xlsx", "active.csv"]);
    assert_eq!(fs::read(d.join("active.csv")).unwrap(), b",\r\n,second\r\n");
    assert_eq!(d.read_dir().unwrap().count(), 5);
}

#[test]
fn oversize_sparse_export_fails_before_writing_or_replacing_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut doc = Doc::blank(Kind::Sheet, None).unwrap();
    doc.execute("cell.set", json!({"cell":"XFD1048576", "input":"1"}))
        .unwrap();
    let file = d.join("old.CSV");
    fs::write(&file, "original").unwrap();
    assert_eq!(doc.export(&file, None).unwrap_err().code, "range_too_large");
    assert_eq!(fs::read(&file).unwrap(), b"original");
    assert!(doc.dirty());
    assert_eq!(d.read_dir().unwrap().count(), 1);
}

#[test]
fn edits_retain_original_fields_quotes_and_each_ending() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let source = "\u{feff}id,price,label,extra\r\n0000123,4.00,\"One\r\n\"\"two\"\"\",\n\r0000000,+1.00e-4,\"三\",";
    let file = d.join("source.CSV");
    fs::write(&file, source).unwrap();
    ok(d, &["run", "source.CSV", "sheet.read", "--save"]);
    assert_eq!(fs::read(&file).unwrap(), source.as_bytes());
    ok(
        d,
        &[
            "set",
            "source.CSV",
            "/sheet[1]/C4",
            "text=中文,\"four\"\nend",
            "--out",
            "copy.csv",
        ],
    );
    assert_eq!(fs::read(&file).unwrap(), source.as_bytes());
    let expected = source.replace("\"三\"", "\"中文,\"\"four\"\"\nend\"");
    assert_eq!(fs::read_to_string(d.join("copy.csv")).unwrap(), expected);
    ok(d, &["set", "source.CSV", "/sheet[1]/B2", "value=18.5"]);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        source.replace("4.00", "18.5")
    );
}

#[test]
fn text_import_preserves_long_identifiers_dates_and_formula_like_text() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let values = [
        "00091",
        "6222000000001234567",
        "2026-04-05",
        "FALSE",
        "=2+2",
        "1.2300",
    ];
    let row = json!([values]);
    for (file, sep) in [("in.csv", ";"), ("in.tsv", "\t")] {
        let source = values.join(sep);
        fs::write(d.join(file), &source).unwrap();
        assert_eq!(ok(d, &["get", file, "/sheet[1]/A1"])["value"], 91.0);
        assert_eq!(
            ok(d, &["get", file, "/sheet[1]/A1:F1", "--csv-as-text"])["values"],
            row
        );
        ok(d, &["export", file, "as-text.xlsx", "--csv-as-text"]);
        assert_eq!(
            ok(d, &["get", "as-text.xlsx", "/sheet[1]/A1:F1"])["values"],
            row
        );
        ok(
            d,
            &["set", file, "/sheet[1]/B1", "text=00701", "--csv-as-text"],
        );
        assert_eq!(
            fs::read_to_string(d.join(file)).unwrap(),
            source.replace(values[1], "00701")
        );
    }
    for args in [
        &["create", "x.csv", "--csv-as-text"][..],
        &["get", "as-text.xlsx", "/sheet[1]/A1", "--csv-as-text"],
        &["info", "in.csv", "--csv-as-text", "--csv-as-text"],
    ] {
        assert_eq!(err(d, args, "").0, 2);
    }
}

#[test]
fn tsv_edits_keep_utf16_bom_endianness_and_embedded_newlines() {
    use weave_text_format::{Format, LineEnding, TextEncoding, encode};
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let file = d.join("text.tsv");
    for encoding in [TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
        let encoded = |s| {
            encode(
                s,
                Format {
                    encoding,
                    bom: true,
                    line_ending: LineEnding::Lf,
                },
            )
            .unwrap()
        };
        let source = "编号\t内容\t\r\n0007\t\"old\"\t\r\n0030\t\"x\ny\"\t\n\n";
        fs::write(&file, encoded(source)).unwrap();
        ok(d, &["set", "text.tsv", "/sheet[1]/B2", "text=中\t文\"😀"]);
        assert_eq!(
            fs::read(&file).unwrap(),
            encoded(&source.replace("old", "中\t文\"\"😀"))
        );
    }
}

#[test]
fn sparse_edits_extend_only_the_needed_records_and_columns() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let file = d.join("source.csv");
    fs::write(&file, "key;value\n0004;1.00").unwrap();
    ok(d, &["set", "source.csv", "/sheet[1]/A4", "text=late"]);
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "key;value\n0004;1.00\n\nlate;"
    );
    assert_eq!(
        ok(d, &["get", "source.csv", "/sheet[1]/A4"])["value"],
        "late"
    );
    ok(d, &["set", "source.csv", "/sheet[1]/XFD10000", "text=end"]);
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), 10_000);
    assert_eq!(
        text.lines().next_back().unwrap(),
        ";".repeat(16_383) + "end"
    );
    assert!(text.len() < 27_000);
    fs::write(&file, "").unwrap();
    ok(d, &["set", "source.csv", "/sheet[1]/D2", "text=one"]);
    assert_eq!(fs::read(&file).unwrap(), b"\r\n,,,one\r\n");
}

#[test]
fn clearing_a_record_never_coalesces_adjacent_line_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let file = d.join("one.csv");
    fs::write(&file, "abc\rdef\nghi\rjkl").unwrap();
    ok(d, &["remove", "one.csv", "/sheet[1]/A2"]);
    ok(d, &["remove", "one.csv", "/sheet[1]/A4"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), "abc\r\"\"\nghi\r\"\"");
    assert_eq!(ok(d, &["get", "one.csv", "/sheet[1]/A3"])["value"], "ghi");
}

#[test]
fn invalid_or_unrepresentable_edits_do_not_publish() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let file = d.join("orders.csv");
    for bytes in [
        &b"id,price\n0001,\"open"[..],
        b"\xff\xfe1\0,\0a",
        b"caf\xe9,0",
        b"PK\x03\x04",
    ] {
        fs::write(&file, bytes).unwrap();
        err(d, &["set", "orders.csv", "/sheet[1]/A1", "text=new"], "");
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    let source = "id,cost\n0001,3.00";
    fs::write(&file, source).unwrap();
    ok(
        d,
        &["set", "orders.csv", "/sheet[1]/B2", "value=10", "--dry-run"],
    );
    err(d, &["run", "orders.csv", "home.insertSheet"], "");
    err(
        d,
        &["batch", "orders.csv", "--out", "other.csv"],
        r#"[{"set":"/sheet[1]/B2","props":{"value":2}},{"get":"/missing/A1"}]"#,
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    assert_eq!(d.read_dir().unwrap().count(), 1);
}

#[test]
fn delimited_save_still_detects_changes_to_input_and_output() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let input = d.join("orders.csv");
    let copy = d.join("copy.csv");
    for out in [None, Some(copy)] {
        fs::write(&input, "0001,old").unwrap();
        let options = Opts {
            out,
            ..Default::default()
        };
        let path = options.out.as_ref().unwrap_or(&input);
        if options.out.is_some() {
            fs::write(path, "previous").unwrap();
        }
        let (mut doc, target) = open_for_edit(&options, &input).unwrap();
        doc.execute("cell.set", json!({"cell":"B1","input":"changed"}))
            .unwrap();
        fs::write(path, "external").unwrap();
        let error = finish(&options, &mut doc, &input, target).unwrap_err();
        assert_eq!(error.code, "file_changed");
        assert_eq!(fs::read_to_string(path).unwrap(), "external");
    }
}
