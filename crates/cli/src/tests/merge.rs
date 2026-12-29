use super::*;
use std::fs;

const ARGS: [&str; 4] = ["merge", "base.md", "local.md", "other.md"];

fn write(d: &Path, sources: [&str; 3]) {
    for (name, source) in ARGS[1..].iter().zip(sources) {
        fs::write(d.join(name), source).unwrap();
    }
}

#[test]
fn previews_report_all_changes_and_an_output_limit_never_truncates_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(
        d,
        [
            "开头\n二\n三\n四\n五\n尾",
            "X",
            "开头\n二\n叁\n四\n五\n末尾\n",
        ],
    );
    let be = |text: &str| {
        std::iter::once(0xfeffu16)
            .chain(text.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect::<Vec<u8>>()
    };
    let local = be("修改\r\n二\r三\n四\r\n五\r\n尾");
    fs::write(d.join("local.md"), &local).unwrap();
    let preview = ok(d, &ARGS);
    assert_eq!(preview["total"], 3);
    assert_eq!(preview["clean"], true);
    assert_eq!(preview["written"], false);
    assert_eq!(preview["conflicts"], 0);
    assert_eq!(preview["changes"][0]["kind"], "local");
    assert_eq!(preview["changes"][1]["kind"], "other");
    assert_eq!(
        preview["changes"][2]["base"],
        json!({"line":6,"lines":1,"text":"尾"})
    );
    assert_eq!(preview["changes"][2]["other"]["text"], "末尾\n");
    assert_eq!(fs::read_dir(d).unwrap().count(), 3);
    let mut args = ARGS.to_vec();
    args.extend(["--out", "合并.md", "--limit", "1", "--dry-run"]);
    let dry = ok(d, &args);
    assert_eq!(dry["written"], false);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["count"], 1);
    assert_eq!(dry["truncated"], true);
    assert_eq!(dry["total"], 3);
    assert_eq!(fs::read_dir(d).unwrap().count(), 3);
    args.pop();
    let result = ok(d, &args);
    assert_eq!(result["written"], true);
    assert_eq!(result["bom"], true);
    let expected = be("修改\r\n二\r叁\n四\r\n五\r\n末尾\r\n");
    assert_eq!(result["outputBytes"], expected.len());
    assert_eq!(fs::read(d.join("合并.md")).unwrap(), expected);
    assert_eq!(fs::read(d.join("local.md")).unwrap(), local);
    let (_, e) = err(d, &args, "");
    assert_eq!(e["code"], "exists");
    assert!(!e["suggestion"].as_str().unwrap().contains("--force"));
    assert_eq!(fs::read(d.join("合并.md")).unwrap(), expected);
    assert_eq!(fs::read_dir(d).unwrap().count(), 4);
}

#[test]
fn conflicts_outside_the_preview_and_final_newline_collisions_block_all_publication() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(d, ["x\ny\nz\n", "同\ny\nz", "同\ny\nz\n新\n"]);
    let mut args = ARGS.to_vec();
    args.extend(["--limit", "1"]);
    let preview = ok(d, &args);
    assert_eq!(preview["total"], 2);
    assert_eq!(preview["clean"], false);
    assert_eq!(preview["changes"][0]["kind"], "identical");
    assert_eq!(preview["conflicts"], 1);
    args.extend(["--out", "result.txt"]);
    for check in [false, true] {
        if check {
            args.push("--dry-run");
        }
        let (code, e) = err(d, &args, "");
        assert_eq!(code, 1);
        assert_eq!(e["code"], "merge_conflict");
        assert_eq!(e["details"], preview);
        assert_eq!(fs::read_dir(d).unwrap().count(), 3);
    }
    let data = ok(d, &ARGS);
    assert_eq!(data["changes"][1]["kind"], "conflict");
    assert_eq!(data["changes"][1]["local"]["text"], "z");
    assert_eq!(data["changes"][1]["other"]["text"], "z\n新\n");
}

#[test]
fn inputs_existing_outputs_and_unsupported_formats_cannot_be_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(d, ["一\n二", "壹\n二", "一\n贰"]);
    for name in &ARGS[1..] {
        let before = fs::read(d.join(name)).unwrap();
        let mut args = ARGS.to_vec();
        args.extend(["--out", name]);
        assert_eq!(err(d, &args, "").1["code"], "exists");
        assert_eq!(fs::read(d.join(name)).unwrap(), before);
    }
    for options in [
        &["--force"][..],
        &["--password", "pw"],
        &["--csv-as-text"],
        &["--source"],
        &["--save"],
        &["--formulas"],
        &["--limit", "0"],
        &["--out", "a.xlsx"],
        &["--out", "a.dotx"],
        &["--out", "a.ppsx"],
        &["--out", "a.pdf"],
        &["extra.md"],
    ] {
        let mut args = ARGS.to_vec();
        args.extend_from_slice(options);
        assert_eq!(err(d, &args, "").0, 2);
    }
    assert_eq!(fs::read_dir(d).unwrap().count(), 3);
    let mut args = ARGS.to_vec();
    args.extend(["--out", "copy.md"]);
    for bytes in [b"%PDF-1.7\n".as_slice(), b"\xff\xfe\x00\x00", b"x\0y"] {
        fs::write(d.join("other.md"), bytes).unwrap();
        assert_eq!(err(d, &args, "").1["code"], "format");
    }
    fs::write(d.join("other.md"), "x\n".repeat(100001)).unwrap();
    assert_eq!(err(d, &args, "").1["code"], "too_large");
    fs::write(d.join("other.md"), vec![b'a'; 4 * 1024 * 1024 + 1]).unwrap();
    assert_eq!(err(d, &args, "").1["code"], "too_large");
    assert_eq!(fs::read_dir(d).unwrap().count(), 3);
}

#[test]
fn creating_a_copy_never_overwrites_a_file_that_arrives_during_the_last_check() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let path = d.join("copy.csv");
    let e = save::create_merged(&path, b"merged", false, || {
        fs::write(&path, b"concurrent")?;
        Ok(())
    })
    .unwrap_err();
    assert_eq!(e.code, "exists");
    assert!(!e.suggestion.unwrap().contains("--force"));
    assert_eq!(fs::read(&path).unwrap(), b"concurrent");
    assert_eq!(fs::read_dir(d).unwrap().count(), 1);
}

#[test]
fn raw_csv_merge_does_not_convert_numbers_dates_quotes_or_formulas() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    fs::write(d.join("a.csv"), "0002,=B4\n0005,0504\n").unwrap();
    fs::write(d.join("b.csv"), "\u{feff}0003,=B4\r\n0005,0504\r\n").unwrap();
    fs::write(d.join("c.csv"), "0002,=B4\n0005,\"04/05\"\n").unwrap();
    let v = ok(d, &["merge", "a.csv", "b.csv", "c.csv", "--out", "new.csv"]);
    assert_eq!(v["clean"], true);
    assert_eq!(
        fs::read_to_string(d.join("new.csv")).unwrap(),
        "\u{feff}0003,=B4\r\n0005,\"04/05\"\r\n"
    );
}

#[test]
fn preserve_legacy_local_bytes_and_reject_loss_or_a_different_automatic_decoding() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let legacy = b"caf\xe9, fran\xe7ais, d\xe9j\xe0 vu\r\n";
    let source = "café, français, déjà vu\n";
    write(d, [source, "", source]);
    fs::write(d.join("local.md"), legacy).unwrap();
    let mut args = ARGS.to_vec();
    args.extend(["--out", "new.md"]);
    let report = ok(d, &args);
    assert_eq!(report["total"], 0);
    assert_eq!(fs::read(d.join("new.md")).unwrap(), legacy);
    // The first string is unrepresentable, the second would be detected as UTF-8.
    for other in ["采购\n", "Ã©\n"] {
        fs::write(d.join("other.md"), other).unwrap();
        assert_eq!(ok(d, &ARGS)["clean"], true);
        let mut attempt = ARGS.to_vec();
        attempt.extend(["--out", "bad.md"]);
        assert_eq!(err(d, &attempt, "").1["code"], "encoding");
        attempt.push("--dry-run");
        assert_eq!(err(d, &attempt, "").1["code"], "encoding");
        assert!(!d.join("bad.md").exists());
        assert_eq!(fs::read(d.join("local.md")).unwrap(), legacy);
    }
}

#[test]
fn plain_reports_escape_control_codes_and_truncate_per_side() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    write(d, ["x", "", "\u{1b}[0m\u{202e}abc\tq\n"]);
    let mut args = vec!["merge".to_owned()];
    args.extend(
        ARGS[1..]
            .iter()
            .map(|p| d.join(p).to_string_lossy().into_owned()),
    );
    let out = run(&args, &mut std::io::empty());
    assert_eq!(out.code, 0);
    assert!(!out.stdout.contains(['\u{1b}', '\u{202e}', '\t']));
    assert!(out.stdout.contains("conflict"));
    assert!(out.stdout.contains(r"abc\tq\n"));
    fs::write(d.join("other.md"), "林".repeat(5000)).unwrap();
    let out = run(&args, &mut std::io::empty());
    assert_eq!(out.stdout.matches('林').count(), 180);
    assert!(out.stdout.contains('…'));
    let full = ok(d, &ARGS);
    assert_eq!(full["changes"][0]["other"]["text"], "林".repeat(5000));
}
