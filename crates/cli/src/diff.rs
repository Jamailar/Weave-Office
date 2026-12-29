//! Read-only source-line or document-field comparisons. A matching field
//! report makes no claim about formatting, layout, images or file bytes.
use super::{CliError, Kind, Opts, Reply, find, open, view};
use crate::content::{Location, PdfText, Visit};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::HashMap, fmt::Write, ops::ControlFlow, path::Path};
use weave_text_format::diff::{MAX_BYTES, MAX_LINES, compare, lines};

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
    let changes: Vec<_> = ranges
        .iter()
        .take(limit)
        .map(|range| {
            json!({
                "op": operation(range.local.is_empty(), range.disk.is_empty()),
                "beforeLine": range.local.start + 1,
                "beforeLines": range.local.len(),
                "before": left[range.local.clone()].concat(),
                "afterLine": range.disk.start + 1,
                "afterLines": range.disk.len(),
                "after": right[range.disk.clone()].concat(),
            })
        })
        .collect();
    Ok(json!({
        "kind": "source", "mode": "lines", "total": ranges.len(), "changes": changes,
        "byteEqual": a == b, "beforeFormat": before_format, "afterFormat": after_format,
    }))
}

type Address = (String, Cow<'static, str>);

#[derive(Default)]
struct Fields {
    items: Vec<(Address, String)>,
    bytes: usize,
}

impl Visit for Fields {
    fn field(&mut self, text: &str, location: impl Fn() -> Location) -> ControlFlow<()> {
        if self.items.len() >= MAX_LINES || text.len() > MAX_BYTES - self.bytes {
            return ControlFlow::Break(());
        }
        self.bytes += text.len();
        self.items
            .push((find::address(&location()), text.to_owned()));
        ControlFlow::Continue(())
    }
}

fn collect(o: &Opts, at: usize) -> Result<Fields, CliError> {
    let doc = open(o, at)?;
    let mut data = Fields::default();
    let flow = match doc.kind() {
        Kind::Word => data.visit_word(view::word::blocks(&doc)?),
        Kind::Sheet => data.visit_sheet(view::sheet::workbook(&doc)?, o.formulas),
        Kind::Slides => data.visit_slides(view::slides::deck(&doc)?),
        Kind::Pdf => {
            PdfText::new(doc.pdf_document()?)
                .map_err(|e| CliError::new("permission_denied", e))?
                .for_each_page(|page, text| {
                    if data.field(text, || Location::Page { page }).is_break() {
                        return Err(too_large());
                    }
                    Ok(())
                })?;
            ControlFlow::Continue(())
        }
    };
    if flow.is_break() {
        Err(too_large())
    } else {
        Ok(data)
    }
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
    let mut pending: HashMap<_, _> = right
        .items
        .iter()
        .map(|(key, s)| (key, s.as_str()))
        .collect();
    let mut total = 0usize;
    let mut changes = Vec::new();
    let mut record = |(path, field): &Address, before: Option<&str>, after: Option<&str>| {
        if before == after {
            return;
        }
        total += 1;
        if changes.len() < limit {
            changes.push(json!({
                "op": operation(before.is_none(), after.is_none()),
                "path": path, "field": field, "before": before, "after": after,
            }));
        }
    };
    for (key, s) in &left.items {
        record(key, Some(s), pending.remove(key));
    }
    for (key, s) in &right.items {
        if pending.contains_key(key) {
            record(key, None, Some(s));
        }
    }
    Ok(json!({
        "kind": kind.name(), "mode": if o.formulas { "formulas" } else { "fields" },
        "total": total, "changes": changes,
    }))
}

fn describe(data: &Value) -> String {
    let basis = match data["mode"].as_str() {
        Some("lines") => "normalized source lines",
        Some("formulas") => "visible formulas",
        _ => "text fields at document paths",
    };
    let mut out = format!("{} changes in {basis}", data["total"]);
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
        for (marker, key) in [("\n- ", "before"), ("\n+ ", "after")] {
            if let Some(value) = entry[key].as_str() {
                if entry[format!("{key}Lines")] == 0 {
                    continue;
                }
                out.push_str(marker);
                if let Some((end, _)) = value.char_indices().nth(240) {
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
