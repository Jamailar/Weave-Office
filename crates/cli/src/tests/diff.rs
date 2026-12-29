use super::*;
use std::fs;

#[test]
fn compares_normalized_lines_but_reports_exact_source_identity_separately() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let a = "合同\n总价 120\n条款\n";
    let b: Vec<_> = "\u{feff}合同\r\n总价 120\r条款\n"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    fs::write(d.join("旧.md"), a).unwrap();
    fs::write(d.join("新.txt"), &b).unwrap();
    let r = ok(d, &["diff", "旧.md", "新.txt"]);
    assert_eq!(r["kind"], "source");
    assert_eq!(r["mode"], "lines");
    assert_eq!(r["equal"], true);
    assert_eq!(r["total"], 0);
    assert_eq!(r["byteEqual"], false);
    assert_eq!(
        r["beforeFormat"],
        json!({"encoding":"UTF-8", "bom":false, "lineEndings":"LF"})
    );
    assert_eq!(
        r["afterFormat"],
        json!({"encoding":"UTF-16 BE", "bom":true, "lineEndings":"mixed"})
    );
    assert_eq!(ok(d, &["diff", "新.txt", "新.txt"])["byteEqual"], true);
    assert_eq!(fs::read(d.join("新.txt")).unwrap(), b);
    assert_eq!(fs::read(d.join("旧.md")).unwrap(), a.as_bytes());
}

#[test]
fn differences_rebuild_source_including_unicode_empty_lines_and_eof() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (a, b) in [
        ("", "\n"),
        ("same", "same\n"),
        ("删除\n", ""),
        ("\n一\n", "一\n末尾"),
        ("前\n删\n中\n行一\n行二\n后\n", "开头\n前\n中\n替换🔥\n后\n"),
        ("a\n\nb\n\nc", "a\n\n✨\n\nb\n\nd"),
    ] {
        fs::write(d.join("a.txt"), a).unwrap();
        fs::write(d.join("b.md"), b).unwrap();
        let r = ok(d, &["diff", "a.txt", "b.md"]);
        assert_eq!(r["equal"], false);
        assert_eq!(r["byteEqual"], false);
        assert_eq!(r["truncated"], false);
        let mut lines: Vec<_> = a.split_inclusive('\n').collect();
        for change in r["changes"].as_array().unwrap().iter().rev() {
            let i = change["beforeLine"].as_u64().unwrap() as usize - 1;
            let n = change["beforeLines"].as_u64().unwrap() as usize;
            assert_eq!(change["before"], lines[i..i + n].concat());
            let replacement = change["after"].as_str().unwrap().split_inclusive('\n');
            assert_eq!(change["afterLines"], replacement.clone().count());
            lines.splice(i..i + n, replacement);
        }
        assert_eq!(lines.concat(), b);
    }
}

#[test]
fn spreadsheet_comparisons_separate_formulas_from_display_and_keep_sparse_paths() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for (file, formula) in [("a.xlsx", "value==SUM(A1:A1)"), ("b.xlsx", "value==A1+0")] {
        ok(d, &["create", file]);
        ok(d, &["set", file, "/Sheet1/A1", "value=9"]);
        ok(d, &["set", file, "/Sheet1/XFD1048576", formula]);
    }
    let before = fs::read(d.join("a.xlsx")).unwrap();
    let after = fs::read(d.join("b.xlsx")).unwrap();
    assert_eq!(ok(d, &["diff", "a.xlsx", "b.xlsx"])["equal"], true);
    let formulas = ok(d, &["diff", "a.xlsx", "b.xlsx", "--formulas"]);
    assert_eq!(formulas["mode"], "formulas");
    assert_eq!(
        formulas["changes"],
        json!([{
            "op":"change", "path":"/sheet[1]/XFD1048576", "field":"formula",
            "before":"=SUM(A1:A1)", "after":"=A1+0"
        }])
    );
    assert_eq!(fs::read(d.join("a.xlsx")).unwrap(), before);
    assert_eq!(fs::read(d.join("b.xlsx")).unwrap(), after);
}

#[test]
fn compares_csv_as_typed_display_literal_fields_or_source_and_bounds_output() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("a.csv"), "001,old,drop\r\n").unwrap();
    fs::write(d.join("b.csv"), "1,new,,add\n").unwrap();
    let r = ok(d, &["diff", "a.csv", "b.csv", "--csv-as-text", "--limit=2"]);
    assert_eq!(r["total"], 4, "{r}");
    assert_eq!(r["count"], 2);
    assert_eq!(r["limit"], 2);
    assert_eq!(r["truncated"], true);
    assert_eq!(r["changes"][0]["before"], "001");
    assert_eq!(r["changes"][1]["after"], "new");
    let r = ok(d, &["diff", "a.csv", "b.csv", "--csv-as-text", "--limit=4"]);
    assert_eq!(r["truncated"], false);
    assert_eq!(
        r["changes"][2],
        json!({
            "path":"/sheet[1]/C1", "field":"text", "before":"drop", "after":null, "op":"remove"
        })
    );
    assert_eq!(r["changes"][3]["op"], "add");
    assert!(r["changes"][3]["before"].is_null());
    let source = ok(d, &["diff", "a.csv", "b.csv", "--source"]);
    assert_eq!(source["mode"], "lines");
    assert_eq!(source["changes"][0]["before"], "001,old,drop\n");
}

#[test]
fn sparse_cell_additions_remain_in_their_own_order_after_changes_and_removals() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("a.csv"), ",same,,old\nabsent,,\nlast\n").unwrap();
    fs::write(d.join("b.csv"), "first,same,mid,new\n,extra,\nlast,more\n").unwrap();
    let result = ok(d, &["diff", "a.csv", "b.csv"]);
    let path_and_op: Vec<_> = result["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["path"].as_str().unwrap(), c["op"].as_str().unwrap()))
        .collect();
    assert_eq!(
        path_and_op,
        [
            ("/sheet[1]/D1", "change"),
            ("/sheet[1]/A2", "remove"),
            ("/sheet[1]/A1", "add"),
            ("/sheet[1]/C1", "add"),
            ("/sheet[1]/B2", "add"),
            ("/sheet[1]/B3", "add"),
        ]
    );
    let limited = ok(d, &["diff", "a.csv", "b.csv", "--limit=3"]);
    assert_eq!(limited["total"], 6);
    assert_eq!(
        limited["changes"].as_array().unwrap(),
        &result["changes"].as_array().unwrap()[..3]
    );
}

#[test]
fn reports_word_cell_text_slide_notes_and_pdf_pages_at_their_document_paths() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    ok(d, &["create", "a.docx"]);
    ok(
        d,
        &[
            "add", "a.docx", "/body", "--type", "table", "rows=2", "cols=2",
        ],
    );
    ok(
        d,
        &[
            "set",
            "a.docx",
            "/body/table[1]/row[2]/cell[2]",
            "text=签名",
            "--out",
            "b.docx",
        ],
    );
    let change = &ok(d, &["diff", "a.docx", "b.docx"])["changes"][0];
    assert_eq!(change["path"], "/body/table[1]/row[2]/cell[2]/p[1]");
    assert_eq!(change["after"], "签名");

    ok(d, &["create", "a.pptx"]);
    ok(
        d,
        &[
            "set",
            "a.pptx",
            "/slide[1]",
            "notes=Presenter only",
            "--out",
            "b.pptx",
        ],
    );
    let r = ok(d, &["diff", "a.pptx", "b.pptx"]);
    assert_eq!(r["changes"][0]["field"], "notes");
    assert_eq!(r["changes"][0]["after"], "Presenter only");
    ok(d, &["create", "a.pdf"]);
    ok(
        d,
        &[
            "run",
            "a.pdf",
            "page_add_text",
            "page=1",
            "text=Updated PDF",
            "at:=[72,72]",
            "--out",
            "b.pdf",
        ],
    );
    let r = ok(d, &["diff", "a.pdf", "b.pdf"]);
    assert_eq!(r["changes"][0]["path"], "/page[1]");
    assert_eq!(r["changes"][0]["after"], "Updated PDF");
}

#[test]
fn rejects_unsupported_pairs_excessive_sources_and_edit_flags_before_any_write() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for args in [
        &["diff", "a.txt"][..],
        &["diff", "a.txt", "b.txt", "c.txt"],
        &["diff", "a.docx", "b.xlsx"],
        &["diff", "a.docx", "b.docx", "--formulas"],
        &["diff", "a.txt", "b.txt", "--out", "unused.txt"],
        &["diff", "a.pdf", "b.pdf", "--source"],
        &["diff", "a.txt", "b.txt", "--source", "--password", "x"],
        &["diff", "a.txt", "b.txt", "--match-case"],
        &["diff", "a.txt", "b.txt", "--limit=0"],
    ] {
        assert_eq!(err(d, args, "").0, 2, "{args:?}");
    }
    assert!(fs::read_dir(d).unwrap().next().is_none());
    for huge in ["\n".repeat(100_001), "A".repeat(4 * 1024 * 1024 + 1)] {
        fs::write(d.join("large.txt"), &huge).unwrap();
        let error = err(d, &["diff", "large.txt", "large.txt"], "").1;
        assert_eq!(error["code"], "too_large");
        assert_eq!(fs::read_to_string(d.join("large.txt")).unwrap(), huge);
    }
}

#[test]
fn diff_output_escapes_control_codes_and_shows_byte_only_differences() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    let args = vec![
        "diff".to_owned(),
        a.display().to_string(),
        b.display().to_string(),
    ];
    fs::write(&a, "\u{1b}[31m旧\n").unwrap();
    fs::write(&b, "新\n").unwrap();
    let out = run(&args, &mut std::io::empty());
    assert_eq!(out.code, 0);
    assert!(out.stdout.contains(r"\u{1b}"));
    assert!(!out.stdout.contains('\u{1b}'));
    fs::write(&a, "新\r\n").unwrap();
    let out = run(&args, &mut std::io::empty());
    assert!(out.stdout.contains("Source bytes differ"));
}

#[test]
fn only_the_terminal_preview_clips_large_source_replacements() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let left = "猫".repeat(240);
    let right = "🐱".repeat(30000);
    fs::write(d.join("before.txt"), &left).unwrap();
    fs::write(d.join("after.txt"), &right).unwrap();
    let out = run(
        &[
            "diff".to_owned(),
            d.join("before.txt").display().to_string(),
            d.join("after.txt").display().to_string(),
        ],
        &mut std::io::empty(),
    );
    assert_eq!(out.code, 0);
    assert_eq!(
        out.stdout,
        format!(
            "1 change in normalized source lines\n@@ -1,1 +1,1 @@\n- {left}\n+ {}…\n",
            "🐱".repeat(240)
        )
    );
    let data = ok(d, &["diff", "before.txt", "after.txt"]);
    assert_eq!(data["changes"][0]["before"], left);
    assert_eq!(data["changes"][0]["after"], right);
}
