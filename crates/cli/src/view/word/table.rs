//! A table path counts the actual cells stored in a row, just like the
//! `cells` array returned by get /body/table[N]. Grid columns can differ
//! because of merged cells or omitted columns at the start of the row.

use super::{
    CliError, Doc, Lookup, Step, Value, bad_path, describe, json, out_of_range, resolve_with,
};
use wordcraft_doc::{Cell, Path, Table, props::VMerge};

struct Row<'a> {
    table: &'a Table,
    block: usize,
    row: usize,
    path: String,
}

impl<'a> Row<'a> {
    fn resolve(
        doc: &'a Doc,
        path: &str,
        steps: &[Step],
        lookup: Option<&mut Lookup>,
    ) -> Result<Self, CliError> {
        let [_, _, row, ..] = steps else {
            return Err(bad_path(path, "use /body/table[N]/row[R]/cell[C]"));
        };
        let target = resolve_with(doc, path, &steps[..2], lookup)?;
        let table = target
            .block
            .as_table()
            .ok_or_else(|| bad_path(path, "only a table has rows"))?;
        let n = crate::view::numbered(path, std::slice::from_ref(row), "row", table.rows.len())?;
        Ok(Self {
            table,
            block: target.index,
            row: n - 1,
            path: format!("/body/{}[{}]/row[{n}]", target.kind, target.ordinal),
        })
    }

    fn cells(&self) -> &'a [Cell] {
        &self.table.rows[self.row].cells
    }

    fn cell(&self, path: &str, step: &Step) -> Result<(usize, &'a Cell), CliError> {
        let cells = self.cells();
        let n = crate::view::numbered(path, std::slice::from_ref(step), "cell", cells.len())?;
        Ok((n - 1, &cells[n - 1]))
    }

    fn describe_cell(&self, index: usize, cell: &Cell, details: bool) -> Value {
        let path = format!("{}/cell[{}]", self.path, index + 1);
        let mut result = json!({
            "type":"cell",
            "path": path,
            "gridColumn": self.table.grid_col(self.row, index) + 1,
            "span": cell.span(),
            "verticalMerge": cell.props.vmerge,
            "text": text(cell),
        });
        if details {
            let mut paragraphs = Vec::new();
            for (i, block) in cell.blocks.iter().enumerate() {
                if block.as_para().is_some() {
                    let mut para = describe(i, block);
                    para["path"] = Value::String(format!("{path}/p[{}]", paragraphs.len() + 1));
                    paragraphs.push(para);
                }
            }
            result["nestedTables"] = json!(cell.blocks.len() - paragraphs.len());
            result["paragraphs"] = Value::Array(paragraphs);
        }
        result
    }
}

pub(super) fn text(cell: &Cell) -> String {
    let mut text = String::new();
    for (i, p) in cell.blocks.iter().filter_map(|b| b.as_para()).enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.push_str(&p.plain_text());
    }
    text
}

// Cell blocks can include nested tables. Only direct paragraphs count
// towards p[N], and the engine needs their original block indices.
fn paragraph(cell: &Cell, path: &str, step: &Step) -> Result<(usize, usize), CliError> {
    let n = step
        .index
        .filter(|_| matches!(step.name.as_str(), "p" | "paragraph"))
        .ok_or_else(|| bad_path(path, "name a paragraph in the cell as /p[N]"))?;
    let mut count = 0;
    for (i, block) in cell.blocks.iter().enumerate() {
        if block.as_para().is_some() {
            count += 1;
            if count == n {
                return Ok((i, n));
            }
        }
    }
    Err(out_of_range("paragraph", n, count))
}

pub(super) fn get(
    doc: &Doc,
    path: &str,
    steps: &[Step],
    lookup: Option<&mut Lookup>,
) -> Result<Value, CliError> {
    let row = Row::resolve(doc, path, steps, lookup)?;
    match &steps[3..] {
        [] => {
            let mut result = json!({"type":"row", "path":row.path});
            result["cells"] = Value::Array(
                row.cells()
                    .iter()
                    .enumerate()
                    .map(|(i, c)| row.describe_cell(i, c, false))
                    .collect(),
            );
            Ok(result)
        }
        [step] => {
            let (index, cell) = row.cell(path, step)?;
            Ok(row.describe_cell(index, cell, true))
        }
        [step, p] => {
            let (index, cell) = row.cell(path, step)?;
            let (i, n) = paragraph(cell, path, p)?;
            let mut node = describe(i, &cell.blocks[i]);
            node["path"] = Value::String(format!("{}/cell[{}]/p[{n}]", row.path, index + 1));
            Ok(node)
        }
        _ => Err(bad_path(path, "use /body/table[N]/row[R]/cell[C]/p[P]")),
    }
}

pub(crate) fn edit_path(doc: &Doc, path: &str, steps: &[Step]) -> Result<Path, CliError> {
    let row = Row::resolve(doc, path, steps, None)?;
    let [step, tail @ ..] = &steps[3..] else {
        return Err(bad_path(path, "name a cell in the row as /cell[C]"));
    };
    let (index, cell) = row.cell(path, step)?;
    if cell.props.vmerge == VMerge::Continue {
        return Err(bad_path(
            path,
            "edit the first row of the vertically merged cell",
        ));
    }
    let block = match tail {
        [] if cell.blocks.len() == 1 && cell.blocks[0].as_para().is_some() => 0,
        [] => {
            return Err(bad_path(
                path,
                "use /p[N] to choose a paragraph in a cell with multiple blocks",
            ));
        }
        [p] => paragraph(cell, path, p)?.0,
        _ => return Err(bad_path(path, "use /body/table[N]/row[R]/cell[C]/p[P]")),
    };
    Ok(Path(vec![
        row.block as u32,
        row.row as u32,
        index as u32,
        block as u32,
    ]))
}
