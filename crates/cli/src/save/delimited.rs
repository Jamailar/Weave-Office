//! A CSV is often the source of record for identifiers and amounts. Exporting
//! the entire sheet as displayed would rewrite 00123 as 123 or 3.00 as 3 even
//! if the only edit was to another cell. Keep the original spelling of each
//! untouched field and render just the changes through the spreadsheet engine.

use super::{CliError, DiskVersion, Doc, Path, PathBuf, Target, changed, checked_target};
use gridcraft_engine::{
    DocState, Session, Trust,
    core::{CellRef, MAX_COLS, MAX_ROWS, Value},
    display, io,
    model::{Sheet, Workbook},
};
use gridcraft_xlsx::{CsvOptions, MAX_CSV_BYTES};
use std::sync::Arc;
use weave_text_format::{Format, LineEnding, TextEncoding};

mod export;
pub(super) use export::write_export;

pub(crate) fn is_delimited(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("tsv"))
}

pub(crate) struct Edit<'a> {
    path: &'a Path,
    copy: Option<Target<'a>>,
    version: DiskVersion,
    bytes: Vec<u8>,
    uid: u64,
    before: Arc<Workbook>,
}

fn unsupported(why: &str) -> CliError {
    CliError::new("unsupported_format", why)
        .suggest("use --out copy.xlsx to save a separate workbook, or convert the input to UTF-8")
}

impl<'a> Edit<'a> {
    pub(crate) fn open(
        path: &'a Path,
        copy: Option<Target<'a>>,
        csv_as_text: bool,
    ) -> Result<(Doc, Self), CliError> {
        let name = path.to_string_lossy();
        if path.metadata()?.len() > MAX_CSV_BYTES as u64 {
            return Err(too_large());
        }
        let version = super::snapshot(path)?;
        let bytes = io::read_file(&name).map_err(|e| CliError::new("io", e.to_string()))?;
        if DiskVersion::from_bytes(version.path(), &bytes) != version {
            return Err(changed(path));
        }
        if bytes.len() > MAX_CSV_BYTES {
            return Err(too_large());
        }
        if !bytes.is_empty() && gridcraft_xlsx::sniff(&bytes) != gridcraft_xlsx::Format::Csv {
            return Err(unsupported("expected a delimited text file"));
        }
        let (mut wb, _) = io::open_bytes_with(&name, &bytes, None, csv_as_text)
            .map_err(|e| CliError::new("open_failed", e.to_string()))?;
        wb.source_dir = io::source_dir(&name);
        wb.source_path = io::source_path(&name);
        let title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let doc = DocState::new(wb, Some(name.into_owned()), title, Trust::FromFile);
        let edit = Self {
            path,
            copy,
            version,
            bytes,
            uid: doc.uid,
            before: doc.saved.clone(),
        };
        let mut session = Session::new();
        session.add_document(doc);
        Ok((Doc::Sheet(Box::new(session)), edit))
    }

    pub(crate) fn publish(self, doc: &Doc) -> Result<PathBuf, CliError> {
        let current = match doc {
            Doc::Sheet(session) => session.active().filter(|d| d.uid == self.uid),
            _ => None,
        }
        .ok_or_else(|| {
            CliError::new(
                "invalid_params",
                "the active workbook changed during the edit",
            )
        })?;
        let target = match self.copy {
            Some(copy) => copy,
            None => checked_target(self.path, true, Some(self.version))?,
        };
        let path = target.requested().to_owned();
        let bytes = render(&self.bytes, &self.before, &current.wb)?;
        target.publish(|staged| Ok(std::fs::write(staged, bytes)?))?;
        Ok(path)
    }
}

fn too_large() -> CliError {
    CliError::new(
        "range_too_large",
        "CSV or TSV exceeds the sheet dimensions or 512 MiB output limit",
    )
}

/// Return the field spelling, including quotes, and the exact separator.
/// Only a quote at the beginning of a field opens a quoted field. Quoted
/// newlines and doubled quotes never terminate a field.
fn field<'a>(input: &mut &'a str, delimiter: u8) -> Result<(&'a str, &'a str), CliError> {
    let bytes = input.as_bytes();
    let mut end = 0;
    if bytes.first() == Some(&b'"') {
        end = 1;
        loop {
            let Some(n) = bytes[end..].iter().position(|&b| b == b'"') else {
                return Err(unsupported("unterminated quoted field"));
            };
            end += n + 1;
            if bytes.get(end) != Some(&b'"') {
                break;
            }
            end += 1;
        }
    }
    while let Some(&b) = bytes.get(end) {
        if b == delimiter || matches!(b, b'\n' | b'\r') {
            break;
        }
        end += 1;
    }
    let len = match bytes.get(end) {
        Some(b'\r') if bytes.get(end + 1) == Some(&b'\n') => 2,
        Some(_) => 1,
        None => 0,
    };
    let (text, rest) = input.split_at(end);
    let (separator, rest) = rest.split_at(len);
    *input = rest;
    Ok((text, separator))
}

fn append(out: &mut String, s: &str) -> Result<(), CliError> {
    if out.len().saturating_add(s.len()) > MAX_CSV_BYTES {
        return Err(too_large());
    }
    out.push_str(s);
    Ok(())
}

enum Quoting {
    /// Retain quotes and avoid changing the detected dialect on reopen.
    Edit(bool),
    /// Match explicit Save As exports, including minimal quoting.
    Export(char),
}

fn write_value(
    out: &mut String,
    wb: &Workbook,
    sheet: &Sheet,
    c: CellRef,
    quoting: Quoting,
) -> Result<(), CliError> {
    let format = wb.styles.get(sheet.style_id(c)).num_fmt.as_str();
    let value = match sheet.value_ref(c) {
        Some(Value::Number(n)) if n.is_finite() && format.eq_ignore_ascii_case("General") => {
            n.to_string()
        }
        _ => display::value_text(wb, sheet, c),
    };
    let quoted = match quoting {
        Quoting::Edit(keep) => {
            keep || value.contains([',', ';', '\t', '\n', '\r', '"'])
                || value.starts_with('\u{feff}')
        }
        Quoting::Export(delimiter) => value.contains([delimiter, '\r', '\n', '"']),
    };
    if !quoted {
        return append(out, &value);
    }
    append(out, "\"")?;
    for chunk in value.split_inclusive('"') {
        append(out, chunk)?;
        if chunk.ends_with('"') {
            append(out, "\"")?;
        }
    }
    append(out, "\"")
}

fn unchanged(before: &Workbook, old: &Sheet, wb: &Workbook, sheet: &Sheet, c: CellRef) -> bool {
    if sheet.cell(c).is_some_and(|cell| cell.formula.is_some())
        || old.value_ref(c) != sheet.value_ref(c)
    {
        return false;
    }
    let a = old.style_id(c);
    let b = sheet.style_id(c);
    a == b || before.styles.get(a).num_fmt == wb.styles.get(b).num_fmt
}

fn render(bytes: &[u8], before: &Workbook, wb: &Workbook) -> Result<Vec<u8>, CliError> {
    let ([old], [sheet]) = (before.sheets.as_slice(), wb.sheets.as_slice()) else {
        return Err(unsupported("a delimited file can hold only one sheet"));
    };
    let (text, encoding, bom) = weave_text_format::decode_raw(bytes)
        .map_err(|_| unsupported("invalid text encoding in the input"))?;
    if matches!(encoding, TextEncoding::Legacy(_)) {
        return Err(unsupported(
            "cannot safely rewrite an unmarked legacy CSV or TSV",
        ));
    }
    // A TSV always uses tabs. A CSV remembers the actual delimiter chosen
    // by GridCraft on open, which can also be a semicolon or tab.
    let delim = before.csv_delimiter.unwrap_or(b'\t');
    let mut input = text.as_ref();
    let mut out = String::with_capacity(input.len().min(MAX_CSV_BYTES));
    let mut row = 0;
    let mut first_ending = None;
    let mut next = sheet
        .used_range()
        .into_iter()
        .flat_map(|range| crate::view::sheet::populated(sheet, range))
        .peekable();
    while !input.is_empty() || next.peek().is_some() {
        if row >= MAX_ROWS {
            return Err(too_large());
        }
        let start = out.len();
        let mut col = 0;
        let mut ending = "";
        if !input.is_empty() {
            loop {
                if col >= MAX_COLS {
                    return Err(too_large());
                }
                let c = CellRef::new(row, col);
                let (raw, separator) = field(&mut input, delim)?;
                if unchanged(before, old, wb, sheet, c) {
                    append(&mut out, raw)?;
                } else {
                    write_value(&mut out, wb, sheet, c, Quoting::Edit(raw.starts_with('"')))?;
                }
                if next.peek() == Some(&c) {
                    next.next();
                }
                col += 1;
                if separator.as_bytes().first() != Some(&delim) {
                    ending = separator;
                    if !ending.is_empty() {
                        first_ending.get_or_insert(ending);
                    }
                    break;
                }
                append(&mut out, separator)?;
            }
        }
        // Extend just the affected rows. Never visit the entire rectangle
        // between A1 and a distant value, even at XFD1048576.
        while let Some(c) = next.next_if(|c| c.row == row) {
            let count = (c.col + 1).saturating_sub(col.max(1));
            if out.len().saturating_add(count as usize) > MAX_CSV_BYTES {
                return Err(too_large());
            }
            out.extend(std::iter::repeat_n(delim as char, count as usize));
            write_value(&mut out, wb, sheet, c, Quoting::Edit(false))?;
            col = c.col + 1;
        }
        if ending.is_empty()
            && (next.peek().is_some() || text.is_empty() || text.ends_with(['\r', '\n']))
        {
            ending = first_ending.unwrap_or("\r\n");
        }
        if out.len() == start && (ending.is_empty() || (ending == "\n" && out.ends_with('\r'))) {
            // Preserve a final cleared record and keep adjacent CR and LF
            // separators from collapsing into a single CRLF.
            append(&mut out, "\"\"")?;
        }
        if col == 1
            && out.len() > start
            && before.csv_delimiter.is_some_and(|d| d != b',')
            && old.value_ref(CellRef::new(row, 0)).is_none()
            && sheet.value_ref(CellRef::new(row, 0)).is_some()
        {
            // A new nonblank row must supply delimiter evidence too, or a
            // semicolon/tab CSV is reinterpreted as comma on the next open.
            append(&mut out, if delim == b';' { ";" } else { "\t" })?;
        }
        append(&mut out, ending)?;
        row += 1;
    }
    if before.csv_delimiter.is_some() && !out.is_empty() {
        // The reader samples the first 64 Ki characters. Ask the same
        // reader to verify the dialect before replacing the original.
        let end = out
            .char_indices()
            .nth(64 * 1024)
            .map_or(out.len(), |(i, _)| i);
        let options = CsvOptions {
            delimiter: 0,
            parse_values: false,
            ..Default::default()
        };
        let check = gridcraft_xlsx::read_csv(&out.as_bytes()[..end], &options)
            .map_err(|_| unsupported("cannot verify the CSV delimiter"))?;
        if check.csv_delimiter != before.csv_delimiter {
            return Err(unsupported(
                "the edit would change how the CSV delimiter is detected",
            ));
        }
    }
    let encoded = if encoding == TextEncoding::Utf8 && !bom {
        out.into_bytes()
    } else {
        weave_text_format::encode(
            &out,
            Format {
                encoding,
                bom,
                line_ending: LineEnding::Lf,
            },
        )
        .map_err(|_| unsupported("cannot preserve the text encoding"))?
    };
    if encoded.len() > MAX_CSV_BYTES {
        return Err(too_large());
    }
    Ok(encoded)
}
