use super::*;

const FILE: &str = "发货单.docx";
const CELL: &str = "/body/table[1]/row[2]/cell[3]";

fn table() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    ok(dir.path(), &["create", FILE]);
    let create = json!([
        {"add":"/body","type":"heading","props":{"text":"发货单"}},
        {"add":"/body","type":"table","props":{"rows":2, "cols":3}},
        {"add":"/body","type":"paragraph","props":{"text":"签收", "align":"right"}}
    ]);
    ok(
        dir.path(),
        &["batch", FILE, "--commands", &create.to_string()],
    );
    dir
}

#[test]
fn address_cells_and_individual_paragraphs_without_replacing_their_neighbours() {
    let dir = table();
    let d = dir.path();
    let steps = json!([
        {"set":"/body/table[1]/row[1]/cell[2]", "props":{"text":"ID"}},
        {"set":CELL,"props":{"text":"007\n货物🌍","bold":true,"align":"center"}},
        {"get":CELL},
        {"set":format!("{CELL}/p[2]"),"props":{"text":"图册","italic":true}},
        {"get":"/body/table[1]/row[2]"}
    ]);
    let run = ok(d, &["batch", FILE, "--commands", &steps.to_string()]);
    let row = &run["results"][4]["result"];
    assert_eq!(row["cells"][2]["path"], CELL);
    assert_eq!(row["cells"][2]["text"], "007\n图册");
    assert_eq!(row["cells"][2]["gridColumn"], 3);
    assert_eq!(row["cells"][2]["span"], 1);
    let cell = ok(d, &["get", FILE, CELL]);
    assert_eq!(cell["text"], "007\n图册");
    let first = ok(d, &["get", FILE, &format!("{CELL}/p[1]")]);
    assert_eq!(cell["paragraphs"][0], first);
    assert_eq!(first["text"], "007");
    assert_eq!(first["runs"][0]["props"]["bold"], true);
    assert_eq!(first["props"]["align"], "center");
    let second = ok(d, &["get", FILE, &format!("{CELL}/p[2]")]);
    assert_eq!(second["text"], "图册");
    assert_eq!(second["runs"][0]["props"]["italic"], true);
    assert_eq!(second["props"]["align"], "center");
    let body = ok(d, &["get", FILE, "/body"]);
    assert_eq!(body["blocks"][0]["style"], "Heading1");
    assert_eq!(
        body["blocks"][1]["cells"],
        json!([["", "ID", ""], ["", "", "007\n图册"]])
    );
    assert_eq!(body["blocks"][2]["text"], "签收");
    assert_eq!(body["blocks"][2]["props"]["align"], "right");
}

#[test]
fn out_of_range_invalid_or_ambiguous_cell_edits_leave_the_original_untouched() {
    let dir = table();
    let d = dir.path();
    ok(d, &["set", FILE, CELL, "text=first\nsecond"]);
    let original = std::fs::read(d.join(FILE)).unwrap();
    for path in [
        "/body/table[1]/row[1]",
        "/body/table[2]/row[1]/cell[1]",
        "/body/p[1]/row[1]/cell[1]",
        "/body/table[1]/row[0]/cell[1]",
        "/body/table[1]/row[3]/cell[1]",
        "/body/table[1]/row[2]/cell[4]",
        "/body/table[1]/row[1]/cell[18446744073709551615]",
        "/body/table[1]/cell[1]/row[1]",
        "/body/table[1]/row[1]/cell[1]/p[2]",
        "/body/table[1]/row[1]/cell[1]/p[1]/p[1]",
        "/body/table[1]/row[1]/cell[1]/table[1]",
        CELL,
    ] {
        let (_, e) = err(d, &["set", FILE, path, "text=oops"], "");
        assert!(
            matches!(e["code"].as_str(), Some("invalid_path" | "not_found")),
            "{path}: {e}"
        );
    }
    let steps = json!([
        {"set":"/body/table[1]/row[1]/cell[1]", "props":{"text":"must not persist"}},
        {"set":CELL, "props":{"text":"ambiguous"}}
    ]);
    err(
        d,
        &["batch", FILE, "--out", "copy.docx"],
        &steps.to_string(),
    );
    assert!(!d.join("copy.docx").exists());
    assert_eq!(std::fs::read(d.join(FILE)).unwrap(), original);
}

#[test]
fn grid_offsets_spans_and_vertical_merges_use_physical_cell_numbers() {
    use wordcraft_doc::{Cell, Table, props::VMerge};
    let mut doc = Doc::blank(Kind::Word, None).unwrap();
    let mut table = Table::new(2, 4, 400.);
    table.rows[0].props.grid_before = 1;
    table.rows[0].cells.truncate(2);
    table.rows[0].cells[0].props.span = 2;
    table.rows[0].cells[1] = Cell::with_text("visible");
    table.rows[0].cells[1].props.vmerge = VMerge::Restart;
    table.rows[1].cells[3].props.vmerge = VMerge::Continue;
    table.rows[1].cells[1].blocks.insert(
        0,
        std::sync::Arc::new(wordcraft_doc::Block::Table(Table::new(1, 1, 60.))),
    );
    let Doc::Word(s) = &mut doc else {
        unreachable!()
    };
    s.doc
        .body
        .insert(0, std::sync::Arc::new(wordcraft_doc::Block::Table(table)));
    s.relayout();

    let row = view::get(&mut doc, "/body/table[1]/row[1]").unwrap();
    assert_eq!(row["cells"][0]["span"], 2);
    assert_eq!(row["cells"][0]["gridColumn"], 2);
    assert_eq!(row["cells"][1]["gridColumn"], 4);
    assert_eq!(row["cells"][1]["verticalMerge"], "restart");
    let continued = "/body/table[1]/row[2]/cell[4]";
    let nested = "/body/table[1]/row[2]/cell[2]";
    let props = json!({"text":"edited"});
    let props = props.as_object().unwrap();
    for target in [
        continued.to_owned(),
        format!("{continued}/p[1]"),
        nested.to_owned(),
    ] {
        assert_eq!(
            edit::set(&mut doc, &target, props).unwrap_err().code,
            "invalid_path"
        );
    }
    edit::set(&mut doc, &format!("{nested}/p[1]"), props).unwrap();
    let after = view::get(&mut doc, nested).unwrap();
    assert_eq!(after["text"], "edited");
    assert_eq!(after["nestedTables"], 1);
    let visible = view::get(&mut doc, "/body/table[1]/row[1]/cell[2]").unwrap();
    assert_eq!(visible["text"], "visible");
    assert_eq!(view::get(&mut doc, continued).unwrap()["text"], "");
}
