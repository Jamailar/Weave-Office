# 命令行(CLI)

Weave Office 的可执行文件本身就是命令行工具:第一个参数是下面的动词时,不开窗口,直接在四个编辑器的引擎上创建、读取、修改文档。设计目标是让 AI 代理和脚本能可靠地操作文档;思路参考了 [OfficeCLI](https://github.com/iOfficeAI/OfficeCLI)(只借鉴设计,不含其代码)。

给 AI 读的完整说明随程序发布,运行 `weave-office help agent` 即可打印(源文件 [crates/cli/AGENT.md](../crates/cli/AGENT.md))。

## 特殊文件名

文件名以 `-` 开头或与命令重名时，使用 `--` 结束选项。直接在程序名后加 `--` 会在窗口中打开后面的文件。命令行模式下，把 `--` 放在动词和全部选项之后，文件名之前。`set`、`add` 和 `run` 的 `key=value` 参数仍然有效。

```sh
weave-office -- --version help --订单.csv
weave-office get --json --csv-as-text -- --订单.csv '/sheet[1]/A1'
weave-office set --json --dry-run -- --订单.csv '/sheet[1]/B1' text=王
weave-office set --json --out=--副本.csv -- --订单.csv '/sheet[1]/B1' text=王
```

需要以 `--` 开头的选项值时，用 `--out=--副本.csv` 这样的紧连写法。`--dry-run`、`--out` 和 `--json` 放在分隔符之后会被当成普通参数。

## 输出管道

读取端提前关闭、输出磁盘已满等情况可能让脚本收到不完整的结果。这时原本成功的命令会返回退出码 1，参数错误保留退出码 2。命令可能在输出前已完成文件写入。重新执行插入、追加等操作之前，请先检查文件当前内容，避免重复修改。

## 命令

| 命令 | 作用 |
|---|---|
| `create <文件> [--template 名] [--force]` | 按扩展名新建空白文档 |
| `info <文件>` | 类型、页数/工作表/幻灯片、元数据 |
| `view <文件> [outline\|text\|json]` | 带路径的大纲(默认)、纯文本、完整结构 |
| `view <文件> cells [路径]` | 只列出表格中实际有值或公式的单元格，可限定工作表或区域 |
| `find <文件> <关键词> [--json]` | 查找正文、单元格、幻灯片、备注或 PDF 文字，返回路径和位置 |
| `diff <原文件> <新文件> [--json]` | 按行对比源码，或按路径检查同类办公文件里的文字 |
| `merge <原稿> <编辑稿> <审阅稿> [--out 新文件]` | 预览三方文本差异，确认没有冲突后可写出新文件 |
| `get <文件> <路径>` | 读一个节点 |
| `set <文件> <路径> key=value…` | 改节点属性:文字、样式、加粗、颜色、单元格值/格式、版式、旋转等 |
| `add <文件> <父路径> --type 类型 [key=value…] [--after/--before 路径 \| --index N]` | 新增段落/标题/表格/分页符、工作表、幻灯片/文本框、PDF 页/文字 |
| `remove <文件> <路径>` | 删除段落/表格、工作表/清空单元格、幻灯片/形状、PDF 页 |
| `commands <类型\|文件> [关键字\|命令id]` | 列出引擎命令和参数 |
| `run <文件> <命令id> [key=value…] [--params JSON]` | 执行一条引擎命令,有改动才保存 |
| `batch <文件> [--input f.json \| --commands JSON]` | 执行一串命令(默认读 stdin),全部成功才写盘 |
| `export <文件> <输出>` | 另存为 PDF、PNG、CSV、HTML、Markdown、TXT、DOCX 等 |
| `help [agent\|paths\|props\|命令]` | 帮助;`props` 列出 set/add 支持的属性 |

通用选项:`--json`(统一 JSON 信封)、`--out 文件`(写到另一个文件)、`--dry-run`(不写盘)、`--keep-going`、`--save`、`--password`、`--page N`。

类型名:`word`(.docx .odt .rtf .md .txt .html)、`sheet`(.xlsx .ods .csv)、`slides`(.pptx .odp)、`pdf`;也接受 `docx`、`excel`、`ppt` 等别名。

## 输出与错误

`--json` 时成功为 `{"ok":true,"data":…}`,失败为 `{"ok":false,"error":{"code","message","suggestion","candidates","details"}}`;退出码 0 成功、1 失败、2 用法错误。错误码:`usage`、`not_found`、`exists`、`unsupported_format`、`unknown_command`(`candidates` 给出最相近的命令 id)、`invalid_params`、`invalid_path`、`password_required`、`open_failed`、`batch_failed`(`details.results` 列出每一步的状态)、`io`、`engine`。

## 路径

1 起算,`/` 是整个文档。文字:`/body/p[N]`、`/body/table[N]`、`/body/block[N]`;表格:`/Sheet1`、`/Sheet1/B2`、`/Sheet1/A1:C10`、`/sheet[N]`;演示:`/slide[N]`、`/slide[N]/shape[M]`、`shape[@id=…]`、`shape[@name=…]`;PDF:`/page[N]`。`view <文件> outline` 会列出正文顶层路径。

`set`/`add`/`remove` 是对引擎命令的组合(定位光标、选中、格式化),效果与在编辑器里同样操作一致;回复里带 `commands` 字段列出实际执行的引擎命令,`set`/`add` 还返回改动后的节点。batch 里也能混用:`{"set":路径,"props":{…}}`、`{"add":父路径,"type":…,"props":{…},"after":…}`、`{"remove":路径}`。

注意:引擎命令的参数沿用各引擎自己的约定,例如演示命令里的 `index`/`at` 从 0 开始,PDF 工具的 `page` 从 1 开始。

## 查找文本

```sh
weave-office find 合同.docx "付款期限" --json
weave-office find 预算.xlsx SUM --formulas --limit 20 --json
weave-office find 明细.csv 0007 --csv-as-text --whole-word --json
weave-office find 汇报.pptx Weave --match-case --json
weave-office find 说明.pdf --json -- --draft
weave-office find 笔记.md "## 待办" --source --json
```

`find` 只读文件。关键词按字面匹配，默认按 Unicode 小写形式比较。`--match-case` 区分大小写，`--whole-word` 排除紧邻字母、数字或下划线的结果。各处匹配不重叠，不跨段落或单元格。要查找以 `--` 开头的文本，请先写完选项，再加 `--` 和关键词。

| 输入 | 默认查找范围 | 定位方式 |
|---|---|---|
| 文字文档 | 正文段落和表格单元格的直接段落，不深入嵌套表格 | 可将 `path` 交给 `get`，例如 `/body/table[1]/row[2]/cell[3]/p[1]` |
| 表格 | 可见工作表中实际有值的单元格和溢出结果 | `/sheet[2]/Q153`。`--formulas` 查包含 `=` 的可读公式，跳过受保护的隐藏公式 |
| 演示 | 文本框、组合内对象、表格和演讲者备注 | `path` 指向幻灯片或外层对象，`field` 中的子对象、行、列从 1 起算 |
| PDF | 允许复制且有文本层的页面 | `/page[2]`。不对图片做文字识别 |

默认最多返回 100 处。`--limit N` 可设为 1 到 10,000。无匹配时命令仍成功。JSON 中的 `count` 是 `matches` 的条数，确认仍有后续匹配时 `truncated` 才为真。无 `--json` 时每个结果占一行，按制表符分隔路径、字段、行列和摘要。

每个结果的 `line` 和 `column` 从字段内的第 1 行、第 1 列起算，列按 Unicode 标量值计数。`startByte` 到 `endByte` 指向原字段中的 UTF-8 字节范围，从 0 开始，不含末端。`previewStartByte` 到 `previewEndByte` 标出摘要中的对应部分。长摘要带省略号，写回前请用 `get` 重新读取完整字段。

`--source` 可直接查找 64 MiB 以内的文本、代码、HTML 或 Markdown 源码，包括标记和注释。返回的 `kind` 为 `source`，另有 `encoding` 和 `bom`。此时 `/` 和 `source` 代表整份解码文本，字节位置按去除 BOM 后的 UTF-8 文本计算，保留原换行符。UTF-16 文件的磁盘字节位置与这里的结果不同。该模式独立于文档路径，不与 `--formulas`、`--csv-as-text` 或 `--password` 同用。

## 对比两个文件

```bash
weave-office diff 初稿.md 终稿.md --json
weave-office diff 合同原件.docx 合同修订.docx --limit 40
weave-office diff 原表.xlsx 修订.xlsx --formulas --json
weave-office diff 旧订单.csv 新订单.csv --csv-as-text --json
weave-office diff 旧订单.csv 新订单.csv --source
```

对比只读。执行成功时退出码为 0，即使发现差异也一样。检查 `data.equal` 判断比较范围内的内容是否一致。`total` 是全部差异数，`count` 是本次返回的条数，`truncated` 表示还有未返回的差异。默认返回前 100 条，`--limit` 可取 1 至 10000。终端缩短超过 240 个字符的片段，`--json` 保留返回项的完整内容。

| 范围 | 判定方式 |
| --- | --- |
| 纯文本、源码、Markdown 和 HTML | 按行比较，统一为 LF 后保留最后一行是否有换行。`byteEqual` 另行核对文件字节。`beforeFormat`、`afterFormat` 分别给出编码、BOM 和换行方式。 |
| 文字、演示、PDF | 按 `find` 能读取的路径和字段核对文字。包括表格单元格里的直接段落、形状、备注及允许复制的 PDF 页。 |
| 电子表格 | 默认按工作表序号和单元格位置比较显示文字。加 `--formulas` 时只检查可见公式。隐藏的工作表不参与。CSV、TSV 可用 `--csv-as-text` 按文本读入单元格，也可以用 `--source` 按行对比。 |

`changes` 中每项包含 `op`（`add`、`remove` 或 `change`）和 `before`、`after`。源码差异给出两侧的起始行号 `beforeLine`、`afterLine` 和行数 `beforeLines`、`afterLines`，行号从 1 开始，行数为 0 时指向插入位置。办公文件返回 `path` 和 `field`，缺失一侧为 `null`。字段按位置配对，插入段落等操作可能使后续位置整体变化。结果不验证样式、图片或视觉版式。

每份输入最多比较 4 MiB 文本和 10 万行或字段。超出上限时返回 `too_large`。源码同时检查原始大小和解码后大小。两份加密办公文件可用同一个 `--password` 打开。禁止复制的 PDF 不会输出正文。

## 三方合并文本

两个人各自修改了同一份文本时，把共同原稿放在第一个参数，本地编辑稿放第二个，另一人的审阅稿放第三个。命令按行检查三份源码，包括最后一行末尾有没有换行。纯文本、代码、Markdown 和 HTML 都可以用。CSV 和 TSV 按源码行处理，多行字段也可能跨越差异组。合并结果仍需检查文件语法和业务含义。

```sh
weave-office merge 原稿.md 编辑稿.md 审阅稿.md --json
weave-office merge 原稿.md 编辑稿.md 审阅稿.md --out 新稿.md --dry-run --json
weave-office merge 原稿.md 编辑稿.md 审阅稿.md --out 新稿.md --json
```

省略 `--out` 时只预览。成功读取并完成对比就返回 0，脚本应检查 `data.clean` 和 `data.conflicts`。独立修改会合并，两边相同的改动只取一次。重叠改动，或紧贴替换区域的插入，可能需要手动选择。`changes` 中的 `kind` 分为 `local`、`other`、`identical` 和 `conflict`。每组的 `base`、`local`、`other` 分别列出从 1 开始的起始行 `line`、行数 `lines` 和统一为 LF 的 `text`。行数为 0 表示插入位置。

`--limit` 默认显示 100 组，允许 1 到 10,000。`total` 和 `conflicts` 统计所有改动。`truncated` 表示只显示部分改动，不会截断新文件。每份输入的原始字节和解码后文本均限 4 MiB，最多 10 万行。Office 和 PDF 请使用 [`diff`](#对比两个文件) 核对可见内容。

`--out` 只允许新路径，不支持 `--force`。有冲突时退出码为 1，错误码为 `merge_conflict`，`error.details` 给出预览，文件中不会写入冲突标记。写出前会复查三份输入。检测到路径改指、内容变化、读取失败或目标已存在时会停止。`--dry-run` 配合 `--out` 可检查目标和编码，不会创建文件。

输出沿用编辑稿的编码和 BOM。保留行使用原来的换行符，替换行沿用对应行的换行符，多出的行使用编辑稿的默认换行符。如果该编码无法无损表示新增字符，请先把编辑稿另存为 UTF-8，再重新检查。`written` 为 `true` 时表示已写出新文件。

## 读写 Word 表格

先用 `get` 查看一行，再按返回的路径修改单元格。以下命令在空目录创建一张发货单，把编号 00123 写到第二行第三个单元格。

```sh
weave-office create 发货单.docx
weave-office add 发货单.docx /body --type table rows=2 cols=3
weave-office get 发货单.docx '/body/table[1]/row[2]' --json
weave-office set 发货单.docx '/body/table[1]/row[2]/cell[3]' text=00123 align=center
```

行号、单元格序号和段落序号都从 1 开始。`cell[C]` 按行内实际存储的单元格计数，与 `get` 返回的 `cells` 顺序一致。遇到合并或省略列，先核对 `gridColumn`（起始网格列）、`span`（跨列数）和 `verticalMerge`。纵向合并请编辑起始单元格（`restart`），后续行的占位单元格（`continue`）只读。

单元格只有一个段落时，可以直接给它设置正文段落支持的文字和格式。若有多个段落或嵌套表格，请用 `get` 查看单元格，在 `paragraphs` 里选择具体路径。这里的 `p[P]` 只统计直接属于这个单元格的段落，跳过嵌套表格。`nestedTables` 给出直接嵌套的表格数。

下面的批处理先写两段文字，再单独把第二段加粗。一次写入多段时，指定的段落样式、对齐方式和字符格式会作用于整次写入的内容。要清空指定段落的文字，可使用 `text=`。

```sh
weave-office batch 发货单.docx --json <<'JSON'
[
  {"set":"/body/table[1]/row[2]/cell[3]","props":{"text":"00123\n已发货","align":"center"}},
  {"set":"/body/table[1]/row[2]/cell[3]/p[2]","props":{"bold":true}},
  {"get":"/body/table[1]/row[2]/cell[3]"}
]
JSON
```

## 读取稀疏表格

```sh
weave-office view 报价.xlsx cells --json
weave-office view 报价.xlsx cells '/sheet[1]/B2:Z50000' --json
weave-office view 报价.xlsx cells '/华东' --json
```

返回的 `count` 是记录总数。`sheets` 按工作簿顺序排列，每张表包含 `name`、`path`、`range` 和按行列排序的 `cells`。每条记录有可用于 `get` 的 `path`、单元格地址 `cell`、实际值 `value`、显示文本 `text` 和公式 `formula`。动态数组的溢出值也会列出。只含样式、批注或图片的空格子不占记录，详细信息可用 `get` 读取。

`cells` 一次最多返回 100,000 条记录，超过时会提示按范围拆分。需要保留空格子时用 `view 报价.xlsx text`。它输出制表符分隔的矩形，每张表的上限是 1,000,000 个位置。

## 矩阵和参数检查

```sh
weave-office set 报价.xlsx /Sheet1/B2 'values:=[[1,2],[3,4]]' --dry-run --json
weave-office set 报价.xlsx /Sheet1/B2:C3 'values:=[[1,2],[3,4]]' --json
```

单个地址允许矩阵向右和向下展开。显式范围限制写入，`C3:B2` 和 `B2:C3` 都从 B2 开始。`B2:B2` 只允许一个值。数值、文字、布尔值和 `null` 可作为元素。越过选区或工作表边界、空行、对象、同时传入 `value` 和 `values` 都会被拒绝。将公式作为 `value` 传入，例如 `'value==SUM(B2:C3)'`。

### 原样保存编号和以等号开头的文本

默认的 `value` 和 `values` 会像在表格里输入一样识别数字、日期和公式。一个订单号用 `text=`，批量写入外部数据用 `values` 搭配 `literal=true`。

```sh
weave-office set 报价.xlsx /Sheet1/A2 text=000123 --json
weave-office set 报价.xlsx /Sheet1/A3 'values:=[["6222000000001234567","=1+1",3.5,true,null]]' literal=true --json
```

第二条命令保留前两列的字符串，`=1+1` 不会计算。后三列分别写入数值、布尔值并清空原有内容。长编号请在 JSON 里加双引号，数值本身受电子表格精度限制。`batch` 也支持 `"props":{"text":"000123"}` 和 `"props":{"values":[["001","=A1"]],"literal":true}`。一次只能选用 `text`、`value`、`values` 其中一项，`literal` 只与 `values` 搭配。

### 导入和修改 CSV 与 TSV

```sh
weave-office get 订单.csv '/sheet[1]/A2:D2' --csv-as-text --json
weave-office export 订单.csv 订单.xlsx --csv-as-text
weave-office set 明细.tsv '/sheet[1]/B2' 'text=已发货' --out 更新.tsv
```

默认按表格规则识别数字、日期和布尔值。`--csv-as-text` 把每个非空字段当作文本读入，保留 `000123`、19 位订单号、`4.00` 和以 `=` 开头的字符串。适用于 `info`、`view`、`get`、`export` 和编辑命令。该选项只控制读入，写入新值时仍可用 `text` 和 `literal` 指定文本。

原地修改或用 `--out` 写入同扩展名的副本时，保留未改字段的原文、引号、尾部空字段、空行和各行的原换行符。支持 UTF-8（可带 BOM）和带 BOM 的 UTF-16 LE、BE。CSV 延用读入时识别的逗号、分号或制表符，TSV 固定用制表符。如果无法安全保留编码、分隔符或多个工作表，命令会报错并保留原文件。旧编码请先用对应编码转换成 UTF-8。

显式 `export` 到 CSV 或 TSV 会从 A1 到活动表已用区域的末尾导出显示值，使用 UTF-8 和 CRLF。需要保留单元格类型、公式或样式时，请使用 XLSX。CSV 和 TSV 没有单元格类型，其他表格软件重新打开时可能再次识别数字、日期和公式。

不要重复选项、同名参数或 JSON 字段。缺少值、额外的批处理字段和不适用于当前操作的选项会报错。名称或口令以 `--` 起头时使用 `--选项=值` 的形式。连续的 `get` 共享段落和表格位置索引，每次编辑或引擎命令都会使索引失效。

## 写盘

每次调用都会重新打开文件，光标和选区只在本次调用中有效。有依赖关系的编辑步骤应放进同一个 `batch`。某一步失败时，即使指定了 `--keep-going`，也不会保存这一批修改。

一次批处理只编辑最初打开的文档。可以在同一工作簿内切换工作表。`file.open`、`file.new` 等切换到另一份文档的步骤会失败，避免把另一份内容写回原文件。对导入的旧格式或带打开密码的工作簿，请使用 `--out 副本.xlsx`。副本不带密码保护。

- 用 `--dry-run` 在内存中试做编辑。`create`、`export` 和显式指定的 `--out` 在试运行时会检查目标路径和输出格式。实际写入时才会验证转换能否成功。
- 用 `--out 副本.docx` 保存编辑结果。`--out` 和 `export` 的目标都必须与输入文件分开，通过符号链接指向原文件也会被拒绝。
- `batch`、`run --dry-run` 和 `run --out` 会拒绝 `file.save` 等自行写盘的引擎命令。需要导出时，在编辑成功后单独调用 `export`。

创建、保存和导出会先在目标目录下的临时子目录中生成同名文件，写入成功后再移到目标位置。`create` 默认保留已有文件，只有显式传入 `--force` 才允许覆盖。

使用 `--out` 或 `export` 时，命令会在打开文档前记录副本路径和已有文件的版本。写入前再次核对目标。处理过程中出现同名文件、目标被其他程序修改、文件改为只读或符号链接改指时，命令会停止写入。

覆盖已有文件时，命令会尝试取得独占锁。若文件被锁定，命令会返回 `file_busy`。在 Windows 上，检查原件或已有输出时遇到的共享冲突和区域锁也会返回这个错误。发现内容或路径指向改变时会返回 `file_changed`。遇到这两种错误，请先等文件可用，再重新读取并核对最新内容，或用 `--out` 写到新位置。直接循环重试可能覆盖他人的改动。

在支持交换文件的 Linux 和 macOS 文件系统上，命令会在交换后核对被替换的文件。Windows 使用 `ReplaceFileW` 并核对备份。发现其他程序抢先写入时，会尝试还原外部文件。如果还原过程中再次发生冲突，错误提示会给出保留副本的 `.weave-…` 目录。请检查原路径和该目录，另存所需版本后再清理。

有些网络共享、旧文件系统可能不支持锁或交换操作。回退到普通重命名时，最后一次核对与替换之间仍有很短的间隔。请避免多个程序同时写同一文件。

命令行参数需要能表示成 Unicode。遇到不可解码的文件名或参数时会报告序号并以状态码 2 退出，避免把命令作用到另一个拼写相似的文件。

原地编辑 `.txt` 和 `.text` 会保留已识别的编码、BOM 和换行方式。混合换行时，行数不变就按原行号保留行尾。增删行时，先匹配文件开头和末尾未变的行，新增行沿用前一行的行尾，在文件开头插入时沿用原首行的行尾。多处修改、排序或连续重复行可能有不止一种匹配方式，请核对改动区域的行尾。

无法无损编码时会保留原文件。需要转换为 UTF-8 时可显式使用 `--out 新文件.txt`，文本导出使用 CRLF。Markdown 等带格式文件仍通过各自的格式引擎读写。

命令行用文字处理引擎编辑纯文本。引擎将 U+FFFC 视为嵌入对象的占位符，还会过滤制表符、回车和换行以外的控制字符。原文含有这类字符时，原地保存会返回 `encoding`，避免修改一行时丢失另一行的字符。将它们作为新文字插入纯文本时会返回 `invalid_params`。若要按字面保留这些字符，请在桌面版的纯文本编辑器中操作。改为 UTF-8 也无法消除引擎对字符的限制。

### 选择输出格式

输出格式由目标文件的扩展名决定。当前引擎不支持的格式会返回 `unsupported_format`，已有目标文件会保留。

- 电子表格支持保存为 XLSX。另存到其他目录时，会按最终文件所在的目录调整指向其他工作簿的相对链接。XLS 和 ODS 只支持导入，编辑后可加 `--out 新表.xlsx`。
- 演示文稿可保存为 PPTX。PPT、PPTM 和 ODP 只支持导入。导出单页图片可用 `weave-office export 演示.pptx 第2页.png --page 2`，也支持 JPEG。暂不支持导出 SVG。
- PDF 编辑后可用 `--out 副本.pdf` 保存。转成其他格式请用 `export`，支持 PNG、TXT、DOCX、PPTX、RTF、HTML 和 Markdown。导出 PNG 时可用 `--page` 指定页码，从 1 开始。
- 用 `weave-office export 合同.pdf 合同.txt` 提取允许复制的文本层。按原顺序写入各页，页间插入换行、换页符和换行（`\n\f\n`），保留空白页的位置。多页提取时只保留少量页面的字形，导出失败时不会把部分结果发布为目标文件。`view 合同.pdf text` 也按这一顺序返回全文。

## 实现

代码在 [crates/cli](../crates/cli)(`weave-cli`),只依赖四个引擎(`wordcraft-engine`、`gridcraft-engine`、`deckcraft-engine`、`pdfcraft-automation`),不依赖界面。`src/main.rs` 在第一个参数是动词且不是现有文件时转交给它,所以不增加第二个可执行文件。开发时可以不构建整个 App:`cargo run -p weave-cli --example weave -- help`。测试:`cargo test -p weave-cli`。

命令行每次重新打开磁盘上的文件，无法读取桌面窗口中尚未保存的修改。
