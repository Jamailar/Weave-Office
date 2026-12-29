//! Write a rectangular CSV or TSV directly into the staged file. Format
//! only stored values, formulas and dynamic-array results. Empty stretches
//! need only the delimiters, even when the last value is in column XFD.

use super::{
    CliError, MAX_COLS, MAX_CSV_BYTES, MAX_ROWS, Path, Quoting, Workbook, append, too_large,
    write_value,
};
use std::io::{BufWriter, Write};

pub(in crate::save) fn write_export(
    path: &Path,
    wb: &Workbook,
    tsv: bool,
) -> Result<usize, CliError> {
    let delimiter = if tsv {
        b'\t'
    } else {
        wb.csv_delimiter.filter(|&d| d != 0).unwrap_or(b',')
    };
    let mut output = BufWriter::with_capacity(128 * 1024, std::fs::File::create(path)?);
    let bytes = stream(wb, char::from(delimiter), &mut output)?;
    output.flush()?;
    Ok(bytes)
}

fn stream(wb: &Workbook, delimiter: char, output: &mut impl Write) -> Result<usize, CliError> {
    let Some(sheet) = wb.sheet(wb.active_sheet()) else {
        return Ok(0);
    };
    let Some(range) = sheet.used_range() else {
        return Ok(0);
    };
    let last = range.end;
    if last.row >= MAX_ROWS || last.col >= MAX_COLS {
        return Err(too_large());
    }
    // Do the preflight in 64 bits, including on 32-bit Windows.
    let width = delimiter.len_utf8();
    let minimum = (u64::from(last.row) + 1) * (u64::from(last.col) * width as u64 + 2);
    if minimum > MAX_CSV_BYTES as u64 {
        return Err(too_large());
    }
    let padding = delimiter.to_string().repeat(last.col as usize);
    let mut cells = crate::view::sheet::populated(sheet, range).peekable();
    let mut line = String::with_capacity(padding.len() + 2);
    let mut written = 0usize;
    for row in 0..=last.row {
        line.clear();
        let mut previous = 0;
        while let Some(c) = cells.next_if(|c| c.row == row) {
            let gap = (c.col - previous) as usize * width;
            append(&mut line, &padding[..gap])?;
            write_value(&mut line, wb, sheet, c, Quoting::Export(delimiter))?;
            previous = c.col;
        }
        append(&mut line, &padding[previous as usize * width..])?;
        append(&mut line, "\r\n")?;
        written += line.len();
        if written > MAX_CSV_BYTES {
            return Err(too_large());
        }
        output.write_all(line.as_bytes())?;
    }
    Ok(written)
}
