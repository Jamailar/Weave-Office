use super::*;

fn check_paths(d: &Path, file: &str, reply: &Value, target: &str) {
    let hits = reply["matches"].as_array().unwrap();
    assert_eq!(reply["count"], hits.len());
    for hit in hits {
        let node = ok(d, &["get", file, hit["path"].as_str().unwrap()]);
        let text = node[hit["field"].as_str().unwrap()].as_str().unwrap();
        let start = hit["startByte"].as_u64().unwrap() as usize;
        let end = hit["endByte"].as_u64().unwrap() as usize;
        assert_eq!(text[start..end].to_lowercase(), target);
        let snippet = hit["preview"].as_str().unwrap();
        let a = hit["previewStartByte"].as_u64().unwrap() as usize;
        let b = hit["previewEndByte"].as_u64().unwrap() as usize;
        assert_eq!(snippet[a..b], text[start..end]);
    }
}

#[test]
fn finds_document_and_cell_paragraphs_in_reading_order_with_usable_paths() {
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    let file = "list.docx";
    ok(d, &["create", file]);
    let steps = json!([
        {"add":"/body","type":"heading","props":{"text":"😀 订单 Note"}},
        {"add":"/body","type":"table","props":{"rows":2,"cols":2}},
        {"set":"/body/table[1]/row[2]/cell[2]","props":{"text":"No reference\nNOTE","bold":true}},
        {"add":"/body","type":"paragraph","props":{"text":"notebook note."}}
    ]);
    ok(d, &["batch", file, "--commands", &steps.to_string()]);
    let before = std::fs::read(d.join(file)).unwrap();
    let result = ok(d, &["find", file, "note", "--whole-word"]);
    assert_eq!(result["kind"], "word");
    assert_eq!(result["count"], 3, "{result}");
    assert_eq!(result["limit"], 100);
    assert_eq!(result["truncated"], false);
    let hits = &result["matches"];
    assert_eq!(hits[0]["path"], "/body/p[1]");
    assert_eq!(hits[0]["column"], 6);
    assert_eq!(hits[0]["startByte"], 12);
    assert_eq!(hits[1]["path"], "/body/table[1]/row[2]/cell[2]/p[2]");
    assert_eq!(hits[2]["path"], "/body/p[2]");
    assert_eq!(hits[2]["column"], 10);
    check_paths(d, file, &result, "note");
    let exact = ok(d, &["find", file, "NOTE", "--match-case", "--limit=1"]);
    assert_eq!(exact["count"], 1);
    assert_eq!(exact["matches"][0], hits[1]);
    assert_eq!(exact["truncated"], false);
    let short = ok(d, &["find", file, "note", "--limit", "2"]);
    assert_eq!(short["count"], 2);
    assert_eq!(short["truncated"], true);
    assert_eq!(short["matches"], json!([hits[0], hits[1]]));
    assert_eq!(ok(d, &["find", file, "missing"])["matches"], json!([]));
    assert_eq!(std::fs::read(d.join(file)).unwrap(), before);
}

#[test]
fn searches_sparse_spreadsheets_and_formula_sources_separately() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let file = "payments.xlsx";
    ok(d, &["create", file]);
    ok(d, &["set", file, "/Sheet1/B1", "value=7"]);
    ok(d, &["set", file, "/Sheet1/XFD2400", "value==SUM(B1:B1)"]);
    let before = std::fs::read(d.join(file)).unwrap();
    let displayed = ok(d, &["find", file, "7", "--limit=2"]);
    assert_eq!(displayed["count"], 2, "{displayed}");
    assert_eq!(displayed["truncated"], false);
    assert_eq!(displayed["matches"][0]["path"], "/sheet[1]/B1");
    assert_eq!(displayed["matches"][1]["path"], "/sheet[1]/XFD2400");
    assert_eq!(ok(d, &["find", file, "sum"])["count"], 0);
    let formula = ok(d, &["find", file, "sum", "--formulas"]);
    assert_eq!(formula["count"], 1);
    let hit = &formula["matches"][0];
    assert_eq!(hit["field"], "formula");
    assert_eq!(hit["column"], 2);
    assert_eq!(hit["path"], "/sheet[1]/XFD2400");
    assert_eq!(hit["preview"], "=SUM(B1:B1)");
    assert_eq!(std::fs::read(d.join(file)).unwrap(), before);
}

#[test]
fn csv_literal_multiline_fields_return_unicode_columns_and_keep_the_source_exact() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let path = d.join("orders.csv");
    let content = "00015,\"订单\n👩🏽‍💻 015 015\"\r\n中文,015x\r\n";
    std::fs::write(&path, content).unwrap();
    let found = ok(
        d,
        &["find", "orders.csv", "015", "--csv-as-text", "--limit=3"],
    );
    assert_eq!(found["count"], 3, "{found}");
    assert_eq!(found["truncated"], true);
    assert_eq!(found["matches"][0]["path"], "/sheet[1]/A1");
    assert_eq!(found["matches"][0]["column"], 3);
    assert_eq!(found["matches"][1]["line"], 2);
    assert_eq!(found["matches"][1]["column"], 6);
    assert_eq!(found["matches"][2]["column"], 10);
    let args = [
        "find",
        path.to_str().unwrap(),
        "015",
        "--csv-as-text",
        "--whole-word",
    ]
    .map(String::from);
    let plain = run(&args, &mut std::io::empty());
    assert_eq!(plain.code, 0);
    assert_eq!(plain.stdout.lines().count(), 2, "{}", plain.stdout);
    assert!(
        plain
            .stdout
            .contains("/sheet[1]/B1\ttext\t2:6\t订单\\n👩🏽‍💻 015 015")
    );
    assert_eq!(std::fs::read(&path).unwrap(), content.as_bytes());
}

#[test]
fn searches_slide_text_then_notes_and_reports_the_pdf_page() {
    let d = tempfile::tempdir().unwrap();
    let d = d.path();
    let deck = "deck.pptx";
    ok(d, &["create", deck]);
    ok(
        d,
        &[
            "run",
            deck,
            "slide.new",
            "layout=titleAndContent",
            "title=Q4 Report",
            "body=Q4 Balance",
        ],
    );
    ok(d, &["set", deck, "/slide[2]", "notes=Q4 Notes"]);
    let before = std::fs::read(d.join(deck)).unwrap();
    let found = ok(d, &["find", deck, "q4", "--limit=3"]);
    assert_eq!(found["count"], 3, "{found}");
    assert_eq!(found["truncated"], false);
    assert_eq!(found["matches"][0]["path"], "/slide[2]/shape[1]");
    assert_eq!(found["matches"][1]["path"], "/slide[2]/shape[2]");
    assert_eq!(found["matches"][2]["path"], "/slide[2]");
    assert_eq!(found["matches"][2]["field"], "notes");
    check_paths(d, deck, &found, "q4");
    assert_eq!(std::fs::read(d.join(deck)).unwrap(), before);

    let pdf = "test.pdf";
    ok(d, &["create", pdf]);
    ok(
        d,
        &[
            "run",
            pdf,
            "page_add_text",
            "page=1",
            "text=Hello PDF",
            "at:=[72,72]",
        ],
    );
    let before = std::fs::read(d.join(pdf)).unwrap();
    let found = ok(d, &["find", pdf, "pdf", "--whole-word"]);
    assert_eq!(found["count"], 1, "{found}");
    assert_eq!(found["matches"][0]["path"], "/page[1]");
    assert_eq!(found["matches"][0]["column"], 7);
    check_paths(d, pdf, &found, "pdf");
    assert_eq!(std::fs::read(d.join(pdf)).unwrap(), before);
}

#[test]
fn find_flags_cannot_be_silently_applied_to_edits_or_other_verbs() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for args in [
        &["find", "a.docx", ""][..],
        &["find", "a.docx", "a", "b"],
        &["find", "a.docx", "a", "--formulas"],
        &["find", "a.docx", "a", "--save"],
        &["find", "a.docx", "a", "--out", "b.docx"],
        &["find", "a.docx", "a", "--limit=0"],
        &["find", "a.docx", "a", "--limit=-2"],
        &["find", "a.docx", "a", "--limit=10001"],
        &["find", "a.docx", "a", "--limit=3", "--limit=1"],
        &["find", "a.docx", "a", "--whole-word", "--whole-word"],
        &["find", "a.docx", "a", "--match-case=yes"],
        &["find", "a.docx", "a", "--source"],
        &["find", "a.pdf", "a", "--source"],
        &["find", "a.csv", "a", "--source", "--csv-as-text"],
        &["find", "a.csv", "a", "--source", "--formulas"],
        &["find", "a.md", "a", "--source", "--password=x"],
        &["find", "a.md", "a", "--source", "--source"],
        &["run", "a.md", "view", "--source"],
        &["set", "a.docx", "/body/p[1]", "text=x", "--match-case"],
        &["view", "a.docx", "--whole-word"],
        &["run", "a.xlsx", "sheet.read", "--formulas"],
        &["create", "a.docx", "--limit=1"],
    ] {
        let (exit, error) = err(d, args, "");
        assert_eq!(
            (exit, error["code"].as_str()),
            (2, Some("usage")),
            "{args:?} {error}"
        );
    }
    assert!(std::fs::read_dir(d).unwrap().next().is_none());
    let help = ok(d, &["help", "find"]);
    assert!(help.as_str().unwrap().contains("--whole-word"));
}

#[test]
fn source_search_keeps_markup_and_counts_crlf_and_multibyte_columns_in_decoded_text() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let path = d.join("例子.rs");
    let text = "fn main() {}\r\n// 👩🏽‍💻 a=B\r测试 a=b\n";
    let bytes: Vec<u8> = std::iter::once(0xfeff_u16)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(&path, &bytes).unwrap();
    let found = ok(d, &["find", path.to_str().unwrap(), "a=b", "--source"]);
    assert_eq!(found["kind"], "source");
    assert_eq!(found["encoding"], "UTF-16 LE");
    assert_eq!(found["bom"], true);
    assert_eq!(found["count"], 2);
    for (n, (line, column)) in [(2, 9), (3, 4)].into_iter().enumerate() {
        let hit = &found["matches"][n];
        assert_eq!(hit["line"], line);
        assert_eq!(hit["column"], column);
        assert_eq!(hit["path"], "/");
        assert_eq!(hit["field"], "source");
        let a = hit["startByte"].as_u64().unwrap() as usize;
        let b = hit["endByte"].as_u64().unwrap() as usize;
        assert_eq!(text[a..b].to_lowercase(), "a=b");
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let html = "page.html";
    std::fs::write(d.join(html), "<p>field</p><!-- alpha -->").unwrap();
    assert_eq!(ok(d, &["find", html, "alpha", "--source"])["count"], 1);
    assert_eq!(ok(d, &["find", html, "alpha"])["count"], 0);
}

#[test]
fn source_mode_rejects_binary_invalid_and_oversized_inputs_without_writing() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let name = "draft.txt";
    let args = ["find", name, "x", "--source"];
    assert_eq!(err(d, &args, "").1["code"], "not_found");
    let path = d.join(name);
    for input in [b"a\x00b".as_slice(), b"\xff\xfex", b"%PDF-1.5\n"] {
        std::fs::write(&path, input).unwrap();
        assert_eq!(err(d, &args, "").1["code"], "format");
        assert_eq!(std::fs::read(&path).unwrap(), input);
    }
    std::fs::File::create(&path)
        .unwrap()
        .set_len(weave_text_format::MAX_BYTES as u64 + 1)
        .unwrap();
    assert_eq!(err(d, &args, "").1["code"], "too_large");
}

#[test]
fn hidden_sheets_stay_out_of_both_result_modes() {
    let temp = tempfile::tempdir().unwrap();
    let d = temp.path();
    let name = "tabs.xlsx";
    ok(d, &["create", name]);
    ok(d, &["set", name, "/sheet[1]/A1", "value==2027+2"]);
    ok(d, &["add", name, "/", "--type", "sheet", "name=Live"]);
    ok(d, &["set", name, "/sheet[2]/B2", "value=2029"]);
    ok(d, &["run", name, "sheet.hide", "sheet=Sheet1"]);
    let visible = ok(d, &["find", name, "2029"]);
    assert_eq!(visible["count"], 1);
    assert_eq!(visible["matches"][0]["path"], "/sheet[2]/B2");
    assert_eq!(ok(d, &["find", name, "2027", "--formulas"])["count"], 0);
}

#[test]
fn literal_query_after_separator_keeps_json_envelope_and_only_reports_an_extra_hit() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("log.txt");
    std::fs::write(&path, "--json --json --json").unwrap();
    for (limit, count, truncated) in [("2", 2, true), ("3", 3, false), ("4", 3, false)] {
        let args = [
            "find",
            path.to_str().unwrap(),
            "--json",
            "--limit",
            limit,
            "--",
            "--json",
        ]
        .map(String::from);
        let reply = run(&args, &mut std::io::empty());
        assert_eq!(reply.code, 0, "{}", reply.stdout);
        let data: Value = serde_json::from_str(&reply.stdout).unwrap();
        assert_eq!(data["data"]["count"], count);
        assert_eq!(data["data"]["truncated"], truncated);
        assert_eq!(data.get("notes").is_some(), truncated);
    }
}
