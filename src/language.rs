//! Host-owned interface language. Editors receive a projection, never a preference of their own.
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    #[serde(rename = "en")]
    En,
    #[default]
    #[serde(rename = "zh-hans", other)]
    ZhHans,
}
impl UiLanguage {
    pub const ALL: [Self; 2] = [Self::ZhHans, Self::En];
    pub fn code(self) -> &'static str {
        match self {
            Self::ZhHans => "zh-hans",
            Self::En => "en",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::ZhHans => "简体中文",
            Self::En => "English",
        }
    }
    /// Only aliases for the shared languages; do not silently map Traditional Chinese to Simplified.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "zh" | "zh-hans" | "zh-cn" | "zh-sg" => Some(Self::ZhHans),
            "en" | "en-us" | "en-gb" => Some(Self::En),
            _ => None,
        }
    }
}
// A render-thread projection for callbacks that do not receive the app (toolbars/native menus).
// Only the shared shell publishes it; it is never persisted or restored with a document's Memory.
thread_local! { static CURRENT: Cell<UiLanguage> = const { Cell::new(UiLanguage::ZhHans) }; }
pub fn set_current(language: UiLanguage) {
    CURRENT.set(language);
}
pub fn current() -> UiLanguage {
    CURRENT.get()
}
pub fn tr(text: &str) -> &str {
    if current() == UiLanguage::ZhHans {
        return text;
    }
    match text {
        "文件" => "File",
        "新建" => "New",
        "打开" => "Open",
        "保存" => "Save",
        "全部保存" => "Save All",
        "已保存 {done} / {total}" => "Saved {done} of {total}",
        "停止后，已保存的文件会保留，其他修改仍可继续编辑。" => {
            "Stopping keeps saved files on disk and leaves the remaining edits open."
        }
        "停止" => "Stop",
        "“{title}”仍在处理中，请稍后再保存。" => {
            "“{title}” is still busy. Try saving again in a moment."
        }
        "另存为" => "Save As",
        "导出 PDF" => "Export PDF",
        "打印" => "Print",
        "关闭" => "Close",
        "设置" => "Settings",
        "关于" => "About",
        "退出" => "Quit",
        "打开 (⌘O)" => "Open (⌘O)",
        "保存 (⌘S)" => "Save (⌘S)",
        "打印 (⌘P)" => "Print (⌘P)",
        "撤销 (⌘Z)" => "Undo (⌘Z)",
        "重做 (⇧⌘Z)" => "Redo (⇧⌘Z)",
        "打开 (Ctrl+O)" => "Open (Ctrl+O)",
        "保存 (Ctrl+S)" => "Save (Ctrl+S)",
        "打印 (Ctrl+P)" => "Print (Ctrl+P)",
        "撤销 (Ctrl+Z)" => "Undo (Ctrl+Z)",
        "重做 (Ctrl+Shift+Z)" => "Redo (Ctrl+Shift+Z)",
        "退出 Weave Office" => "Quit Weave Office",
        "剪切" => "Cut",
        "复制" => "Copy",
        "粘贴" => "Paste",
        "全选" => "Select All",
        "编辑" => "Edit",
        "最小化窗口" => "Minimize window",
        "还原窗口" => "Restore window",
        "最大化窗口" => "Maximize window",
        "关闭窗口" => "Close window",
        "导出 PDF 副本" => "Export PDF Copy",
        "选择文件" => "Choose File",
        "保存文件" => "Save File",
        "文本文件超过 64 MB 的打开限制。" => {
            "This text file exceeds the 64 MB opening limit."
        }
        "选择文件夹" => "Choose Folder",
        "主目录" => "Home Folder",
        "上一级文件夹" => "Parent Folder",
        "刷新" => "Refresh",
        "没有可显示的项目" => "No items to show",
        "无法列出文件" => "Could not list files",
        "显示隐藏文件" => "Show hidden files",
        "显示所有类型" => "All file types",
        "已选 {count} 个文件" => "Files selected ({count})",
        "文件名或完整路径" => "File name or full path",
        "输入路径，留空选择当前文件夹" => {
            "Enter a path or leave blank to use this folder"
        }
        "部分项目未列出，可输入完整路径" => {
            "Some items are hidden. You can enter a full path."
        }
        "文件不存在或不可读" => "File is missing or unreadable",
        "请输入文件名或路径" => "Enter a file name or path",
        "找不到这个文件夹" => "Folder not found",
        "请选择已有的文件夹并输入文件名" => {
            "Choose an existing folder and enter a file name"
        }
        "请使用以下扩展名" => "Use one of these file extensions",
        "不能将纯文本直接保存为 Office 文档或 PDF。请选择 .txt 或其他文本扩展名。" => {
            "Plain text cannot be saved directly as an Office document or PDF. Use .txt or another text extension."
        }
        "请使用 .{ext} 格式保存" => "Save in .{ext} format",
        "知道了" => "Dismiss",
        "原图仍可能从 PDF 中提取。请勿用替换图片隐藏敏感信息。" => {
            "The original image may still be extractable. Do not rely on replacement for redaction."
        }
        "保存目标必须是普通文件" => "Choose a regular file as the destination",
        "替换已有文件？" => "Replace existing file?",
        "目标文件已变化，请重新核对" => {
            "The destination changed. Check the file and try again."
        }
        "替换" => "Replace",
        "打开文件" => "Open File",
        "无法打开文件" => "Could not open file",
        "办公文件" => "Office files",
        "搜索标签 (Ctrl+Shift+O)" => "Search Tabs (Ctrl+Shift+O)",
        "搜索标签 (⇧⌘O)" => "Search Tabs (⇧⌘O)",
        "搜索已打开的文件名或目录…" => "Find open tabs by name or folder…",
        "清除搜索" => "Clear Search",
        "没有匹配的标签" => "No matching tabs",
        "↑ ↓ 选择    Enter 切换    Esc 取消" => {
            "↑ ↓ Select    Enter Switch    Esc Cancel"
        }
        "关闭其他标签" => "Close Other Tabs",
        "关闭左侧标签" => "Close Tabs to the Left",
        "关闭右侧标签" => "Close Tabs to the Right",
        "复制文件路径" => "Copy File Path",
        "重新打开关闭的标签" => "Reopen Closed Tab",
        "文件仍在处理中，请稍后再关闭。" => {
            "The file is still busy. Try closing it again in a moment."
        }
        "关闭标签" => "Close Tab",
        "新建文件" => "New File",
        "最近文件" => "Recent Files",
        "已打开的标签" => "Open Tabs",
        "正文" => "Contents",
        "搜索所有打开的文档内容…" => "Search inside open documents…",
        "区分大小写" => "Match case",
        "全词匹配" => "Whole word",
        "正在搜索打开的文档…" => "Searching open documents…",
        "找到后将定位到首处匹配，按 Esc 取消。" => {
            "Opening the first match when ready. Press Esc to cancel."
        }
        "只显示前 200 处匹配，请缩小搜索范围。" => {
            "Showing the first 200 matches. Refine your search for more."
        }
        "有 1 份文档未能完整搜索。" => "1 document could not be fully searched.",
        "有 {} 份文档未能完整搜索。" => "{} documents could not be fully searched.",
        "输入要查找的文字。只搜索打开的文档，包含未保存的修改。" => {
            "Search inside open documents, including unsaved changes."
        }
        "没有匹配的内容" => "No matching content",
        "↑ ↓ 选择    Enter 定位    Esc 取消" => {
            "↑ ↓ Select    Enter Go to match    Esc Cancel"
        }
        "文档内容已变化，请重新搜索。" => {
            "The document changed. Please search again."
        }
        "固定到列表顶部" => "Pin to top",
        "取消固定" => "Unpin",
        "从列表移除" => "Remove from list",
        "已固定 16 个文件，请先取消固定一个。" => {
            "Unpin one of the 16 pinned files first."
        }
        "未能更新最近文件设置。" => "Could not update recent files.",
        "记录最近文件和已关闭的标签" => "Remember recent files and closed tabs",
        "清除记录" => "Clear history",
        "关闭记录或清除记录会保留固定项，不会删除文件。" => {
            "Turning this off or clearing history keeps pins and all files on disk."
        }
        "未记录最近文件" => "Recent file history is off",
        "没有匹配的文件" => "No matching files",
        "搜索最近的文件名或目录…" => "Find recent files by name or folder…",
        "↑ ↓ 选择    Enter 打开    Esc 取消" => "↑ ↓ Select    Enter Open    Esc Cancel",
        "打开或新建文件，开始办公" => "Open or create a file to get started",
        "外观" => "Appearance",
        "浅色" => "Light",
        "深色" => "Dark",
        "跟随系统" => "System",
        "界面缩放" => "Interface scale",
        "还原默认缩放" => "Reset scale",
        "关于 Weave Office" => "About Weave Office",
        "文字 · 表格 · 演示 · PDF" => "Documents · Spreadsheets · Presentations · PDF",
        "编辑引擎基于 WordCraft、GridCraft、DeckCraft 和 PdfCraft。" => {
            "Powered by WordCraft, GridCraft, DeckCraft and PdfCraft."
        }
        "操作未完成" => "Action could not be completed",
        "确定" => "OK",
        "保存更改？" => "Save changes?",
        "文件已在外部修改" => "File changed on disk",
        "合并副本…" => "Merge into Copy…",
        "合并副本" => "Merge into Copy",
        "创建合并副本" => "Create Merged Copy",
        "创建副本将停止本次保存或关闭操作。已保存的文件会保留。" => {
            "Creating a copy stops the current save or close operation. Files already saved stay saved."
        }
        "按上次打开或保存的内容合并。新标签沿用编辑稿的编码，不会改动原稿或磁盘文件。" => {
            "Compare both versions with the last open or save. The new tab uses your current encoding. Your draft and the file on disk stay unchanged."
        }
        "合并时每份文本最多 4 MiB、10 万行。" => {
            "Each file can contain up to 4 MiB of text and 100,000 lines for merging."
        }
        "正在准备合并…" => "Preparing merge…",
        "没有可合并的文本修改。" => "There are no text changes to merge.",
        "下一处冲突" => "Next conflict",
        "冲突已处理 {done} / {total}" => "Conflicts resolved {done} / {total}",
        "共同原稿" => "Original",
        "保留编辑稿" => "Keep your edits",
        "采用磁盘稿" => "Use disk version",
        "两边都改了这里，请选择要保留的版本。" => {
            "Both versions changed here. Choose which one to keep."
        }
        "仅编辑稿有修改，保留编辑稿。" => {
            "Only your draft changed here. Keep your edits."
        }
        "仅磁盘稿有修改，采用磁盘稿。" => {
            "Only the file on disk changed here. Use the disk version."
        }
        "两边修改相同，保留一份。" => {
            "Both versions made the same change. Include it once."
        }
        "{stem} - 合并" => "{stem} - Merged",
        "第 {n} 行" => "Line {n}",
        "上页" => "Previous page",
        "下页" => "Next page",
        "此处没有内容" => "No text here",
        "磁盘版本已变化或无法读取。请重新检查文件。" => {
            "The file changed again or could not be read. Check the file and try again."
        }
        "当前文档有未保存的修改或操作尚未完成，已保留当前内容。" => {
            "There are unsaved changes or an operation is still in progress. Your work was kept."
        }
        "忽略本次" => "Dismiss",
        "重新加载…" => "Reload…",
        "重新加载" => "Reload",
        "重新加载磁盘版本？" => "Reload from disk?",
        "将重新打开此文件并清除当前标签的撤销记录。其他标签保持不变。" => {
            "Reopening this file clears the undo history in this tab. Other tabs stay open."
        }
        "保留当前内容。保存时仍会检查磁盘版本。" => {
            "Keep this version. Weave will check the file again when you save."
        }
        "磁盘上的版本已更改。另存副本可以保留两个版本。" => {
            "Another app changed this file. Save a copy to keep both versions."
        }
        "磁盘上的文件已更改，请另存为副本。" => {
            "The file changed on disk. Save a copy to keep your edits."
        }
        "保存时文件再次变化，请核对原路径及以下目录中的副本。" => {
            "The file changed again while saving. Check the original path and the copies kept in this folder."
        }
        "其他程序正在使用此文件，请稍后重试或另存为副本。" => {
            "Another program is using this file. Try again later or save a copy."
        }
        "未能确认保存结果，请重试。" => {
            "Could not confirm the save. Please try again."
        }
        "找不到原文件" => "Original file missing",
        "原文件可能已被移动或删除。你可以另存副本，或在原位置重新创建文件。" => {
            "The file may have been moved or deleted. Save a copy or recreate the file in its original location."
        }
        "原路径已指向其他文件" => "File location changed",
        "保存会影响另一个文件。请为当前修改选择新位置。" => {
            "This path now points to a different file. Choose a new location to keep your changes."
        }
        "覆盖磁盘版本" => "Overwrite",
        "对比文本" => "Compare Text",
        "采用右侧改动…" => "Use right side…",
        "将这处改动应用到左侧？" => "Apply this change to the left tab?",
        "应用改动" => "Apply change",
        "左侧目标" => "Target on the left",
        "右侧来源" => "Source on the right",
        "从第 {start} 行起插入 {new} 行。" => "Insert {new} at line {start}.",
        "从第 {start} 行起删除 {old} 行。" => "Delete {old} starting at line {start}.",
        "从第 {start} 行起，将 {old} 行替换为右侧的 {new} 行。" => {
            "Starting at line {start}, replace {old} with {new} from the right."
        }
        "将应用完整的行，包括预览中省略的内容。" => {
            "Entire lines will be used, including text omitted from the preview."
        }
        "只修改左侧标签，可一步撤销。两个文件都不会自动保存。" => {
            "Only the left tab changes. You can undo in one step. Neither file will be saved automatically."
        }
        "标签或内容已经变化。请重新对比。" => {
            "The tabs or their contents changed. Compare again."
        }
        "与当前标签对比" => "Compare with Active Tab",
        "与另一标签对比" => "Compare with Other Tab",
        "对比文档内容" => "Compare Content",
        "只读对比。未提交的输入不参与。↑ ↓ 选差异，按 Esc 返回。" => {
            "Read-only. Pending input is excluded. ↑ ↓ to select a change, Esc to return."
        }
        "仅对比公式" => "Formulas only",
        "位置" => "Location",
        "全部差异" => "All changes",
        "新增" => "Added",
        "修改" => "Modified",
        "删除" => "Removed",
        "正在对比文档，按 Esc 取消。" => "Comparing documents. Press Esc to cancel.",
        "在上述范围内，两边的文字相同。" => "The compared text matches.",
        "点击任一侧定位。↑ ↓ 选差异，← → 选文档，回车打开。" => {
            "Click either side to go there. Use ↑ ↓ for changes, ← → for documents and Enter to open."
        }
        "按工作表序号和位置对比可见公式。隐藏公式和隐藏工作表不参与。" => {
            "Visible formulas by sheet number and cell. Hidden formulas and hidden sheets are excluded."
        }
        "按工作表序号和位置对比显示的文字。隐藏工作表不参与。" => {
            "Displayed text by sheet number and cell. Hidden sheets are excluded."
        }
        "按幻灯片和对象的位置对比文字，包括表格和演讲者备注。" => {
            "Text by slide and object position, including tables and speaker notes."
        }
        "按页码对比可复制的文字。图片和扫描件中的文字不参与。" => {
            "Copyable text by page number. Text in images and scans is excluded."
        }
        "按段落和表格单元格的位置对比文字。排版和图片不参与。" => {
            "Text by paragraph and table position. Layout and images are excluded."
        }
        "无法完整读取两份文档。请检查文件和复制权限。" => {
            "Could not read both documents. Check the files and their copy permissions."
        }
        "每份文档最多对比 4 MiB 文字和 10 万个字段。" => {
            "Each document supports up to 4 MiB of text and 100,000 fields."
        }
        "转到第 {n} 行" => "Go to line {n}",
        "编辑中的内容" => "Your edits",
        "磁盘上的内容" => "On disk",
        "上一处" => "Previous",
        "下一处" => "Next",
        "返回" => "Back",
        "此处没有对应的行" => "No matching lines here",
        "仅显示不同的行。已统一换行符，↵ 表示换行，⇥ 表示制表符。" => {
            "Only differing lines are shown. Line endings are normalized. ↵ marks a line break and ⇥ marks a tab."
        }
        "统一换行符后，两边的文字相同。文件编码或换行格式仍可能不同。" => {
            "Both texts match after normalizing line endings. Encodings or line endings may still differ."
        }
        "长行只显示部分内容，省略处以 … 标记。" => {
            "Long lines are shortened. An ellipsis marks omitted text."
        }
        "仅预览不超过 4 MiB、10 万行的文本。请另存副本后对比。" => {
            "Previews support up to 4 MiB and 100,000 lines per file. Save a copy to compare larger files."
        }
        "无法读取文本，请另存副本后对比。" => {
            "Unable to read the text. Save a copy to compare the files."
        }
        "重新创建" => "Recreate",
        "另存副本" => "Save a Copy",
        "{stem} - 副本" => "{stem} - Copy",
        "恢复未保存的文档？" => "Recover unsaved documents?",
        "自动恢复不可用，请及时手动保存。" => {
            "Auto recovery is off. Save your work manually."
        }
        "恢复副本写入失败，请及时手动保存。" => {
            "Could not update recovery copies. Save your work manually."
        }
        "查看详情" => "Details",
        "恢复副本不会改动原件。未勾选的副本下次启动时再提醒。" => {
            "Recovery opens unsaved copies and leaves the originals alone. Unchecked copies will be offered again next time."
        }
        "恢复" => "Recover",
        "恢复所选" => "Recover Selected",
        "下次再说" => "Remind Me Later",
        "删除所选…" => "Delete Selected…",
        "删除所选的 {count} 份恢复副本？" => {
            "Delete selected recovery copies ({count})?"
        }
        "删除后无法撤销。原件和未勾选的副本不会被删除。" => {
            "You cannot undo this deletion. Originals and unchecked copies will be kept."
        }
        "删除副本" => "Delete Copies",
        "部分恢复副本未能删除。" => "Some recovery copies could not be deleted.",
        "恢复副本已改变，已保留。请重新启动后核对。" => {
            "The recovery copy changed and was kept. Restart the app to review it."
        }
        "恢复副本已改变，已跳过 {title}。" => {
            "The recovery copy changed. Skipped {title}."
        }
        "无法恢复 {title}：{error}" => "Could not recover {title}: {error}",
        "已打开 {title}，但无法转存恢复副本。原副本已保留。{error}" => {
            "Opened {title} but could not transfer the recovery copy. The original was kept. {error}"
        }
        "不保存" => "Don’t Save",
        "取消" => "Cancel",
        "文字文档" => "Document",
        "文字" => "Document",
        "Office 文档" => "Office documents",
        "电子表格" => "Spreadsheet",
        "演示文稿" => "Presentation",
        "文档" => "Document",
        "表格" => "Spreadsheet",
        "演示" => "Presentation",
        "正在读取打印机…" => "Finding printers…",
        "暂无可用打印机" => "No printers available",
        "份数" => "Copies",
        "双面打印（长边翻转）" => "Print on both sides (long edge)",
        "正在提交打印任务…" => "Submitting print job…",
        "已提交到打印队列" => "Sent to print queue",
        "常规" => "General",
        "语言" => "Language",
        "界面语言" => "Interface language",
        "应用于所有文档窗口，不改变文档校对语言。" => {
            "Applies to all document windows. Document proofing languages stay unchanged."
        }
        "校对语言" => "Proofing language",
        "无法读取系统打印机" => "Could not read system printers",
        "打印任务未返回结果" => "The print job did not return a result",
        "“{title}”有未保存的修改。" => "“{title}” has unsaved changes.",
        "关闭 {title}" => "Close {title}",
        "{kind}图标" => "{kind} icon",
        "未命名{kind}{number}" => "Untitled {kind} {number}",
        "再次选择…" => "Choose Again…",
        "选择导出文件夹" => "Choose Export Folder",
        "导出演示" => "Export Presentation",
        "选择图片" => "Choose Image",
        "图片" => "Images",
        "{extension} 文件" => "{extension} files",
        "{stem}-导出.pdf" => "{stem}-export.pdf",
        "笔记" => "Note",
        "文本" => "Text",
        "文本与网页" => "Text & web",
        "代码与数据" => "Code & data",
        "纯文本" => "Plain Text",
        "富文本" => "Rich Text",
        "分屏" => "Split",
        "左右分屏" => "Split Left/Right",
        "上下分屏" => "Split Top/Bottom",
        "关闭窗格" => "Close Pane",
        "在右侧打开" => "Open to the Right",
        "在下方打开" => "Open Below",
        "选择文档" => "Choose a Document",
        "此窗格没有文档" => "This pane has no document",
        "在此显示 {title}" => "Show {title} here",
        "在当前窗口拆分查看" => "View documents side by side in this window",
        _ => text,
    }
}
