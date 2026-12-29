# 用真实窗口验收保存结果

这组检查覆盖文字、表格、演示和 PDF 的保存与重开。每次使用新目录，避免把旧版产物当成这次的结果。检查程序只读文件，同时比对检查前后的字节和修改时间。

## 准备两个输入

从仓库根目录执行以下命令。脚本只写入 `weave-content-source.pdf` 和 `weave-content-replacement.png`。目标目录已存在时直接停止，保留之前的文件。

```sh
export WEAVE_ACCEPTANCE_DIR="$(mktemp -d)/files"
python3 scripts/prepare-native-ui.py "$WEAVE_ACCEPTANCE_DIR"
```

以下操作均在 Weave Office 的窗口中完成。可以从空白文件开始，也可以通过 `weave-office create` 创建空文件后在窗口中打开。所有结果都保存在上面的目录。操作后关闭相关标签，再打开一次核对。

## 四种文档

1. 在文字文档中粘贴下面三段，保存为 `weave-word.docx`。

```text
Weave 统一工作区验收
文字、表格、演示和 PDF 共享文件标签。
这份内容用于验证保存后重开。
```

2. 在新工作簿的 A1 粘贴以下制表符分隔的区域，保存为 `weave-sheet.xlsx`。检查 D2 和 D3 显示 30 和 60，编辑栏中保留公式。

```text
项目	数量	单价	金额
样例 A	2	15	=B2*C2
样例 B	3	20	=B3*C3
```

3. 在只有一页的演示文稿的标题占位符中输入 `Weave Office 统一办公`，保存为 `weave-slides.pptx`。
4. 在单页 PDF 上添加一条便笺，输入 `Reviewed amount: 123.45` 并提交。保存为 `weave-pdf.pdf`。检查重开后仍能看到批注内容和作者。

## 三种 Office 文档的插图

新建三个空文档。分别用插入图片入口打开系统文件选择器，选择 `weave-content-replacement.png` 一次。表格可用「放置在单元格上方」（Place over Cells）并点击「浏览」（Browse）选图。依次保存为 `weave-image-word.docx`、`weave-image-sheet.xlsx`、`weave-image-slides.pptx`。检查程序会从各文档内读取媒体数据与原文件逐字节比较。请保留 3 × 2 像素的测试输入原样。

## 三份 PDF 副本

每次重新打开 `weave-content-source.pdf`，在「编辑」选项卡中操作。使用「另存为」保留原件。

| 输出文件 | 操作 | 重开后应看到 |
| --- | --- | --- |
| `weave-content-edited.pdf` | 单击原正文，全选文本并用 `Weave edited invoice 678.90` 替换。单击空白处确认。通过「图像」添加准备好的 PNG | 一段新正文，两幅图片，没有批注 |
| `weave-image-edited.pdf` | 右键原图，选择「替换图像」并选取 PNG。顺时针旋转图片 90°，按一次 Shift+→ 和一次 Shift+↓ | 正文不变。新图向右、向下各移动 10 点 |
| `weave-pages-edited.pdf` | 顺时针旋转整页，通过「插入页面」选取上一行的 PDF。定位到第 2 页，删除，再执行一次撤销 | 恢复两页，旋转角分别为 90° 和 0°，两张图片不同 |

普通换图后未绘制的旧资源仍可能保留。涉及敏感内容时，请阅读[分享前检查说明](pdf-capabilities.md#分享文件前检查敏感信息)。

## 用新进程复核

关闭所有测试文件，在同一终端执行以下命令。预期五项通过。缺少任一文件时，按测试名回到对应步骤检查。

```sh
PDFCRAFT_SYSTEM_FONTS=0 cargo test --locked --test native_ui_files -- --ignored
```

测试实现在 [tests/native_ui_files.rs](../tests/native_ui_files.rs)。它能验证文件内容，无法仅凭文件反推出按钮、系统面板或撤销的实际操作过程。验收记录应写明操作系统、应用版本和使用的面板。
