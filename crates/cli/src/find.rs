//! Read-only literal search over addressable fields. Keep paths compatible with
//! `get` and avoid building a complete outline, TSV rectangle or slide dump.

use super::{CliError, Doc, Kind, Opts, Reply, open, view};
use crate::content::{Hit, Location, PdfText, Scanner};
use serde_json::{Value, json};
use std::fmt::Write;
use std::io::Read;
use std::ops::ControlFlow;
use std::path::Path;

pub(super) const MAX_LIMIT: usize = 10_000;
pub(super) const HELP: &str = "\
weave-office find <file> <query> [--match-case] [--whole-word] [--limit N] [--json]
  Search literal text, ignoring case by default. Document paths work with get.
  Quoted phrases stay within one field. Use -- before a query starting with --.
  --whole-word   Reject adjacent letters, numbers and underscores.
  --limit N      Show 1 to 10000 matches (default 100). An extra hit sets truncated.
  --formulas     Search available spreadsheet formulas (including the leading =)
                 instead of displayed cells. Hidden formulas stay hidden.
  --csv-as-text  Preserve CSV/TSV fields as text when opening the input.
  --source       Search a text file directly (64 MiB max), including markup,
                 code, comments and original line breaks. Returns / and field
                 source. Offsets use decoded UTF-8 without a byte-order mark.

Fields include document paragraphs and direct table cell paragraphs, cells on
visible worksheets, slide text, groups, tables, speaker notes and PDF text layers.
Line and column are 1-based within the field. Columns count Unicode characters.
startByte and endByte are 0-based UTF-8 offsets in that field, end excluded.
previewStartByte and previewEndByte mark the visible match in the short preview.
No matches is a successful search. JSON count is the number of results returned.

Examples:
  weave-office find report.docx 'unit cost' --whole-word
  weave-office find budget.xlsx SUM --formulas --limit 10 --json
  weave-office find src/main.rs 'pub fn' --source --json
  weave-office find notes.pdf -- --draft
";

pub(super) fn command(o: &Opts) -> Result<Reply, CliError> {
    let file = o.arg(1, "file")?;
    let query = o.arg(2, "search text")?;
    o.no_more(3)?;
    if query.is_empty() {
        return Err(CliError::usage("find needs nonempty search text"));
    }
    let limit = o.limit.unwrap_or(100);
    let mut scanner = Scanner::new(query, o.match_case, o.whole_word, limit);
    let (kind, truncated, format) = if o.source {
        let (flow, encoding, bom) = source(&mut scanner, Path::new(file), o)?;
        ("source", flow.is_break(), Some((encoding, bom)))
    } else {
        if o.formulas && Kind::from_path(Path::new(file))? != Kind::Sheet {
            return Err(CliError::usage("--formulas needs a spreadsheet"));
        }
        let doc = open(o, 1)?;
        let kind = doc.kind();
        let flow = match kind {
            Kind::Word => scanner.word(view::word::blocks(&doc)?),
            Kind::Sheet => scanner.sheet(view::sheet::workbook(&doc)?, o.formulas),
            Kind::Slides => scanner.slides(view::slides::deck(&doc)?),
            Kind::Pdf => pdf(&mut scanner, &doc)?,
        };
        (kind.name(), flow.is_break(), None)
    };
    let matches = scanner.into_matches();
    let mut reply = if o.json {
        let mut data = json!({
            "kind": kind, "limit": limit, "count": matches.len(), "truncated": truncated,
        });
        if let Some((encoding, bom)) = format {
            data["encoding"] = json!(encoding);
            data["bom"] = json!(bom);
        }
        data["matches"] = Value::Array(matches.into_iter().map(describe).collect());
        Reply::data(data)
    } else {
        let mut output = String::new();
        for hit in matches {
            let (path, field) = address(&hit.location);
            let _ = write!(output, "{path}\t{field}\t{}:{}\t", hit.line, hit.column);
            write_preview(&mut output, &hit.preview);
            output.push('\n');
        }
        Reply::text(Value::Null, output)
    };
    if truncated {
        reply = reply.note(format!("showing the first {limit} matches"));
    }
    Ok(reply)
}

fn source(
    scanner: &mut Scanner<'_>,
    path: &Path,
    o: &Opts,
) -> Result<(ControlFlow<()>, &'static str, bool), CliError> {
    use weave_text_format::{MAX_BYTES, decode_raw};
    let bytes = read_source(path, o, MAX_BYTES)?;
    let (text, encoding, bom) = decode_raw(&bytes)
        .map_err(|_| CliError::new("format", "could not decode the source file without loss"))?;
    Ok((scanner.source(&text), encoding.label(), bom))
}

pub(super) fn read_source(path: &Path, o: &Opts, max: usize) -> Result<Vec<u8>, CliError> {
    use weave_text_format::looks_like_text;
    if o.formulas || o.csv_as_text || o.password.is_some() {
        return Err(CliError::usage(
            "--source cannot be combined with --formulas, --csv-as-text or --password",
        ));
    }
    if !weave_workspace::DocumentKind::PlainText.can_save_to(path) {
        return Err(CliError::usage("--source needs a text file"));
    }
    let io = |e: std::io::Error| {
        let code = if e.kind() == std::io::ErrorKind::NotFound {
            "not_found"
        } else {
            "io"
        };
        CliError::new(code, format!("{}: {e}", path.display()))
    };
    let meta = path.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(CliError::usage("--source needs a regular file"));
    }
    let too_large = || {
        CliError::new(
            "too_large",
            format!("--source accepts up to {} MiB", max >> 20),
        )
    };
    if meta.len() > max as u64 {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    std::fs::File::open(path)
        .map_err(io)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(io)?;
    if bytes.len() > max {
        return Err(too_large());
    }
    if !looks_like_text(&bytes) || bytes.starts_with(b"%PDF-") {
        return Err(CliError::new("format", "expected a text source file"));
    }
    Ok(bytes)
}

fn pdf(scanner: &mut Scanner<'_>, doc: &Doc) -> Result<ControlFlow<()>, CliError> {
    PdfText::new(doc.pdf_document()?)
        .map_err(|e| CliError::new("permission_denied", e))?
        .scan(scanner)
        .map_err(|e| CliError::new("engine", e))
}

pub(super) fn address(location: &Location) -> (String, std::borrow::Cow<'static, str>) {
    match location {
        Location::Source => ("/".into(), "source".into()),
        Location::Paragraph { ordinal, .. } => (format!("/body/p[{}]", ordinal + 1), "text".into()),
        Location::Table {
            ordinal,
            row,
            cell,
            paragraph,
            ..
        } => (
            format!(
                "/body/table[{}]/row[{}]/cell[{}]/p[{}]",
                ordinal + 1,
                row + 1,
                cell + 1,
                paragraph + 1
            ),
            "text".into(),
        ),
        Location::Cell {
            sheet,
            cell,
            formula,
        } => (
            format!("/sheet[{}]/{cell}", sheet + 1),
            (if *formula { "formula" } else { "text" }).into(),
        ),
        Location::Shape {
            slide,
            shape,
            field,
        } => (
            format!("/slide[{}]/shape[{}]", slide + 1, shape + 1),
            field.to_string().into(),
        ),
        Location::Notes { slide } => (format!("/slide[{}]", slide + 1), "notes".into()),
        Location::Page { page } => (format!("/page[{}]", page + 1), "text".into()),
    }
}

fn describe(hit: Hit) -> Value {
    let (path, field) = address(&hit.location);
    json!({
        "path": path, "field": field, "line": hit.line, "column": hit.column,
        "startByte": hit.range.start, "endByte": hit.range.end, "preview": hit.preview,
        "previewStartByte": hit.preview_match.start, "previewEndByte": hit.preview_match.end,
    })
}

/// Each text result stays on one terminal line, even with multiline cells.
pub(super) fn write_preview(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => out.extend(c.escape_unicode()),
            _ if c.is_control() => out.extend(c.escape_unicode()),
            _ => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_output_cannot_add_records_or_control_the_terminal() {
        let mut s = String::new();
        write_preview(&mut s, "内容\n\t\r\\\u{1b}[0m\u{202e}\u{2028}end");
        assert_eq!(s, r"内容\n\t\r\\\u{1b}[0m\u{202e}\u{2028}end");
        assert!(!s.chars().any(char::is_control));
    }
}
