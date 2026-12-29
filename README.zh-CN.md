<p align="center">
  <a href="README.md">English</a> · <b>简体中文</b>
</p>

<p align="center">
  <img src="assets/social/social-preview.zh-CN.png" alt="Weave Office：一个应用打开所有文档，AI 可以直接调用" width="100%">
</p>

<h1 align="center">Weave Office</h1>

<p align="center">
  <b>在一个窗口里编辑多种文档，也能让 AI 直接调用。</b><br>
  Weave Office 是用 Rust 编写的开源桌面办公应用。文字、表格、演示、PDF、Markdown、代码与富文本<br>
  都能在同一排标签中打开、编辑和保存。脚本和 AI 代理可通过命令行按路径读取段落，或列出表格中有内容的单元格。程序会在写盘前检查批处理请求，替换文件前核对外部改动。
</p>

<p align="center">
  <img alt="Rust 1.95" src="https://img.shields.io/badge/Rust-1.95-orange?logo=rust">
  <img alt="Windows、macOS 和 Linux" src="https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey">
  <img alt="UI egui" src="https://img.shields.io/badge/UI-egui-4b8bbe">
  <img alt="AI 友好的命令行" src="https://img.shields.io/badge/AI%20%E5%8F%8B%E5%A5%BD-CLI%20%2B%20JSON-7c5cff">
  <a href="LICENSE"><img alt="许可证 MIT" src="https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-MIT-blue"></a>
  <img alt="状态 开发中" src="https://img.shields.io/badge/%E7%8A%B6%E6%80%81-%E5%BC%80%E5%8F%91%E4%B8%AD-yellow">
</p>

<p align="center">
  <a href="https://github.com/cfy114514/Weave-Office/releases/latest"><b>下载</b></a> ·
  <a href="#功能">功能</a> ·
  <a href="#命令行给-ai-和脚本用">命令行</a> ·
  <a href="#从源码构建">构建</a> ·
  <a href="#项目结构">项目结构</a> ·
  <a href="#文档">文档</a>
</p>

> [!NOTE]
> 项目仍在积极开发中，还不是可以日常替代成熟办公套件的版本。复杂文档的格式保真、输入法和部分高级流程仍在打磨，当前进度和已知问题见[验收记录](docs/acceptance.md)。

[最新版下载页](https://github.com/cfy114514/Weave-Office/releases/latest)提供桌面安装包、系统要求和 SHA-256 校验值。使用 Intel 或 AMD 处理器的普通 64 位 Windows 电脑请选择 **Windows x64** 安装包。如需免安装使用，可完整解压 Windows x64 ZIP 并运行 `weave-office.exe`。Windows 程序未签名，macOS 应用使用临时签名，未经 Apple 公证。

## 为什么做 Weave Office

两个核心特点：**多合一**和 **AI 友好**。

我们每天在 Word、Excel、PowerPoint、PDF 阅读器、Markdown 笔记和代码编辑器之间来回切换，每个应用都有自己的窗口、菜单、设置和保存逻辑。Weave Office 想把它们收进**一个真正的应用**：

- **一条文件标签栏**：合同、报价表、路演稿、发票 PDF、笔记和配置文件可以混排在同一行，同类文件也能开多个；切走再切回，光标、选区、滚动、缩放、撤销历史和未保存内容都还在。
- **搜索标签和最近文件**　点标题栏放大镜或按 `Ctrl+Shift+O`（macOS 用 `⇧⌘O`）。输入文件名或目录片段，按 Tab 切换列表，用 ↑、↓ 选择，按回车打开，按 Esc 返回编辑。可查找尚未保存的标签，也能按所在目录区分同名文件。首页和文件菜单也能打开最近文件。搜索不会扫描文件夹。
- **跨文档查找**　在标签搜索框按 `Shift+Tab` 切到“正文”。输入关键词，按 ↑、↓ 和回车定位到段落、单元格、幻灯片、PDF 页或源码行。搜索从当前标签开始，包含已写入编辑器的未保存修改，最多列出 200 处。只查打开的文档，不读取最近文件的内容。
- **对比两份草稿**　打开纯文本、代码、Markdown 或 HTML，右键点另一份文本标签，选“与当前标签对比”。未保存的改动也会显示。按 ←、→ 切换差异，点击行号链接去对应的文件编辑，按 Esc 返回。按源码对比，统一换行符，每份最多 4 MiB、10 万行。
- **采用一处改动**　文本对比会同步滚动两栏。大段差异可用 Page Up、Page Down、Home 和 End 浏览。点“采用右侧改动…”并核对文件名和行数，确认后只替换左侧当前这一组，包含预览省略的文字。可一步撤销，手动保存前两个文件都不会改变。保存冲突中的对比仍为只读。
- **对比办公文档**　两份 Word、表格、演示文稿或 PDF 也可以在同类标签之间对比。可筛选新增、修改或删除，点击任一侧定位，也可用 ↑、↓ 选行，←、→ 选文档，再按回车。表格按工作表序号和单元格地址核对显示值，勾选“仅对比公式”可发现结果相同但公式不同的单元格。跳过隐藏工作表和受保护的隐藏公式。Word 段落、表格单元格、幻灯片对象、演讲者备注和 PDF 可复制文字按位置配对，插入行或页可能使后续内容错位。每份限 4 MiB 文字和 10 万个字段，不比较排版或图片。
- **管理本机记录**　最多可固定 16 个文件，也能逐项移除。在“设置 → 常规”中可清除记录或关闭最近文件和已关闭标签的记录。两种操作都会保留固定项和磁盘上的文件。要去掉固定项，可取消固定或从列表移除。崩溃恢复副本由程序单独管理。
- **重新打开关闭的标签**　按 `Ctrl+Shift+R`（macOS 用 `⇧⌘R`），或使用文件菜单、标签右键菜单。当前会话保留最近 16 份已关闭文件的路径和原标签位置，重开时读取磁盘上的最新内容。已放弃的修改不会恢复。
- **整理标签**　拖到另一个标签的左半边或右半边，将文件排在它之前或之后。按住拖到标签栏边缘可以继续滚动，也可直接在标签栏上滚动鼠标滚轮。中键关闭单个标签，右键可关闭一侧的标签或复制文件路径。关闭有修改的文件时仍会询问是否保存。
- **全部保存**　选择“文件 → 全部保存”，从左到右保存已修改的标签。未命名文件需要选择保存位置。遇到外部修改时可以另存副本。取消会停止后续保存，已经写入的文件仍保留，剩余修改可继续编辑。
- **按需恢复草稿**　意外退出后，可按文件名和目录选择要恢复的草稿，或按 Esc 留待下次处理。恢复时打开副本，原件保持不变。
- **AI 可以直接调用**：同一个程序就是命令行工具，AI 代理不用打开窗口，按路径读取、修改、导出文档，结果以 JSON 返回（见[命令行](#命令行给-ai-和脚本用)）。
- **共用底层**：字体、整形、光栅化、PDF 输出、图元文件解析等底层能力只保留一份，安装包更小，各编辑器表现也更一致。

## 功能

### 文档格式一览

| 类型 | 打开 | 新建时保存为 | 编辑器 |
|---|---|---|---|
| 文字 | `.docx` `.docm` `.doc` `.odt` `.rtf` | `.docx` | 基于 WordCraft 引擎 |
| 表格 | `.xlsx` `.xlsm` `.xls` `.ods` `.csv` | `.xlsx` | 基于 GridCraft 引擎 |
| 演示 | `.pptx` `.pptm` `.ppt` `.odp` | `.pptx` | 基于 DeckCraft 引擎 |
| PDF | `.pdf` | `.pdf` | 基于 PdfCraft 引擎 |
| Markdown | `.md` `.markdown` `.mdx` 等 | `.md` | 自研（`crates/text-editor`） |
| 纯文本与代码 | 20 多种语言，以及内容是文本的未知扩展名 | `.txt` `.json` `.yaml` `.toml` `.xml` `.sql` `.sh` `.py` `.js` `.ts` `.css` `.go` `.rs` | 自研（`crates/text-editor`） |
| 富文本（HTML） | `.html` `.htm` `.xhtml` | `.html` | 自研（`crates/rich-editor`），开发中 |

点击标签栏的 **＋** 打开新建面板，分三组列出所有可新建的格式：「Office 文档」（文字、演示、表格、PDF）、「文本与网页」（Markdown、纯文本、富文本）和「代码与数据」（JSON、YAML、TOML、XML、SQL、Shell、Python、JavaScript、TypeScript、CSS、Go、Rust）。面板里的每种格式都能编辑，并按原格式保存。

### 四合一办公：文字、表格、演示、PDF

- **文字**：段落与字符格式、样式、表格、图片、页眉页脚、分页；读取文档里的 WMF/EMF 图片；导出 PDF 与打印。
- **表格**：多工作表、公式、单元格格式、边框与合并；中英文混排按基线对齐；导出 PDF（中文字体会嵌入）与 CSV。
- **演示**：幻灯片、形状、文本框、图片、版式；放映与导出。
- **PDF** 支持修改已有正文和图片、添加文字与图片、批注（便笺、文本框、标记、形状和回复）、填写文字，以及插入、删除、重排、旋转、裁切、提取和拆分页面。**替换图片后，旧图仍可能被提取。** 请勿用替换图片隐藏敏感信息。详见 [PDF 编辑能力](docs/pdf-capabilities.md)。

四个编辑器整合在同一个进程里：

- **统一功能区**：功能区标签行由宿主统一绘制，各编辑器只负责下方的命令，切换文件类型时操作逻辑一致。
- **统一字体**：开放字体只打包一份，系统字体只扫描一次；四个编辑器共用一套界面字体，切换标签页不再重新装载字体。
- **自动保存与崩溃恢复**　程序定期保存草稿。如果恢复目录不可用或写入失败，窗口底部会提示手动保存。意外退出后，可以按文件名和原目录勾选恢复，未选中的副本下次启动时再提醒。删除副本需要再次确认。
- 通常在输入暂停 2 秒后备份。连续输入时，纯文本、Markdown 和 HTML 按 UTF-8 源码大小计算，不超过 1 MiB 的目标间隔为 5 秒。更大的文本、Office 文档和 PDF 为 30 秒。磁盘或编辑器繁忙可能推迟备份。尚未确认的单元格输入、输入法组词和最近一次备份后的修改仍可能丢失，重要修改请及时手动保存。
- 纯文本、Markdown 和 HTML 草稿可按恢复目录的 256 MiB 上限重新打开。正常打开文件的上限仍为 64 MiB。如果改成 UTF-16 后草稿变大，可以尝试转成 UTF-8 再保存。
- 另存纯文本时可以保留 `.env`、`Makefile` 等原名。程序会拦截把纯文本直接写入 DOCX、XLSX、PPTX、PDF 等文件的操作。要创建这类文件，请先新建相应文档。
- **检查外部修改**　窗口处于前台时，程序约每 3 秒在后台检查当前标签的文件。提示出现后可以对比、另存副本或忽略本次修改。如果文件信息没有变化，后台检查可能无法及时发现修改。即使忽略提示，保存时仍会重新核对原件内容。当前标签的改动都已保存时，可以点“重新加载…”，确认后会替换此标签内容并清空撤销记录。原文件消失或路径改指时不会重新加载。
- **合并副本**　纯文本、代码、Markdown 或 HTML 的编辑稿与磁盘稿都有改动时，可以按上次打开或保存的内容合并。两边独立的修改都会保留，同一处有冲突时逐处选择。结果会在新的未保存标签里打开，沿用编辑稿的编码。原标签、撤销记录和磁盘文件都不变。在“全部保存”或关闭过程中创建副本会停止本次操作，已经保存的文件会保留。
  - 按 ←、→ 逐处查看改动，Home、End 跳到首尾。F3 和 Shift+F3 在未处理的冲突间循环。全部选完后，可以用这两个快捷键复查所有冲突。
  - 按 1 保留编辑稿，按 2 采用磁盘稿。每处都能改选。处理完所有冲突后，按 Ctrl+Enter（macOS 用 ⌘Enter）创建副本，再单独保存新标签。
- 对于 Word、表格、演示文稿和 PDF，可以用“对比文档内容”按位置核对文字。两格显示相同结果时，勾选“仅对比公式”可检查公式差异。对比不包括样式、图片和隐藏的工作表。PDF 需要允许复制文字。这些格式可以对比和另存副本。
- 保存纯文本、代码、Markdown 或 HTML 时，如果其他程序改动了原件，点“对比文本”可以只读查看两边的源码和编码。用 ← 和 → 切换差异，Esc 返回保存选项。对比会统一换行符，重复行可能合并成一组，过长的行只显示片段。每份预览限 4 MiB 和 10 万行，超过时可另存副本再对比。
- **文件选择**优先使用系统原生面板。如果 Linux 桌面既没有文件选择门户也没有 Zenity，会自动启用内置面板，可以浏览目录、多选文件或输入完整路径。也可以在 Linux 上通过 `WEAVE_FILE_DIALOG=builtin weave-office` 直接启用。弹窗打开期间不能误切换或误关标签，外部打开的文件会排队等待。
- **分屏查看**：同一窗口里可以左右、上下或嵌套显示多份已打开的文档，拖动分隔条调整大小。入口在标签栏旁的「分屏」菜单、标签右键菜单（在右侧打开 / 在下方打开），或快捷键 ⌘⌥→ / ⌘⌥↓（Windows 和 Linux 上是 Ctrl+Alt）；⌘⌥W 关闭当前窗格，文档本身不关。
- **macOS 原生体验**：保留系统的红黄绿窗口按钮、圆角和阴影，标题栏里直接放文件标签；接入应用菜单、快捷键、Finder 打开文件和系统退出流程。

### Markdown：接近 Obsidian 的实时预览

- **实时预览**：标题、粗体、链接等格式就地呈现，只有光标所在行才显示 `#`、`**`、`[]()` 这类标记；Markdown 表格显示边框、列对齐和单元格自动换行，点击表格可编辑源码；另有源码视图和阅读视图。
- **笔记功能**：任务复选框、`[[双链]]`、反向链接、标签、大纲。
- **左侧栏**：文件树、全文搜索、大纲、标签、反向链接。
- **命令面板**（⇧⌘P）和**快速打开**（⌥⌘O）。
- **插入工具**：图片、脚注、标注块（callout）、公式、属性（front matter）。
- **专注模式**和**打字机滚动**。
- 导出 PDF 和打印借用文字引擎的 Markdown 导入。

### 代码与纯文本编辑器

- **语法高亮**：Rust、JavaScript、TypeScript、Python、Go、C/C++、C#、Java、Kotlin、Swift、PHP、Ruby、Lua、Shell、PowerShell、SQL、Dockerfile、Makefile、JSON、YAML、TOML、INI、HTML、CSS 等。
- **查找和替换**　按 Ctrl+F 查找，Ctrl+H 替换（macOS 用 ⌘F 和 ⌥⌘F）。F3 和 Shift+F3 可以遍历全部匹配，包括第 10 万处之后的结果。重新打开查找框时，原关键词会自动选中。
- **只替换一段文字**　先选中一段内容，再打开替换并勾选“仅选区”。浅色底纹标出范围，替换后随文字长短调整。撤销时文字和范围一起恢复。
- **搜索所在文件夹**　按 Ctrl+Shift+F（macOS 用 ⇧⌘F），可选“区分大小写”或“全词匹配”。点一行结果会打开文件并选中这一行的第一处匹配。当前文件包含未保存的编辑，其他文件按磁盘内容搜索。新增文件后可点刷新。
- **转到行和列**　按 Ctrl+L（macOS 用 ⌘L），输入 `42` 跳到第 42 行，输入 `42:8` 或 `42：8` 跳到这一行的第 8 个字符。Markdown 也支持这些快捷键。
- **缩放时保持位置**　改变窗口宽度或字号后，即使自动换行发生变化，也能继续看到光标所在行。若已滚动到别处，编辑器会保留视口顶部的文字。
- **复制长段 Markdown**　实时编辑时，选取超过 128 行且没有跨表格的文字，中间部分仍保留排版。复制时会带上全部原始标记。
- 可以显示行号、移动、复制、删除、合并和排序文本行，支持去重、大小写转换、清理行尾空格、缩进转换和 **JSON 格式化**。
- **保留编码和换行符**　保存时沿用识别出的 GBK、UTF-16、BOM 等原始格式。对于混用 LF、CRLF 和 CR 的文件，增删行或粘贴多行后，未改动的行保留各自的换行符。删行后即使已经保存，也可以撤销并恢复原来的行尾。要统一转换，可在状态栏选择一种换行符并保存。扩展名不认识但内容是文本的文件，也会按纯文本打开。
- **保存前检查编码**　如果开头的字符会被当成 BOM，或旧编码文件修改后再打开会出现乱码，编辑器会保留原文件和未保存的修改。可在状态栏选择 **UTF-8 BOM** 后重新保存。

### 富文本编辑器（开发中）

面向公众号排版这类场景的所见即所得 HTML 编辑器，体验对标 135 编辑器：

- **打开任意 HTML 文件**，在**设计视图**（排好版的页面）和**源码视图**（HTML 源码，带高亮）之间切换，两边始终一致。
- 长文中输入或退格时，如果段落高度保持不变，普通段落可以复用其余页面的排版。同段复制只处理所在段落。清除格式保留链接锚点和自定义属性。
- **在设计视图里直接编辑**：点击放置光标、拖动或 Shift 点击选择、双击选词、三击选段，支持输入法；复制同时带 HTML 和纯文本，粘贴保留行内样式并去掉脚本。
- **开始选项卡**：段落样式、字号、粗体、斜体、下划线、删除线、文字颜色和高亮、清除格式、对齐、行距、首行缩进。
- **保真**：不认识的标签、注释、`<head>`、`<script>`、`<style>` 原样保留；没改动的文件原样写回；撤销、保存和源码视图都基于同一份文本。
- 自研 HTML 解析和 CSS 子集排版，不引入新的第三方依赖。
- 路线图：样式库组件、一键换色、图片 → 复制到公众号 → 打磨。

### 命令行：给 AI 和脚本用

**这是 Weave Office 的第二个核心特点：对 AI 友好。** 同一个可执行文件也是命令行工具：第一个参数是动词时不开窗口，直接在四个编辑器的引擎上读写文档。设计目标是让 AI 代理能可靠地操作办公文档。

```sh
weave-office create 报价.xlsx
weave-office set 报价.xlsx /Sheet1/B2 value=1280
weave-office view 报价.xlsx cells --json
weave-office add 合同.docx /body --type paragraph text="甲乙双方……"
weave-office find 合同.docx 甲乙双方 --json
weave-office diff 报价.xlsx 修订.xlsx --formulas --json
weave-office merge 原稿.md 编辑稿.md 审阅稿.md --out 合并.md --json
weave-office view 路演.pptx outline
weave-office export 合同.docx 合同.pdf
weave-office help agent      # 打印给 AI 读的完整使用说明
```

- 可用命令包括 `create` `info` `view` `find` `diff` `merge` `get` `set` `add` `remove` `commands` `run` `batch` `export` `help`。
- [三方合并文本](docs/cli.md#三方合并文本)时省略 `--out` 可以只预览，检查 `data.clean` 判断是否有冲突。加上 `--out` 时，遇到冲突或目标文件已存在都会停止写入。
- 用 [`diff`](docs/cli.md#对比两个文件) 对比两份文本的行，或按路径对比两份办公文档的文字。表格默认对比显示值，加 `--formulas` 可以单独核对公式。
- [查找文本](docs/cli.md#查找文本)可以返回文档路径、行列号、字节范围和带有匹配位置的摘要。用 `--formulas` 搜工作表公式，或用 `--source` 直接搜源码和标记。
- 支持按路径读写正文、[Word 表格](docs/cli.md#读写-word-表格)、工作表、幻灯片和 PDF，例如 `/body/table[1]/row[2]/cell[3]` 和 `/Sheet1/A1:C10`。
- `--json` 输出统一的 `{"ok":…,"data"|"error":…}` 信封，错误带错误码、修改建议和最相近的候选命令。
- 稀疏表格可用 `view 报价.xlsx cells --json` 读取实际有值的单元格。用 `'values:=[[1,2],[3,4]]'` 写入时，单格地址是起始位置，显式区域限定写入边界。
- 在 XLSX 中用 `text=00123` 保留前导零。批量导入时加上 `literal=true`，JSON 字符串会原样写入，即使以等号开头。长编号请用双引号括起来。
- [导入 CSV 和 TSV](docs/cli.md#导入和修改-csv-与-tsv) 时加 `--csv-as-text` 可保留长编号。修改后按原格式保存，会保留未改字段的原文、引号、换行和 Unicode 编码。
- `batch` 中的操作全部成功才写盘。桌面版和命令行都会在替换文件前再次检查目标，发现其他程序改动过文件时停止覆盖。桌面版会保留你的修改，方便另存副本。

完整说明见 [docs/cli.md](docs/cli.md)。

## 从源码构建

需要 Rust 1.95.0（`rust-toolchain.toml` 已固定）和 Python 3。字体与翻译等大型构建输入放在外置盘上，用环境变量 `WEAVE_DEV_VOLUME` 指向它的挂载点：

```sh
export WEAVE_DEV_VOLUME=/Volumes/MyDrive

python3 scripts/prepare-fonts.py
python3 scripts/prepare-document-fonts.py
python3 scripts/prepare-i18n.py
python3 scripts/cargo.py run --locked --offline
```

构建输出写到 `$WEAVE_DEV_VOLUME/DevCache/WeaveOffice/target`。只想试命令行，不需要准备字体：

```sh
cargo run -p weave-cli --example weave -- help
cargo test -p weave-cli
```

Windows、macOS 和 Linux 的构建和验证步骤见[打包说明](packaging/README.md)，所需字体见[字体说明](docs/fonts.md)。

## 项目结构

```
src/                  宿主：窗口、文件标签、功能区、弹窗、自动保存与恢复、编辑器适配
crates/
  workspace/          文件类型、标签、未保存状态与保存顺序
  ribbon/             宿主绘制的统一功能区
  font-assets/        共享的开放字体
  system-fonts/       系统字体只扫描一次
  pdf-backend/        PDF 引擎适配
  text-editor/        Markdown 与代码编辑器
  rich-editor/        富文本（HTML）编辑器
  cli/                命令行 weave-office <动词>
vendor/               四个上游编辑器的固定快照（文字、表格、演示、PDF）
integration/          早期集成实验，仅作参考
packaging/ scripts/   打包与构建脚本
tests/                宿主回归测试
```

## 文档

- [产品目标与实施规划](PLAN.md)
- [v0.1.5 评审、复现步骤与修复](docs/review-v0.1.5.md)
- [编辑器、窗口和命令行性能基准](docs/performance.md)
- [验收记录](docs/acceptance.md)：自动测试、实际操作验证与剩余工作
- [命令行](docs/cli.md) · [PDF 编辑能力](docs/pdf-capabilities.md) · [字体](docs/fonts.md) · [界面语言](docs/i18n.md)
- [上游项目、固定版本与接手说明](vendor/README.md)
- [应用图标](assets/app-icon/README.md) · [打包说明](packaging/README.md)

## 致谢与许可

Weave Office 以 [MIT 许可证](LICENSE) 开源。

四种办公文档的编辑能力来自 [WordCraft](https://github.com/storytold/wordcraft)、[GridCraft](https://github.com/storytold/gridcraft)、[DeckCraft](https://github.com/storytold/deckcraft) 和 [PdfCraft](https://github.com/storytold/pdfcraft)，以固定快照形式放在 `vendor/` 下。上游源码以 MIT OR Apache-2.0 授权，各自的 LICENSE、NOTICE 和素材署名保留在对应目录中；Weave Office 使用自己的应用名称和图标。命令行的设计思路参考了 [OfficeCLI](https://github.com/iOfficeAI/OfficeCLI)，不包含其代码。

感谢 [LINUX DO](https://linux.do) 社区的支持与反馈。
