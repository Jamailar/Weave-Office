<p align="center">
  <b>English</b> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <img src="assets/social/social-preview.en.png" alt="Weave Office: one app for every document, built for AI agents" width="100%">
</p>

<h1 align="center">Weave Office</h1>

<p align="center">
  <b>One app for every document. Built for AI agents.</b><br>
  An open-source desktop office suite written in Rust: documents, spreadsheets, slides, PDF, Markdown, code and rich text,<br>
  opened, edited and saved in one row of file tabs. The same executable lets scripts and AI agents read a paragraph by path or list populated cells in a sparse worksheet. It checks batches before writing and looks for external changes before replacing a file.
</p>

<p align="center">
  <img alt="Rust 1.95" src="https://img.shields.io/badge/Rust-1.95-orange?logo=rust">
  <img alt="Windows, macOS and Linux" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey">
  <img alt="UI: egui" src="https://img.shields.io/badge/UI-egui-4b8bbe">
  <img alt="AI-friendly CLI" src="https://img.shields.io/badge/AI--friendly-CLI%20%2B%20JSON-7c5cff">
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <img alt="Status: in development" src="https://img.shields.io/badge/status-in%20development-yellow">
</p>

<p align="center">
  <a href="https://github.com/cfy114514/Weave-Office/releases/latest"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#command-line-for-ai-agents-and-scripts">Command line</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#project-layout">Layout</a> ·
  <a href="#documentation">Docs</a>
</p>

> [!NOTE]
> Weave Office is under active development and is not yet a day-to-day replacement for a mature office suite. Fidelity on complex documents, input methods and some advanced workflows are still being polished. See the [acceptance log](docs/acceptance.md) (Chinese) for current status and known issues.

The [latest release](https://github.com/cfy114514/Weave-Office/releases/latest) includes desktop packages, system requirements and SHA-256 checksums. On most Intel or AMD Windows PCs, choose the **Windows x64** installer. You can also extract the Windows x64 ZIP and launch `weave-office.exe` without installation. Windows builds are unsigned. The macOS apps use ad-hoc signatures and have not been notarized by Apple.

## Why Weave Office

Two things set it apart: it is **all-in-one**, and it is **AI-friendly**.

Most of us bounce between a word processor, a spreadsheet, a slide tool, a PDF reader, a Markdown notes app and a code editor every day, each with its own window, menus, settings and save logic. Weave Office puts them into **one real application**:

- **One row of file tabs.** A contract, a quote, a pitch deck, a PDF invoice, your notes and a config file sit side by side, and you can open several of the same kind. Switch away and back, and the caret, selection, scroll position, zoom, undo history and unsaved changes are all still there.
- **Search tabs and recent files** with `Ctrl+Shift+O` on Windows or Linux and `⇧⌘O` on macOS. Type part of a filename or folder, press Tab to change lists, then use ↑, ↓ and Enter. Esc returns to your edit. Open Tabs includes unsaved documents. Recent Files also works from the File menu and start page. Searching the list never scans a folder.
- **Search across open documents.** Press `Shift+Tab` in the tab finder to search content. Type a phrase, then use ↑, ↓ and Enter to jump to a paragraph, cell, slide, PDF page or line of source. Search starts in the active tab and includes unsaved changes in the document model. It lists up to 200 hits and never reads files from history.
- **Compare open drafts.** With a text, code, Markdown or HTML file active, right-click a second text tab and choose **Compare with Active Tab**. Unsaved edits are included. Use ← and → to step through changes, click a line number to edit that side, or press Esc to return. The viewer compares source text with normalized line breaks, up to 4 MiB and 100,000 lines per side.
- **Apply one change.** In the text comparison, the two columns scroll together vertically. Use Page Up, Page Down, Home or End for large changes. To update the active tab, choose **Use right side…** and check the filenames and line counts. Confirming replaces just the current group of lines on the left, including any text clipped from the preview. You can undo in one step. Both files stay untouched until you save. Comparisons opened from a save conflict are read-only.
- **Compare office documents.** Use the same tab menu on two Word documents, spreadsheets, presentations or PDFs of the same kind. Filter by added, modified or removed text. Click either side to go there, or choose a row with ↑ and ↓, a side with ← and →, then press Enter. Spreadsheets compare displayed text by sheet number and cell address. Choose **Formulas only** to catch different calculations with the same result. Hidden sheets and protected hidden formulas are excluded. Word paragraphs, table cells, slide objects, speaker notes and copyable PDF text are matched by position. Inserting a row or page can shift subsequent matches. The viewer skips formatting and images and accepts up to 4 MiB of text and 100,000 fields per document.
- **Manage local history.** Pin up to 16 files or remove individual entries. Settings → General lets you clear history or stop recording recent files and closed tabs. Both choices keep your pins and all files on disk. Unpin a file or remove its entry to take it off the pinned list. Crash recovery has separate storage.
- **Reopen a closed tab** with `Ctrl+Shift+R` on Windows or Linux and `⇧⌘R` on macOS. The File and tab menus offer the same command. During this session you can reopen up to 16 saved files at their former tab positions. Reopening reads the current file on disk. Discarded edits stay discarded.
- **Arrange tabs.** Drop a tab on the left or right half of another to move it before or after that file. Hold it near either end of the strip to scroll. You can also use the mouse wheel over the tabs. Middle-click to close one tab, or right-click to close tabs on one side or copy the file path. You still get a prompt for unsaved changes.
- **Save All.** Choose File → Save All to save edited tabs from left to right. Pick a location for each untitled file or save a copy if a file has changed on disk. Cancelling keeps completed saves and leaves the remaining edits open.
- **Recover individual drafts.** After an unexpected exit, choose drafts by filename and folder or press Esc to decide later. Recovery opens a copy and leaves the original file untouched.
- **AI can call it directly.** The app binary is also a command line. An AI agent can read, change and export documents by path without opening a window, and gets JSON back (see [Command line](#command-line-for-ai-agents-and-scripts)).
- **One shared foundation.** Fonts, text shaping, rasterization, PDF output and metafile parsing exist once, so the download is smaller and the editors behave consistently.

## Features

### Formats at a glance

| Kind | Opens | New files saved as | Editor |
|---|---|---|---|
| Documents | `.docx` `.docm` `.doc` `.odt` `.rtf` | `.docx` | WordCraft engine |
| Spreadsheets | `.xlsx` `.xlsm` `.xls` `.ods` `.csv` | `.xlsx` | GridCraft engine |
| Presentations | `.pptx` `.pptm` `.ppt` `.odp` | `.pptx` | DeckCraft engine |
| PDF | `.pdf` | `.pdf` | PdfCraft engine |
| Markdown | `.md` `.markdown` `.mdx` and more | `.md` | Built in (`crates/text-editor`) |
| Plain text and code | 20+ languages, plus unknown extensions whose content is text | `.txt` `.json` `.yaml` `.toml` `.xml` `.sql` `.sh` `.py` `.js` `.ts` `.css` `.go` `.rs` | Built in (`crates/text-editor`) |
| Rich text (HTML) | `.html` `.htm` `.xhtml` | `.html` | Built in (`crates/rich-editor`), in development |

The **＋** button on the tab bar opens the New panel, grouped into Office documents (documents, presentations, spreadsheets, PDF), Text & web (Markdown, plain text, rich text) and Code & data (JSON, YAML, TOML, XML, SQL, Shell, Python, JavaScript, TypeScript, CSS, Go, Rust). Every format in it can be edited and saved back in the same format.

### Four office editors in one: documents, spreadsheets, slides, PDF

- **Documents:** paragraph and character formatting, styles, tables, images, headers and footers, page breaks; WMF/EMF pictures; PDF export and printing.
- **Spreadsheets:** multiple sheets, formulas, number formats, borders and merged cells; mixed Latin and CJK text aligned on a shared baseline; PDF export (with embedded CJK fonts) and CSV.
- **Presentations:** slides, shapes, text boxes, images and layouts; slideshow and export.
- **PDF** supports editing existing text and images, adding text and images, annotations (notes, text boxes, markup, shapes and replies), text entry, and inserting, deleting, reordering, rotating, cropping, extracting and splitting pages. **The original image may still be recoverable after replacement.** Avoid using image replacement to conceal sensitive information. See [PDF capabilities](docs/pdf-capabilities.md) (Chinese).

All four run in a single process and share one host:

- **Unified ribbon:** the host draws the ribbon's tab row for every editor; each editor draws only its own commands, so switching file types feels the same.
- **Unified fonts:** open fonts ship once and system fonts are scanned once; all editors share one set of UI fonts, so switching tabs no longer reloads fonts.
- **Recover individual drafts** after an unexpected quit. Select files by name and original folder. Unchecked copies stay available on the next launch. Deleting recovery copies requires confirmation. If the recovery folder is unavailable or a write fails, a message at the bottom of the window reminds you to save manually.
- Recovery normally waits for a two-second pause. During continuous input it targets a five-second interval for plain text, Markdown and HTML up to 1 MiB of UTF-8 source, and 30 seconds for larger files, Office documents and PDFs. A slow disk or a busy editor can delay a copy. Unconfirmed cell edits, unfinished input method compositions and changes since the latest copy can still be lost. Save important edits explicitly.
- Text, Markdown and HTML drafts can be recovered up to the recovery store's 256 MiB limit. Normal opening is limited to 64 MiB. If a draft grew after switching to UTF-16, saving it as UTF-8 can bring it back under that limit.
- Save As preserves names such as `.env` and `Makefile`. It blocks plain text from overwriting a DOCX, XLSX, PPTX or PDF file. To create one of these formats, start a document of that type.
- **Review external changes.** While the window has focus, Weave checks the active file in the background about every three seconds. A notice lets you compare versions, save a copy or dismiss the current change. Changes that leave the file metadata unchanged may escape the background check. Saving checks the contents again, even after dismissal. A clean tab also offers **Reload…**. Confirming replaces its content and clears its undo history. A missing or redirected path never triggers a reload.
- **Merge into Copy…** is available for unsaved text, code, Markdown and HTML when the source changes on disk. Compare both drafts with the last open or save. Keep independent edits from both sides and choose which version to use at each conflict. A new unsaved tab inherits the local encoding. The original draft, its undo history and the disk file are untouched. Creating a copy during Save All or close stops that operation and preserves previous saves.
  - Use ← and → to review changes, or Home and End to jump to the first and last. F3 and Shift+F3 cycle through unresolved conflicts. Once all are resolved, they cycle through all conflicts.
  - Press 1 to keep your edits or 2 to take the disk version. You can revise each choice. Ctrl+Enter (⌘Enter on macOS) creates the copy once all conflicts have a choice. Save the new tab separately.
- For Word documents, spreadsheets, slides and PDFs, **Compare Content** shows text at matching paths. Use **Formulas only** to check formulas with equal displayed values. The comparison excludes styling, images and hidden sheets. PDFs must allow copying text. These documents support review and saving a separate copy.
- If a text, code, Markdown or HTML file changes on disk, choose **Compare Text** in the save prompt for a read-only view of both sources and encodings. Use ← and → to move between changes, then Esc to return to the save options. The preview normalizes line endings, may group repeated lines together and shortens long lines. For files over 4 MiB or 100,000 lines, save a copy to compare them separately.
- **File dialogs** use the system picker for opening, saving and selecting folders. On Linux without a file chooser portal or Zenity, the built-in picker lets you browse, select several files or enter a full path. To use it directly on Linux, start `WEAVE_FILE_DIALOG=builtin weave-office`. While a dialog is open, external files wait in a queue and the app prevents accidental tab switches and closures.
- **Split view:** show open documents side by side, one above another, or in nested panes within one window; drag the divider to resize. Use the Split menu next to the tab bar, the tab's right-click menu (Open to the Right / Open Below), or ⌘⌥→ / ⌘⌥↓ (Ctrl+Alt on Windows and Linux); ⌘⌥W closes the focused pane without closing its document.
- **Native on macOS:** real traffic-light window buttons, rounded corners and shadow, with file tabs placed in the title bar; app menu, shortcuts, opening from Finder and the system quit flow are wired in.

### Markdown with Obsidian-style live preview

- **Live preview:** headings, bold, links and more render in place; markers such as `#`, `**` and `[]()` appear only on the line you are editing. Markdown tables render with borders, aligned columns and wrapped cells; click a table to edit its source. Source and reading views too.
- **Notes features:** task checkboxes, `[[wikilinks]]`, backlinks, tags and outline.
- **Sidebar:** file tree, full-text search, outline, tags and backlinks.
- **Command palette** (⇧⌘P) and **quick open** (⌥⌘O).
- **Insert tools:** images, footnotes, callouts, math and properties (front matter).
- **Focus mode** and **typewriter scrolling**.
- PDF export and printing go through the document engine's Markdown import.

### Code and plain-text editor

- **Syntax highlighting:** Rust, JavaScript, TypeScript, Python, Go, C/C++, C#, Java, Kotlin, Swift, PHP, Ruby, Lua, Shell, PowerShell, SQL, Dockerfile, Makefile, JSON, YAML, TOML, INI, HTML, CSS and more.
- **Find and replace** with Ctrl+F and Ctrl+H (⌘F and ⌥⌘F on macOS). F3 and Shift+F3 step through all matches, including those past the first 100,000. Reopening Find selects the previous query.
- **Replace within a selection** by selecting text before opening Replace, then checking **Selection only**. The editor shades the search area and keeps it in sync as replacements change its size. Undo restores the original text and search area.
- **Jump to a line or column** with Ctrl+L (⌘L on macOS). Enter `42` for line 42 or `42:8` for its eighth character. These shortcuts also work in Markdown.
- **Large text files** keep the current line in view when resizing changes word wrapping. If you scroll away from the caret, the editor follows the top visible row instead.
- **Copy long Markdown selections** in Live mode. For selections spanning more than 128 lines without a table, the editor keeps the middle formatted. Copy still includes all the original markup.
- **Search the current folder** with Ctrl+Shift+F (⇧⌘F on macOS). Match case or whole words, then click a line to select its first match. Refresh the list after adding files on disk. A search includes unsaved edits in the current file and reads other files from disk.
- Show line numbers, move, duplicate, delete, join or sort lines, remove duplicates, change case, trim trailing whitespace, convert indentation, and **format JSON**.
- **Text encoding and line endings** stay intact on save, including detected GBK, UTF-16 and byte order marks. Inserting, deleting or pasting multiple lines preserves the LF, CRLF or CR endings of unaffected lines. Undo restores a deleted line’s original ending even after a save. To convert all line endings, choose a style in the status bar and save. Files with an unknown extension but text content open as plain text.
- **Encoding checks before saving** catch a leading character that would disappear as a byte order mark, or text that the editor would misread after a change in a legacy encoding. Your edits stay open. Choose **UTF-8 BOM** in the status bar to keep the text readable on reopen.

### Rich-text editor (in development)

A WYSIWYG HTML editor for laying out articles, in the spirit of WeChat article editors such as 135 Editor:

- **Open any HTML file** and switch between the **design view** (the laid-out page) and the **source view** (highlighted HTML). Both always agree.
- Typing and Backspace reuse the rest of the page when a simple paragraph keeps its height. Copying within one paragraph only processes that paragraph. Clearing formatting keeps link targets and custom attributes.
- **Edit in the design view:** click to place the caret, drag or Shift-click to select, double-click for a word, triple-click for a paragraph, with input-method support. Copy carries HTML and plain text; paste keeps inline styles and drops scripts.
- **Home tab:** paragraph style, size, bold, italic, underline, strikethrough, text and highlight colors, clear formatting, alignment, line spacing and first-line indent.
- **Faithful:** unknown tags, comments, `<head>`, `<script>` and `<style>` are kept as is; an untouched file is written back unchanged; undo, saving and the source view all work on the same text.
- Its own HTML parser and CSS-subset layout, with no new third-party dependencies.
- Roadmap: component library, one-click recoloring and images → copy to WeChat → polish.

### Command line for AI agents and scripts

**This is the second pillar of Weave Office: it is AI-friendly.** The same executable is a command line. When the first argument is a verb, no window opens; it reads and writes documents directly on the four editors' engines. It is designed so AI agents can operate on office files reliably.

```sh
weave-office create quote.xlsx
weave-office set quote.xlsx /Sheet1/B2 value=1280
weave-office view quote.xlsx cells --json
weave-office add contract.docx /body --type paragraph text="Both parties agree…"
weave-office find contract.docx "both parties" --json
weave-office diff quote.xlsx revised.xlsx --formulas --json
weave-office merge original.md draft.md reviewed.md --out merged.md --json
weave-office view pitch.pptx outline
weave-office export contract.docx contract.pdf
weave-office help agent      # prints the full guide written for AI agents
```

- Available commands include `create` `info` `view` `find` `diff` `merge` `get` `set` `add` `remove` `commands` `run` `batch` `export` `help`.
- Use `merge` without `--out` for a read-only preview of a three-way text merge. Check `data.clean`. With `--out`, conflicts or an existing destination stop the write. Run `help merge` for details.
- Use `diff` to compare source lines or the text at matching Office paths. It reports formula changes separately with `--formulas`. Use `help diff` for limits and the fields included.
- Use `find` to locate text by document path, line, column and UTF-8 byte range. Use `--formulas` for spreadsheet formulas or `--source` to search code and markup directly.
- Use paths such as `/body/p[3]`, `/body/table[1]/row[2]/cell[3]`, `/Sheet1/A1:C10`, `/slide[2]/shape[1]` and `/page[4]`.
- `--json` returns one envelope, `{"ok":…,"data"|"error":…}`; errors carry a code, a suggested fix and the closest matching commands.
- Read distant populated cells with `view quote.xlsx cells --json`. When writing a matrix with `'values:=[[1,2],[3,4]]'`, a single address is the origin and an explicit range bounds the write.
- Preserve leading zeros in XLSX with `text=00123`. For a matrix, add `literal=true` to keep JSON strings as text, even when they start with `=`. Quote long identifiers as strings.
- Import IDs directly with `weave-office export orders.csv orders.xlsx --csv-as-text`. Editing a CSV or TSV in its original format preserves the spelling of untouched fields, quotes, line endings and Unicode encoding.
- `batch` writes only after every step succeeds. Both the desktop app and the CLI check the destination again just before replacing it. If another program changed the file, the desktop app keeps your edits so you can save a separate copy.

Full reference: [docs/cli.md](docs/cli.md) (Chinese); the agent guide is [crates/cli/AGENT.md](crates/cli/AGENT.md).

## Build from source

You need Rust 1.95.0 (pinned in `rust-toolchain.toml`) and Python 3. Large build inputs such as fonts and translations live on an external volume; point `WEAVE_DEV_VOLUME` at its mount point:

```sh
export WEAVE_DEV_VOLUME=/Volumes/MyDrive

python3 scripts/prepare-fonts.py
python3 scripts/prepare-document-fonts.py
python3 scripts/prepare-i18n.py
python3 scripts/cargo.py run --locked --offline
```

Build output goes to `$WEAVE_DEV_VOLUME/DevCache/WeaveOffice/target`. To try just the command line, no font preparation is needed:

```sh
cargo run -p weave-cli --example weave -- help
cargo test -p weave-cli
```

See [desktop packaging](packaging/README.md) for Windows, macOS and Linux builds. The [font guide](docs/fonts.md) lists the required font inputs.

## Project layout

```
src/                  Host: window, file tabs, ribbon, dialogs, autosave and recovery, editor adapters
crates/
  workspace/          File kinds, tabs, dirty state and save ordering
  ribbon/             The unified ribbon drawn by the host
  font-assets/        Shared open fonts
  system-fonts/       One system font scan for every editor
  pdf-backend/        PDF engine adapter
  text-editor/        Markdown and code editor
  rich-editor/        Rich-text (HTML) editor
  cli/                The command line, weave-office <verb>
vendor/               Pinned snapshots of the four upstream editors
integration/          Early integration experiments, kept for reference
packaging/ scripts/   Packaging and build scripts
tests/                Host regression tests
```

## Documentation

Most project docs are currently in Chinese.

- [Product goals and plan](PLAN.md)
- [v0.1.5 review, reproduction steps and fixes (Chinese)](docs/review-v0.1.5.md)
- [Editor, window and command-line benchmarks](docs/performance.md)
- [Acceptance log](docs/acceptance.md): automated tests, hands-on checks and remaining work
- [Command line](docs/cli.md) · [PDF capabilities](docs/pdf-capabilities.md) · [Fonts](docs/fonts.md) · [UI languages](docs/i18n.md)
- [Upstream projects, pinned versions and hand-off notes](vendor/README.md)
- [App icon](assets/app-icon/README.md) · [Packaging](packaging/README.md)

## Acknowledgements and license

Weave Office is released under the [MIT License](LICENSE).

The four office editors are built on [WordCraft](https://github.com/storytold/wordcraft), [GridCraft](https://github.com/storytold/gridcraft), [DeckCraft](https://github.com/storytold/deckcraft) and [PdfCraft](https://github.com/storytold/pdfcraft), vendored as pinned snapshots under `vendor/`. The upstream source is licensed MIT OR Apache-2.0, and each upstream's LICENSE, NOTICE and asset attributions are kept in its directory; Weave Office uses its own name and icon. The command line's design draws on ideas from [OfficeCLI](https://github.com/iOfficeAI/OfficeCLI) and contains none of its code.

Thanks to the [LINUX DO](https://linux.do) community for its support and feedback.
