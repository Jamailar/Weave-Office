//! Review source edits against a common ancestor. Only an explicit --out
//! requests publication and existing files are never eligible destinations.
use super::{CliError, Opts, Reply, diff, find, save};
use serde_json::{Value, json};
use std::{fmt::Write, path::Path};
use weave_text_format::{
    Format, MixedLines, decode_source,
    diff::MAX_BYTES,
    encode_with_lines,
    merge::{Kind, Plan},
};
use weave_workspace::DiskVersion;

pub(super) const HELP: &str = "\
weave-office merge <base> <local> <other> [--out NEW] [--dry-run] [--limit N] [--json]
  Compare two edited copies of a common original. Text and markup only.
  CSV and TSV are treated as source lines. Each input is limited to 4 MiB
  and 100000 lines. This command cannot merge Office or PDF documents.

  With no --out, report edits and conflicts without writing. A preview exits
  0 even with conflicts. Check data.clean and data.conflicts in JSON.
  Line numbers are 1-based. Zero lines means an insertion point. Previews
  use LF, preserve a missing final newline, and show identical changes once.

  --out NEW   Write a new file only if every change is unambiguous. Preserve
              the local encoding, BOM and retained line endings. Never insert
              conflict markers. Overlaps, including a touching insertion,
              can require manual review (merge_conflict, exit status 1).
  --dry-run   With --out, check the output path and encoding without writing.
  --limit N   Report 1 to 10000 edits (default 100). The limit never affects
              conflict detection or the result written to the new path.

Examples:
  weave-office merge original.md my-draft.md review.md --json
  weave-office merge original.md my-draft.md review.md --out merged.md
";

struct Revision<'a> {
    path: &'a Path,
    version: DiskVersion,
}

impl Revision<'_> {
    fn check(&self) -> Result<(), CliError> {
        if self
            .path
            .canonicalize()
            .is_ok_and(|p| p == self.version.path())
            && self.version.snapshot(MAX_BYTES).is_ok()
        {
            Ok(())
        } else {
            Err(CliError::new(
                "file_changed",
                format!(
                    "{} changed or became unreadable during the merge",
                    self.path.display()
                ),
            )
            .suggest("review all three inputs again before creating a copy"))
        }
    }
}

struct Source<'a> {
    revision: Revision<'a>,
    text: String,
    bytes: Vec<u8>,
    format: Format,
    mixed: Option<MixedLines>,
}

impl<'a> Source<'a> {
    fn read(path: &'a Path) -> Result<Self, CliError> {
        let (version, bytes) = find::source_revision(path, MAX_BYTES)?;
        let invalid =
            || CliError::new("format", format!("{}: expected plain text", path.display()));
        let (text, format, mixed) = decode_source(&bytes).map_err(|_| invalid())?;
        if text.contains('\0') {
            return Err(invalid());
        }
        Ok(Self {
            revision: Revision { path, version },
            text,
            bytes,
            format,
            mixed,
        })
    }
}

pub(super) fn command(o: &Opts) -> Result<Reply, CliError> {
    let paths = [
        Path::new(o.arg(1, "common original")?),
        Path::new(o.arg(2, "local file")?),
        Path::new(o.arg(3, "other file")?),
    ];
    o.no_more(4)?;
    if paths
        .into_iter()
        .chain(o.out.as_deref())
        .any(|p| diff::model(p).is_some() && !save::delimited::is_delimited(p))
    {
        return Err(CliError::usage(
            "merge needs text inputs and a text destination",
        ));
    }
    let Source {
        text: base,
        revision: a,
        ..
    } = Source::read(paths[0])?;
    let Source {
        text: local,
        revision: b,
        format,
        mixed,
        bytes,
    } = Source::read(paths[1])?;
    let Source {
        text: other,
        revision: c,
        ..
    } = Source::read(paths[2])?;
    let plan = Plan::new(base, local, other).ok_or_else(|| {
        CliError::new(
            "too_large",
            "merge accepts at most 4 MiB of text and 100000 lines per input",
        )
    })?;
    let mut data = report(&plan, o.limit.unwrap_or(100), o.json);
    data["encoding"] = json!(format.encoding.label());
    data["bom"] = json!(format.bom);
    data["written"] = json!(false);
    if let Some(path) = o.out.as_deref() {
        if plan.unresolved() > 0 {
            let mut error = CliError::new(
                "merge_conflict",
                format!(
                    "{} unresolved conflicts. No copy was created",
                    plan.unresolved()
                ),
            )
            .suggest("omit --out to review both versions of each change");
            if o.json {
                error.details = Some(data);
            }
            return Err(error);
        }
        // Preserve even noncanonical legacy bytes when nothing needs to
        // change in the local copy.
        let result = if plan.regions().iter().any(|r| r.kind == Kind::Disk) {
            let (text, lines) = plan
                .resolve(mixed.as_ref(), format.line_ending)
                .ok_or_else(|| {
                    CliError::new("format", "could not preserve the local line endings")
                })?;
            let output =
                encode_with_lines(&text, format, lines.as_ref()).map_err(|_| encoding_error())?;
            if !decode_source(&output).is_ok_and(|(decoded, _, _)| decoded == text) {
                return Err(encoding_error());
            }
            output
        } else {
            bytes
        };
        save::create_merged(path, &result, o.dry_run, || {
            a.check()?;
            b.check()?;
            c.check()
        })?;
        data["output"] = json!(path);
        data["dry_run"] = json!(o.dry_run);
        data["written"] = json!(!o.dry_run);
        data["outputBytes"] = json!(result.len());
    }
    Ok(if o.json {
        Reply::data(data)
    } else {
        Reply::text(Value::Null, describe(&data))
    })
}

fn encoding_error() -> CliError {
    CliError::new(
        "encoding",
        "the merged text cannot be reopened exactly in the local encoding",
    )
    .suggest("save the local file as UTF-8 and check the merge again")
}

const PREVIEW: usize = 180;

fn report(plan: &Plan, limit: usize, full: bool) -> Value {
    let total = plan.regions().len();
    let changes: Vec<_> = plan
        .regions()
        .iter()
        .enumerate()
        .take(limit)
        .map(|(i, region)| {
            let kind = match region.kind {
                Kind::Local => "local",
                Kind::Disk => "other",
                Kind::Identical => "identical",
                Kind::Conflict => "conflict",
            };
            let mut change = json!({"kind":kind});
            let parts = plan.parts(i).unwrap();
            for (key, range, text) in [
                ("base", &region.base, parts[0]),
                ("local", &region.local, parts[1]),
                ("other", &region.disk, parts[2]),
            ] {
                let content = if full {
                    text.to_owned()
                } else {
                    text.chars().take(PREVIEW + 1).collect()
                };
                change[key] = json!({"line":range.start+1,"lines":range.len(),"text":content});
            }
            change
        })
        .collect();
    json!({
        "kind":"source","mode":"lines","total":total,"count":changes.len(),"limit":limit,
        "truncated":total>limit,"conflicts":plan.unresolved(),"clean":plan.unresolved()==0,
        "changes":changes
    })
}

fn describe(data: &Value) -> String {
    let mut out = format!(
        "Changes: {}. Conflicts: {}.",
        data["total"], data["conflicts"]
    );
    if data["truncated"] == true {
        let _ = write!(out, " Showing {}.", data["count"]);
    }
    for change in data["changes"].as_array().into_iter().flatten() {
        let _ = write!(
            out,
            "\n@@ {} @@",
            change["kind"].as_str().unwrap_or_default()
        );
        for side in ["base", "local", "other"] {
            let entry = &change[side];
            let _ = write!(out, "\n  {side} {},{}  ", entry["line"], entry["lines"]);
            let text = entry["text"].as_str().unwrap_or_default();
            if let Some((end, _)) = text.char_indices().nth(PREVIEW) {
                find::write_preview(&mut out, &text[..end]);
                out.push('…');
            } else {
                find::write_preview(&mut out, text);
            }
        }
    }
    if let Some(output) = data["output"].as_str() {
        out.push_str(if data["written"] == true {
            "\nCreated "
        } else {
            "\nDry run, no file created: "
        });
        find::write_preview(&mut out, output);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_stale_input_aborts_publication_after_output_sync_and_cleans_the_stage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("input.txt");
        let out = dir.path().join("result.txt");
        fs::write(&path, "first").unwrap();
        let review = Source::read(&path).unwrap().revision;
        review.check().unwrap();
        let e = save::create_merged(&out, b"copy", false, || {
            fs::write(&path, "other")?;
            review.check()
        })
        .unwrap_err();
        assert_eq!(e.code, "file_changed");
        assert_eq!(fs::read(&path).unwrap(), b"other");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn an_input_link_cannot_change_its_target_even_with_matching_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("alias.txt");
        let files = ["old.txt", "new.txt"].map(|f| dir.path().join(f));
        for file in &files {
            fs::write(file, "same").unwrap();
        }
        std::os::unix::fs::symlink(&files[0], &path).unwrap();
        let review = Source::read(&path).unwrap().revision;
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&files[1], &path).unwrap();
        assert_eq!(review.check().unwrap_err().code, "file_changed");
    }
}
