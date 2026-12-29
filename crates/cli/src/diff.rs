//! Read-only source-line or document-field comparisons. A matching field
//! report makes no claim about formatting, layout, images or file bytes.
use super::{CliError, Kind, Opts, Reply, find, open, view};
use crate::content::{
    PdfText,
    comparison::{Fields, Model},
};
use serde_json::{Value, json};
use std::{fmt::Write, path::Path};
use weave_text_format::diff::{MAX_BYTES, compare, lines};

const PREVIEW_CHARS: usize = 240;

pub(super) const HELP: &str = "\
weave-office diff <before> <after> [--limit N] [--json]
  Compare two text files or two Office files of the same kind. Read only.
  Success exits 0 even for differences. Check data.equal for the compared text.

  Source files: compare LF-normalized lines, including the final newline.
  beforeLine and afterLine are 1-based. A side with zero lines is an insertion
  point. byteEqual also checks the original bytes, encoding and line breaks.
  --source       Treat both files as source text, including CSV/TSV.

  Office files: compare the text of each path and field exposed by find.
  Fields are matched by position, so an insertion can shift many paths.
  No formatting, images, hidden sheets or OCR. PDF copy permission is required.
  --formulas     Compare visible formulas only, including their leading =.
  --csv-as-text  Keep CSV/TSV values such as 00123 as text on import.
  --password PW  Open both Office inputs with the same password.

  Each side supports 4 MiB of text and 100000 source lines or fields.
  --limit N      Return 1 to 10000 changes (default 100). total counts all.
  Plain output shows short excerpts. JSON includes the full returned changes.

Examples:
  weave-office diff draft.md final.md --json
  weave-office diff original.docx revised.docx
  weave-office diff january.xlsx february.xlsx --formulas --json
";

fn too_large() -> CliError {
    CliError::new(
        "too_large",
        "diff accepts at most 4 MiB of text and 100000 lines or fields per side",
    )
}

fn model(path: &Path) -> Option<Kind> {
    match Kind::from_path(path).ok()? {
        Kind::Word
            if weave_workspace::DocumentKind::PlainText.can_save_to(path)
                && !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("dotx")) =>
        {
            None
        }
        kind => Some(kind),
    }
}

pub(super) fn command(o: &Opts) -> Result<Reply, CliError> {
    let before = Path::new(o.arg(1, "before file")?);
    let after = Path::new(o.arg(2, "after file")?);
    o.no_more(3)?;
    let limit = o.limit.unwrap_or(100);
    let mut data = match (model(before), model(after)) {
        _ if o.source => sources(o, before, after, limit)?,
        (None, None) => sources(o, before, after, limit)?,
        (Some(a), Some(b)) if a == b => {
            if o.formulas && a != Kind::Sheet {
                return Err(CliError::usage("--formulas needs two spreadsheets"));
            }
            fields(o, a, limit)?
        }
        _ => {
            return Err(CliError::usage(
                "diff needs two source files or two Office files of the same kind",
            ));
        }
    };
    let count = data["changes"].as_array().map_or(0, Vec::len);
    data["equal"] = json!(data["total"] == 0);
    data["limit"] = json!(limit);
    data["count"] = json!(count);
    data["truncated"] = json!(data["total"] != count);
    Ok(if o.json {
        Reply::data(data)
    } else {
        Reply::text(Value::Null, describe(&data))
    })
}

fn sources(o: &Opts, before: &Path, after: &Path, limit: usize) -> Result<Value, CliError> {
    let a = find::read_source(before, o, MAX_BYTES)?;
    let b = find::read_source(after, o, MAX_BYTES)?;
    let decode = |bytes: &[u8]| {
        let (text, format, mixed) = weave_text_format::decode_source(bytes).map_err(|_| {
            CliError::new("format", "could not decode the source file without loss")
        })?;
        let endings = if mixed.is_some() {
            "mixed"
        } else if text.contains('\n') {
            format.line_ending.label()
        } else {
            "none"
        };
        Ok::<_, CliError>((
            text,
            json!({
                "encoding": format.encoding.label(), "bom": format.bom, "lineEndings": endings,
            }),
        ))
    };
    let (left, before_format) = decode(&a)?;
    let (right, after_format) = decode(&b)?;
    let left = lines(&left).ok_or_else(too_large)?;
    let right = lines(&right).ok_or_else(too_large)?;
    let ranges = compare(&left, &right);
    // Text mode prints a bounded excerpt. Keep one extra scalar to decide
    // whether to add an ellipsis, even for a multi-megabyte change.
    let content = |lines: &[&str]| {
        Value::String(if o.json {
            lines.concat()
        } else {
            lines
                .iter()
                .flat_map(|line| line.chars())
                .take(PREVIEW_CHARS + 1)
                .collect()
        })
    };
    let changes: Vec<_> = ranges
        .iter()
        .take(limit)
        .map(|range| {
            let mut item = json!({
                "op": operation(range.local.is_empty(), range.disk.is_empty()),
                "beforeLine": range.local.start + 1,
                "beforeLines": range.local.len(),
                "afterLine": range.disk.start + 1,
                "afterLines": range.disk.len(),
            });
            item["before"] = content(&left[range.local.clone()]);
            item["after"] = content(&right[range.disk.clone()]);
            item
        })
        .collect();
    let mut report = json!({
        "kind": "source", "mode": "lines", "total": ranges.len(),
        "byteEqual": a == b, "beforeFormat": before_format, "afterFormat": after_format,
    });
    report["changes"] = Value::Array(changes);
    Ok(report)
}

fn collect(o: &Opts, at: usize) -> Result<Fields, CliError> {
    let doc = open(o, at)?;
    let pdf;
    let model = match doc.kind() {
        Kind::Word => Model::Word(view::word::blocks(&doc)?),
        Kind::Sheet => Model::Sheet(view::sheet::workbook(&doc)?),
        Kind::Slides => Model::Slides(view::slides::deck(&doc)?),
        Kind::Pdf => {
            pdf = PdfText::new(doc.pdf_document()?)
                .map_err(|e| CliError::new("permission_denied", e))?;
            Model::Pdf(&pdf)
        }
    };
    Fields::read(model, o.formulas, &|| false)
}

fn operation(missing_left: bool, missing_right: bool) -> &'static str {
    if missing_left {
        "add"
    } else if missing_right {
        "remove"
    } else {
        "change"
    }
}

fn fields(o: &Opts, kind: Kind, limit: usize) -> Result<Value, CliError> {
    // Close each engine before opening the next. Keep input order in the
    // output, with additions in the second file's order at the end.
    let left = collect(o, 1)?;
    let right = collect(o, 2)?;
    let report = left.compare(right, limit);
    let changes: Vec<_> = report
        .changes
        .into_iter()
        .map(|c| {
            let (path, field) = c.location().address();
            let mut item = json!({
                "op": operation(c.before.is_none(), c.after.is_none()),
                "path": path, "field": field,
            });
            item["before"] = c.before.map_or(Value::Null, |f| Value::String(f.text));
            item["after"] = c.after.map_or(Value::Null, |f| Value::String(f.text));
            item
        })
        .collect();
    let mut data = json!({
        "kind": kind.name(), "mode": if o.formulas { "formulas" } else { "fields" },
        "total": report.total,
    });
    data["changes"] = Value::Array(changes);
    Ok(data)
}

fn describe(data: &Value) -> String {
    let basis = match data["mode"].as_str() {
        Some("lines") => "normalized source lines",
        Some("formulas") => "visible formulas",
        _ => "text fields at document paths",
    };
    let noun = if data["total"] == 1 {
        "change"
    } else {
        "changes"
    };
    let mut out = format!("{} {noun} in {basis}", data["total"]);
    if data["truncated"] == true {
        let _ = write!(out, " (showing {})", data["count"]);
    }
    if data["byteEqual"] == false && data["equal"] == true {
        out.push_str("\nSource bytes differ. Check encoding and line endings.");
    }
    for entry in data["changes"].as_array().into_iter().flatten() {
        if let (Some(path), Some(field)) = (entry["path"].as_str(), entry["field"].as_str()) {
            let _ = write!(out, "\n{path} {field}");
        } else {
            let _ = write!(
                out,
                "\n@@ -{},{} +{},{} @@",
                entry["beforeLine"], entry["beforeLines"], entry["afterLine"], entry["afterLines"]
            );
        }
        for (marker, key, lines) in [
            ("\n- ", "before", "beforeLines"),
            ("\n+ ", "after", "afterLines"),
        ] {
            if let Some(value) = entry[key].as_str() {
                if entry[lines] == 0 {
                    continue;
                }
                out.push_str(marker);
                if let Some((end, _)) = value.char_indices().nth(PREVIEW_CHARS) {
                    find::write_preview(&mut out, &value[..end]);
                    out.push('…');
                } else {
                    find::write_preview(&mut out, value);
                }
            }
        }
    }
    out
}
