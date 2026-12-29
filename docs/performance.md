# 编辑器、窗口和命令行性能基准

## v0.1.11 前台窗口空闲时的 CPU 占用

打开文档，保持键盘焦点，停止输入 12 秒，再连续采样 5 秒。表中是三轮的中位数，单位为平均占用的逻辑 CPU 核数。1.0 表示进程所有线程合计用了相当于一个逻辑核心的 CPU 时间。每轮都启动独立进程，第二轮交换新旧版顺序。[原始记录](benchmarks/idle-focused-019-011.json)保留了 48 次采样的时钟滴答和实际时长。

| 窗口 | v0.1.9 正式包 | v0.1.11 本地优化构建 |
| --- | ---: | ---: |
| 首页 | 0.0000 | 0.0000 |
| 纯文本 | 0.2056 | 0.0020 |
| Markdown | 0.0800 | 0.0020 |
| HTML | 0.0020 | 0.0000 |
| DOCX | 0.8627 | 0.1118 |
| XLSX | 0.0000 | 0.0020 |
| PPTX | 0.0000 | 0.0000 |
| PDF | 0.0020 | 0.0020 |

后台检查由一个线程计时，文件未变时不再为它重绘应用窗口。纯文本和 Markdown 的光标在闲置约 10 秒后保持可见，一输入就恢复闪烁。Word 仍然闪烁，闲置时省去渐变的中间帧。这次用的本地版本已经包含这两项调整，之后又补充了合并窗口的快捷键。采样时没有打开合并窗口。

测量使用 Linux x64、Xvfb 和软件渲染。每秒 100 个时钟滴答，5 秒内多一个滴答约为 0.002 核。0 表示本轮没有测到增加。小到一个滴答的差别不足以判断快慢。旧版纯文本三次分别用了 33、103、105 个滴答，波动较大。测试期间同一主机还有编译和文档检查任务。结果反映这些小样本窗口的进程开销，不能用来估算整机功耗或电池续航。

复测需要 `xwininfo`、`xvfb-run` 和 Python 的 `python-xlib`。脚本验证窗口属于待测进程，在每次采样前后检查焦点，并核对文件没有被修改。旧的 v0.1.5 对 v0.1.6 数据没有主动设置焦点，测量条件不同。

```sh
xvfb-run -a -s "-screen 0 1280x860x24 -noreset -nolisten tcp" \
  python3 scripts/bench-idle.py --focus --warmup 12 /path/v019/weave-office /path/v011/weave-office > idle.json
python3 scripts/bench-idle.py --verify docs/benchmarks/idle-focused-019-011.json --focus --warmup 12
```

## v0.1.6 到 v0.1.11 的稀疏表格导出

用 v0.1.6 的 Linux x64 正式包和 v0.1.11 的本地优化构建对照。每份工作簿只在 A1 和右下角有值。两个版本都要把完整矩形写到新路径。固定在逻辑 CPU 2，每版预热一次，交替先后顺序各测 8 次。中位数包括进程启动、打开 XLSX、导出、同步、发布文件和读取 JSON 回复。计时后逐字节核对输出和原文件。

| 位置和原始样本 | 格式，行 × 列 | v0.1.6 | v0.1.11 | 耗时比 |
| --- | --- | ---: | ---: | ---: |
| [临时目录，overlay](benchmarks/export-016-011.jsonl) | CSV 30,000 × 26 | 78.43 ms | 16.86 ms | 4.65 倍 |
| overlay | CSV 2,400 × 16,384 | 2,998.41 ms | 107.39 ms | 27.92 倍 |
| overlay | TSV 1,200 × 16,384 | 1,540.20 ms | 51.75 ms | 29.76 倍 |
| [内存文件系统，tmpfs](benchmarks/export-tmpfs-016-011.jsonl) | CSV 30,000 × 26 | 64.14 ms | 9.31 ms | 6.89 倍 |
| tmpfs | CSV 2,400 × 16,384 | 2,773.46 ms | 19.88 ms | 139.52 倍 |
| tmpfs | TSV 1,200 × 16,384 | 1,456.45 ms | 15.81 ms | 92.11 倍 |

这组复测沿用 v0.1.7 的导出工作负载。宽表 CSV 的新版耗时在 overlay 上为 71.93 到 170.40 ms，在 tmpfs 上为 17.54 到 26.19 ms。内存文件系统减少了写盘等待。绝对耗时受主机和存储负载影响，不同批次的倍数不能相乘。这些数据只适用于表中列出的稀疏导出，不能推算日常打开、保存或密集表格的速度。

```sh
taskset -c 2 python3 scripts/bench-cli.py /path/v016/weave-office /path/v011/weave-office --export --repeats 8
TMPDIR=/dev/shm taskset -c 2 python3 scripts/bench-cli.py /path/v016/weave-office /path/v011/weave-office --export --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/export-016-011.jsonl --export --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/export-tmpfs-016-011.jsonl --export --repeats 8
```

## v0.1.10 多页 PDF 提取与导出

在 Linux x64 上用两份本地优化构建处理同一个 512 页 PDF。每页有一个标题和 44 条采购明细，共 22,528 条。ReportLab 4.4.9 负责造样本，脚本从原始明细独立拼出正文、大纲和导出文件的预期字节，逐次核对。每个操作先预热一对，再交替先后顺序跑 8 对独立进程。表内给出耗时和进程峰值常驻内存的中位数。

| 逻辑 CPU | 操作 | v0.1.9 耗时 | v0.1.10 耗时 | v0.1.9 峰值 | v0.1.10 峰值 |
| --- | --- | ---: | ---: | ---: | ---: |
| 0–3 | 提取正文 | 495.08 ms | 395.27 ms | 242.25 MiB | 41.69 MiB |
| 0–3 | 查看大纲 | 471.72 ms | 361.81 ms | 242.90 MiB | 40.57 MiB |
| 0–3 | 导出 TXT | 419.56 ms | 389.66 ms | 242.47 MiB | 40.85 MiB |
| 2 | 提取正文 | 1483.10 ms | 1040.11 ms | 220.49 MiB | 31.75 MiB |
| 2 | 查看大纲 | 1741.15 ms | 1053.29 ms | 222.75 MiB | 30.44 MiB |
| 2 | 导出 TXT | 1377.59 ms | 1039.07 ms | 220.13 MiB | 30.44 MiB |

新版逐页释放字形，按页码汇合各线程的文本结果，导出的 1,543,493 字节分段写入临时文件。正文和大纲命令还会保留需要输出的文字。测试含进程启动、读入和输出，排除造样本和核对结果的时间。这里用的是带文本层的规则明细表，复杂字体、图片和扫描文档的开销可能不同。两组原始记录均保留了共享主机上的慢样本，见[四个逻辑 CPU](benchmarks/pdf-text-4cpu-019-010.json)和[单个逻辑 CPU](benchmarks/pdf-text-1cpu-019-010.json)。

```bash
taskset -c 0-3 python3 scripts/bench-pdf-text.py /path/to/old /path/to/new > pdf-four.json
taskset -c 2 python3 scripts/bench-pdf-text.py /path/to/old /path/to/new > pdf-one.json
python3 scripts/bench-pdf-text.py --check docs/benchmarks/pdf-text-4cpu-019-010.json
python3 scripts/bench-pdf-text.py --check docs/benchmarks/pdf-text-1cpu-019-010.json
```

## v0.1.9 文本和 Markdown 编辑器

下列测试对比 v0.1.8 和 v0.1.9 的本地优化构建。测试机运行 Linux x64，处理器为 AMD EPYC 9V74，使用 Rust 1.95.0 和 egui `6d518fc7`。每个示例固定在逻辑 CPU 2，先预热一对，再做 8 轮，每轮交换新旧版本的运行顺序。表中是各版中位数，耗时比按舍入前的数值计算。大文件和文件夹侧栏的图形测试用 egui 生成界面与三角网格，不含显卡绘制、系统合成或把文字送入操作系统剪贴板的时间。

### 大文件的显示、编辑与内存

[6 组样本和每轮测量](benchmarks/large-018-019.json)来自 `large_text_perf`。每份文档每轮单独启动一个进程，直接从内存打开。示例在加载、前两帧、空闲重绘、定位、输入、撤销、全选和复制各阶段分别计时。跳转到全文 90% 处用两个画面更新来完成并核对光标位置，输入“中”后核对全文和修改标志，撤销后再次核对。复制时检查 egui 发出的文字与输入逐字相同。

| 样本 | 首帧，旧版 → 新版 | 第二帧，旧版 → 新版 | 撤销后的进程峰值内存，旧版 → 新版 |
| --- | ---: | ---: | ---: |
| Rust 源码，24,000 行 | 1,883.65 → 23.50 ms | 2,597.54 → 1.98 ms | 1,031.55 → 34.22 MiB |
| 英文编号文本，24,000 行 | 473.69 → 18.79 ms | 590.95 → 1.66 ms | 828.40 → 32.97 MiB |
| 中文工单，24,000 行 | 686.37 → 23.39 ms | 649.47 → 2.44 ms | 544.59 → 34.33 MiB |
| 同一份工单，窗口宽度 475 点 | 745.44 → 23.97 ms | 854.32 → 2.21 ms | 530.68 → 34.29 MiB |
| 完全相同的 24,000 行 | 16.70 → 17.70 ms | 13.84 → 1.87 ms | 28.33 → 27.79 MiB |
| Markdown 任务，12,000 行 | 653.38 → 725.25 ms | 777.87 → 1.48 ms | 455.90 → 260.51 MiB |

在 1,776,000 字节的源码样本中，每轮先把前两帧耗时相加，再取 8 轮中位数，得到 4,481.19 和 25.34 ms，约相差 177 倍。第一帧只计算可见范围附近和特殊行的完整字形，第二帧可以复用排版。跳转耗时从 16.83 降到 9.12 ms，输入从 163.25 降到 22.80 ms，撤销从 145.10 降到 11.11 ms。进程内存取自 `/proc/self/status` 的 `VmHWM`，包括示例本身及校验副本。全选和复制要处理整篇文档，两步合计的中位数从 1,023.83 降到 100.83 ms，源码样本的进程峰值从 1,203.21 降到 159.92 MiB。实际应用还有系统字体、宿主和其他标签的开销。

等宽源码和反复出现的编号模式便于复用行排版。完全相同的行原本就能命中缓存，第一帧耗时相近。Markdown 仍逐行排版，首帧从 653.38 增至 725.25 ms，前两帧合计的中位数从 1,622.09 降到 726.76 ms。示例使用 egui 内置字体，旧版在启动后为相同的字体注册新名称，第二帧因此会重新排版。新版省去了这一步，桌面宿主则在窗口启动时一并准备所需的字体。[实际窗口的复测](acceptance.md)没有显示出相同幅度的启动加速。

Markdown 样本全选从 100.08 增至 158.81 ms，复制从 820.28 降至 149.58 ms。两步合计的中位数从 938.30 降至 313.85 ms，复制后的进程峰值从 469.29 降至 439.75 MiB。长选区现在保留中间部分的排版，复制时仍取全部源码。选区碰到表格时会显示源码，以便选中单元格内的文字。这里的数字也不能外推到超长单行或读屏模式。

### 文件夹搜索

[逐轮读数](benchmarks/folder-018-019.json)来自 `folder_perf`。前两项在临时文件夹中生成 2,001 个匹配行，打开搜索侧栏。首帧从收到结果的那次界面更新开始计时，不计后台扫描等待时间。收集 6 帧后，发送 31 次滚动事件并取中位数。其余各项从已打开的内存文本中搜索，每个进程收集 9 组计时，不访问磁盘。每项均校验返回行数，并对两处命中逐一验证行号。

| 场景 | v0.1.8 | v0.1.9 | 耗时比 |
| --- | ---: | ---: | ---: |
| 首次显示 2,000 行结果 | 94.187 ms | 3.197 ms | 29.46 倍 |
| 滚动结果列表，每帧 | 1.638 ms | 0.178 ms | 9.20 倍 |
| 98,000 行中找不到 `missing` | 19.021 ms | 0.176 ms | 107.85 倍 |
| 同一文本中找不到“延误” | 20.219 ms | 0.739 ms | 27.35 倍 |
| 首尾各有一处匹配 | 19.426 ms | 2.539 ms | 7.65 倍 |
| 连续命中，返回前 2,000 行 | 0.389 ms | 0.244 ms | 1.60 倍 |

新版本按完整行分块跳过没有匹配的内容，列表只排版可见行附近的结果。关键词很常见时，收集、生成和保存摘要仍需逐行处理。磁盘搜索还要枚举目录、读取和解码文档。

### 查找与编辑

[查找测试](benchmarks/search-018-019.json)按字面忽略大小写查找，包含分配、收集和释放结果的耗时。混排样本将 `项目 No. 12, Straße, 周报` 加换行重复 32,000 次。两版都调用 `edit::find_all` 并核对命中数量。该接口最多收集 100,000 处，编辑器查找栏使用单独的位置索引，可以继续导航到第 100,001 处及以后。

| 场景 | v0.1.8 | v0.1.9 | 耗时比 |
| --- | ---: | ---: | ---: |
| 中英混排，找不到 `Hello` | 4,959.021 μs | 14.226 μs | 348.59 倍 |
| 同一文本，找不到“结算单” | 4,881.720 μs | 130.990 μs | 37.27 倍 |
| “项目”命中 32,000 次 | 5,284.252 μs | 467.975 μs | 11.29 倍 |
| 对 `straße` 做全词匹配 | 5,732.322 μs | 606.974 μs | 9.44 倍 |
| 含多字符小写映射 | 5,055.347 μs | 2,332.698 μs | 2.17 倍 |
| 因单词边界不符跳过命中 | 1,276.360 μs | 1,108.803 μs | 1.15 倍 |

[编辑与重绘测试](benchmarks/editor-018-019.json)的第一项在内存中追加一个字符再撤销，包含修改状态的检查，不含界面和文件写入。第二项修改 1,500 个不同变量名中的第一个，随后执行两帧。重绘测试只计算 egui 界面更新，不包含生成三角网格。每个进程先预热 4 次，再测 9 组，每组持续至少 15 ms，使用每组单次平均耗时的中位数。

| 场景 | v0.1.8 | v0.1.9 | 耗时比 |
| --- | ---: | ---: | ---: |
| 24,000 行源码，追加后撤销 | 21.995 μs | 0.135 μs | 162.93 倍 |
| 1,500 行，编辑和空闲重绘 | 1,214.776 μs | 921.009 μs | 1.32 倍 |
| 重绘 3,000 行代码 | 82.177 μs | 77.114 μs | 1.07 倍 |
| 重绘 2,000 个任务框 | 79.215 μs | 71.506 μs | 1.11 倍 |
| 重绘 1,000 行表格 | 78.805 μs | 70.725 μs | 1.11 倍 |
| 重绘 2,000 个标题和大纲 | 136.263 μs | 123.003 μs | 1.11 倍 |

追加并撤销时，编辑器在回到保存点后可以避免全文比较。小文档的编辑和重绘很快就能命中排版缓存，收益较小，也容易受到系统负载影响。

### 如何复测

在分别检出两个版本的目录中使用同一份 v0.1.9 示例源码。将 `crates/text-editor/examples/` 下的 `timing/`、`large_text_perf.rs`、`search_perf.rs`、`folder_perf.rs` 和 `editor_perf.rs` 复制到旧版对应的示例目录，两边分别构建。保留各自的库源码和锁文件。下列命令中的 `/path/v018` 和 `/path/v019` 指向两次构建的示例输出目录。大文件脚本从 Linux 的 `/proc` 读取峰值内存。其他测试在不支持固定 CPU 的系统上可去掉 `--cpu 2`。

```sh
cargo build --release --locked -p weave-text-editor --examples
python3 scripts/bench-large-text.py /path/v018/large_text_perf /path/v019/large_text_perf --cpu 2 --rounds 8
python3 scripts/bench-editor.py /path/v018/search_perf /path/v019/search_perf --mode search --cpu 2 --rounds 8
python3 scripts/bench-editor.py /path/v018/editor_perf /path/v019/editor_perf --mode editor --cpu 2 --rounds 8
python3 scripts/bench-editor.py /path/v018/folder_perf /path/v019/folder_perf --mode folder --cpu 2 --rounds 8
```

重新核对原始读数和中位数只需 Python 标准库。

```sh
python3 scripts/bench-large-text.py --verify docs/benchmarks/large-018-019.json --cpu 2 --rounds 8
python3 scripts/bench-editor.py --verify docs/benchmarks/search-018-019.json --mode search --cpu 2 --rounds 8
python3 scripts/bench-editor.py --verify docs/benchmarks/editor-018-019.json --mode editor --cpu 2 --rounds 8
python3 scripts/bench-editor.py --verify docs/benchmarks/folder-018-019.json --mode folder --cpu 2 --rounds 8
```

## v0.1.8 批量打开文本文件和关闭窗口

启动时传入一组只有一行文字的 UTF-8 文件。新版给连续打开的文本和 Markdown 文件分组，处理完每个文件后检查一次时间，累计到 6 毫秒或 24 份后让出窗口。单个文件的读取可能超过 6 毫秒。关闭时先检查整组文档，仅切换到需要确认的标签。窗口移除任何标签之前，还会再次检查后台任务和刚变成未保存的文档。

下表对比两份本地优化构建。v0.1.8 的样本来自加入分组打开和批量关闭后的代码，保留了两个可执行文件的 SHA-256。测试使用 Linux x64、Xvfb、软件渲染和独立的临时配置。每版各预热一次，再交替顺序测 8 轮，取中位数。每轮检查正常退出和写回的最近文件，全部测完逐一核对源文件。

| 文本文件 | 时段 | v0.1.7 | v0.1.8 | 耗时比 |
| ---: | --- | ---: | ---: | ---: |
| [120 份](benchmarks/tab-window-017-018.json) | 启动到标题显示最后一份文件 | 2,871.56 ms | 311.67 ms | 9.21 倍 |
| 120 份 | 发送关闭事件到进程退出 | 4,044.20 ms | 51.59 ms | 78.40 倍 |
| [240 份](benchmarks/tab-window-240-017-018.json) | 启动到标题显示最后一份文件 | 5,058.64 ms | 397.93 ms | 12.71 倍 |
| 240 份 | 发送关闭事件到进程退出 | 8,302.41 ms | 47.02 ms | 176.57 倍 |

### 正式发布包

另从 GitHub Release 下载 Linux x64 的两个版本，核对校验清单后用相同脚本复测。下表是 8 轮交替运行的中位数。[v0.1.7](https://github.com/cfy114514/Weave-Office/releases/tag/v0.1.7) 和 [v0.1.8](https://github.com/cfy114514/Weave-Office/releases/tag/v0.1.8) 的实际程序摘要见逐轮记录。压缩包的摘要与解压后的程序摘要不同。

| 文档数 | 计时区间 | v0.1.7 | v0.1.8 | 耗时比 |
| --- | --- | ---: | ---: | ---: |
| [120 份](benchmarks/tab-release-120-017-018.json) | 启动到标题显示最后一份文件 | 2,634.42 ms | 308.78 ms | 8.53 倍 |
| 120 份 | 请求关闭到进程退出 | 3,993.74 ms | 51.19 ms | 78.03 倍 |
| [240 份](benchmarks/tab-release-240-017-018.json) | 启动到标题显示最后一份文件 | 5,212.11 ms | 473.64 ms | 11.00 倍 |
| 240 份 | 请求关闭到进程退出 | 8,096.97 ms | 60.92 ms | 132.91 倍 |

标题出现 500 毫秒后发送 `WM_DELETE_WINDOW`。关闭耗时包含事件队列中尚未完成的重绘、应用处理、设置落盘和进程退出。旧版逐个切换文档会积累窗口事件。该测试只反映批量打开后很快退出的情况，无法推断长时间空闲后退出、单份大型文档、保存草稿或其他操作系统的耗时。新版 120 份和 240 份的关闭时间很接近，先后次序可能随主机负载变化。

复测需安装 `python-xlib`、Xvfb 和 D-Bus。只校验原始数据时使用 Python 标准库即可。

```sh
xvfb-run -a -s "-screen 0 1280x860x24 -nolisten tcp" dbus-run-session -- python3 scripts/bench-tab-close.py /path/v017/weave-office /path/v018/weave-office --files 120 --rounds 8
xvfb-run -a -s "-screen 0 1280x860x24 -nolisten tcp" dbus-run-session -- python3 scripts/bench-tab-close.py /path/v017/weave-office /path/v018/weave-office --files 240 --rounds 8
python3 scripts/bench-tab-close.py --verify docs/benchmarks/tab-window-017-018.json
python3 scripts/bench-tab-close.py --verify docs/benchmarks/tab-window-240-017-018.json
python3 scripts/bench-tab-close.py --verify docs/benchmarks/tab-release-120-017-018.json
python3 scripts/bench-tab-close.py --verify docs/benchmarks/tab-release-240-017-018.json
```

## v0.1.7 的稀疏 CSV 和 TSV 导出

仅在 A1 和右下角写入两个数，仍要把每个空字段和换行写进文件。v0.1.7 按行遍历非空单元格、公式和动态数组结果，连续空字段共用分隔符缓冲区。导出保留从 A1 到右下角的整个矩形。预计超过 512 MiB 时会在发布目标文件前报错。

### 两个正式发布包的复测

取 [v0.1.6](https://github.com/cfy114514/Weave-Office/releases/tag/v0.1.6) 和 [v0.1.7](https://github.com/cfy114514/Weave-Office/releases/tag/v0.1.7) 的 Linux x64 压缩包，按清单核对后解压。沿用下方本地测试的输入、核对方法和每版 8 轮交替顺序。每个单元格列出 8 次耗时的中位数，最后一列为两版中位数之比。

| 目标与原始数据 | 输出和尺寸（行 × 列） | v0.1.6 | v0.1.7 | 耗时比 |
| --- | --- | ---: | ---: | ---: |
| [overlay](benchmarks/export-release-016-017.jsonl) | CSV 30,000 × 26 | 66.77 ms | 9.70 ms | 6.89 倍 |
| overlay | CSV 2,400 × 16,384 | 3,554.99 ms | 64.32 ms | 55.27 倍 |
| overlay | TSV 1,200 × 16,384 | 1,710.62 ms | 29.45 ms | 58.08 倍 |
| [tmpfs](benchmarks/export-release-tmpfs-016-017.jsonl) | CSV 30,000 × 26 | 74.42 ms | 8.62 ms | 8.64 倍 |
| tmpfs | CSV 2,400 × 16,384 | 3,673.11 ms | 21.74 ms | 168.93 倍 |
| tmpfs | TSV 1,200 × 16,384 | 1,800.86 ms | 29.87 ms | 60.29 倍 |

测试用可执行文件的 SHA-256 分别为 `521a17d711d44b1253ada28d75e419457fe4b95d8ddc4ddcb82d701932f5542c` 和 `abaa9eab539b27aeec2461af754270a7f16af4deb20f54c0e6d5a77483244006`。两组测试期间其他核心还在运行文档互操作检查。主机负载和文件同步延迟会影响绝对耗时，建议对比同一组里的两列。

### 发布前的本地测试

在 Linux x64 的同一台云主机上，使用校验过的 v0.1.6 发布包和 v0.1.7 本地 release 构建，固定在逻辑 CPU 2。对同一份 XLSX 文件，每版预热一次，再交替先后顺序各测 8 次。下表为中位数，含启动、读取 XLSX、导出、文件同步、原子发布和读取 JSON 响应。每次都写到不存在的目标路径，计时后逐字节核对整个输出和原文件。复测不需要 Excel 或第三方 Python 库。

| 目标文件系统 | 输出和尺寸（行 × 列） | v0.1.6 | v0.1.7 | 耗时比 |
| --- | --- | ---: | ---: | ---: |
| 临时目录，overlay | CSV 30,000 × 26 | 57.94 ms | 9.29 ms | 6.24 倍 |
| 临时目录，overlay | CSV 2,400 × 16,384 | 3,090.75 ms | 99.08 ms | 31.19 倍 |
| 临时目录，overlay | TSV 1,200 × 16,384 | 1,651.17 ms | 54.72 ms | 30.17 倍 |
| 内存文件系统，tmpfs | CSV 30,000 × 26 | 52.76 ms | 6.41 ms | 8.23 倍 |
| 内存文件系统，tmpfs | CSV 2,400 × 16,384 | 2,970.00 ms | 21.97 ms | 135.20 倍 |
| 内存文件系统，tmpfs | TSV 1,200 × 16,384 | 1,354.56 ms | 14.24 ms | 95.13 倍 |

两组原始样本分别记录在 [overlay](benchmarks/export-016-017.jsonl) 和 [tmpfs](benchmarks/export-tmpfs-016-017.jsonl)。overlay 上宽表 CSV 的新版单次用时从 38.54 ms 到 468.09 ms，受文件系统和主机负载影响较大。内存文件系统结果用于评估减少写盘等待后的表现。数据只覆盖上述两个角有值的表格，密集数据和已有文件的覆盖保存需另测。

```sh
taskset -c 2 python3 scripts/bench-cli.py /path/v016/weave-office /path/v017/weave-office --export --repeats 8
TMPDIR=/dev/shm taskset -c 2 python3 scripts/bench-cli.py /path/v016/weave-office /path/v017/weave-office --export --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/export-016-017.jsonl --export --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/export-tmpfs-016-017.jsonl --export --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/export-release-016-017.jsonl --export --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/export-release-tmpfs-016-017.jsonl --export --repeats 8
```

## 此前版本的测试范围

v0.1.6 的数据包括[文本编辑](#v016-与-v015-的对照)、[HTML 设计视图](#html-设计视图v016)、[命令行与标签栏](#命令行和标签栏v016)、[增加轮次的复测](#增加轮次的复测)和[空闲 CPU 占用](#窗口空闲时的-cpu-占用v016)。[v0.1.5 复查](#v015-复查)列出了与 v0.1.4 的对照和旧记录的勘误。每一项倍数只描述表中的输入和操作，不能外推为整个应用的提速。

正文编辑测试在内存中运行，使用 1,024 × 768 的 egui 视口，计时不含进程启动、原生窗口和 GPU。标签栏另用 1,280 × 860 视口测量。命令行计时包含进程启动和打开文件。

## 纯文本、代码和 Markdown

### 复测

按[构建说明](../README.zh-CN.md) 准备好 Rust 和依赖后，在仓库根目录运行以下命令。

```sh
cargo run --locked --release -p weave-text-editor --example editor_perf
```

[基准程序](../crates/text-editor/examples/editor_perf.rs) 在内存里生成固定输入，检查命中次数、编辑后的文本和界面内容，计时不含文件读写。每项先预热 4 次，再测 9 组，每组至少运行 15 毫秒。程序输出每组单次平均耗时的中位数，单位为微秒。较慢的操作每组可能只执行一次。

对照时请把同一份 `editor_perf.rs` 放到旧版和新版的 `crates/text-editor/examples/` 下，分别用 release 模式构建。等其他构建完成后，交替运行两份可执行文件。每轮结束后交换运行顺序，减少 CPU 负载和缓存状态带来的偏差。

### v0.1.6 与 v0.1.5 的对照

[原始测量](benchmarks/editor-015-016.json)使用两个版本中相同的 `editor_perf` 示例。固定在逻辑 CPU 2 上，先各预热一次，再交替运行八轮。每轮每项取九个批次的中位数。下表汇总八轮结果，单位为微秒（µs）。仅耗时几个纳秒的状态读取和设置切换，受计时精度影响尤其大。

| 操作 | v0.1.5 中位数（µs） | v0.1.6 中位数（µs） | 旧版耗时 ÷ 新版耗时 | 新版更快的轮次 |
| --- | ---: | ---: | ---: | ---: |
| 查找 ASCII 源码中的内容 | 3,321.9 | 2,854.7 | 1.16× | 5/8 |
| 查找中英德混合文本 | 12,590.0 | 14,757.8 | 0.85× | 3/8 |
| 查找未命中的重复前缀 | 272.2 | 268.7 | 1.01× | 5/8 |
| 查询标签修改状态 | 0.005 | 0.005 | 1.11× | 2/8 |
| 切换自动换行 | 0.035 | 0.030 | 1.13× | 6/8 |
| 24,000 行末尾追加一个字符再撤销 | 50.769 | 51.843 | 0.98× | 4/8 |
| 修改 1,500 行代码中的一个字符并更新两帧 | 3,863.7 | 4,272.6 | 0.90× | 3/8 |
| 重绘 3,000 行代码 | 202.4 | 184.6 | 1.10× | 6/8 |
| 重绘 2,000 个 Markdown 任务框 | 195.8 | 231.3 | 0.85× | 3/8 |
| 重绘含 1,000 行数据的 Markdown 表格 | 207.4 | 201.4 | 1.03× | 4/8 |
| 重绘 2,000 个标题和大纲 | 371.1 | 398.2 | 0.93× | 3/8 |

### v0.1.3 的历史测量

这组数据和下文的图文首帧数据均来自[当时的记录](https://github.com/cfy114514/Weave-Office/blob/v0.1.3/docs/performance.md)。从该记录的提交 `b8800c2` 到 v0.1.3 标签，两个编辑器和功能区的源码没有改动。

基线使用 `f7fc934` 的文本编辑器和功能区源码。两版使用同一份基准程序、相同的依赖版本和 egui 提交 `6d518fc7`。运行环境为 Linux x86-64、AMD EPYC 7763、Rust 1.95.0。共测 10 轮，每轮两个版本依次使用同一个逻辑 CPU，前 5 轮用 CPU 4，后 5 轮用 CPU 1。下表取每版 10 次输出的中位数，耗时换算为毫秒，提速倍数使用舍入前的耗时相除。

| 操作 | 基线（毫秒） | v0.1.3（毫秒） | 提速 | 新版更快的轮数 |
| --- | ---: | ---: | ---: | ---: |
| 查找 ASCII 源码，24,000 行 | 37.529 | 2.775 | 13.5× | 9/10 |
| 查找中英德混合文本，32,000 行 | 26.123 | 12.224 | 2.1× | 8/10 |
| 查找重复前缀，未命中 | 68.743 | 0.326 | 211.0× | 10/10 |
| 在 24,000 行文档末尾追加一个字符再撤销 | 21.387 | 0.049 | 438.6× | 10/10 |
| 在 1,500 行代码中改一个字符，更新两帧 | 5.467 | 3.696 | 1.5× | 9/10 |
| 重绘 3,000 行代码 | 2.443 | 0.243 | 10.1× | 10/10 |
| 重绘 2,000 个 Markdown 任务框 | 11.194 | 0.226 | 49.6× | 10/10 |
| 重绘含 1,000 行数据的 Markdown 表格 | 37.205 | 0.243 | 153.3× | 10/10 |
| 重绘含 2,000 个标题的 Markdown 文档和大纲 | 10.583 | 0.489 | 21.6× | 10/10 |

### 如何解读

- 三项查找均忽略大小写。前两项分别查找 24,000 行源码中的 `ADD(` 和 32,000 行混合语言文本中的 `straße`。重复前缀用例在 32,768 个 `a` 中查找 64 个 `a` 后接一个 `b`，用于观察最坏情况下的重复比较。
- 追加与撤销只调用编辑命令，包含修改状态检查。编辑与空闲帧用例每次改动一处字符，再运行两个完整的 egui 界面更新，覆盖暂停后继续输入的场景。
- 重绘数据来自已经排版的文档。代码、任务框和表格各自使用重复的示例行。大纲标题和编辑用例中的代码行各不相同。窗口宽度、缩放、字体、主题或源文本改变时可能需要重新排版。
- 共享主机偶有明显的延迟波动，所有测量都保留在统计中。例如新版表格重绘的单轮结果从 0.139 到 0.807 毫秒不等。加速倍数只描述表中场景的中位数变化。
- 程序还单独测量未修改标签页的状态查询和自动换行开关命令。新版两项都很短，易受计时精度和编译器优化影响，表中省略了它们。

## HTML 图文首帧与内存（v0.1.3）

```sh
cargo run --locked --release -p weave-rich-editor --example image_page_perf
```

[图文基准程序](../crates/rich-editor/examples/image_page_perf.rs) 生成一篇引用 40 个本地文件的 HTML 文章。每个文件都是同一张 1,280 × 960 纯色 PNG 的副本，路径各不相同。构造样本和打开 HTML 源文件后开始计时，首帧包括读取图片、排版、解码和生成 egui 绘制指令。程序检查全分辨率纹理的上传数量和源文档是否保持不变。在 Linux 上还会输出进程的峰值常驻内存，包含准备样本所用的内存。

在旧版复测时，把同一个示例文件放到 `crates/rich-editor/examples/`，并在该包的 `[dev-dependencies]` 中添加 `tempfile = "3"`。首次构建需允许 Cargo 更新工作区的依赖记录。

两版沿用上文的基线和运行环境。使用相同的构建依赖和功能选项，在逻辑 CPU 2 上交替运行 10 轮，每轮各启动一个新进程并轮换先后顺序。两版每次都上传了 3 张全分辨率图片，源文件内容与未修改状态均保持不变。

| 每次运行的中位数 | 基线 | v0.1.3 | 变化 |
| --- | ---: | ---: | ---: |
| 首帧耗时 | 2,582 毫秒 | 141 毫秒 | 提速 18.3× |
| 进程峰值常驻内存 | 208.0 MiB | 25.1 MiB | 减少 87.9% |

峰值内存通过 Linux `wait4` 的 `ru_maxrss` 统计，两版各自的峰值范围为 207.8–208.1 MiB 和 25.0–25.4 MiB。共享主机的耗时波动更大，旧版单次首帧为 728–4,157 毫秒，新版为 32–881 毫秒。新版在每轮配对中都更快。这里测的是刚创建的本地图片和第一页可见区域，实际表现会随图片格式、文件缓存和可见数量变化。

## 行为与资源边界

从 v0.1.9 开始，纯文本和 Markdown 编辑器的查找导航和高亮覆盖全文。位置分散时直接保存范围，密集时用位图记录起点和终点。外部调用 `edit::find_all` 获取的范围列表仍然最多包含前 100,000 项。全部替换遍历全文，结果过大时保留原文。撤销历史存储改动片段，按 100 步或约 64 MiB 的预算淘汰旧记录，并保留最近一次完整操作。

纯文本和代码文件达到 96 KiB 且超过 512 行时，编辑器会尝试复用屏幕外的等宽行排版。可见区域周围、光标所在行、需要复杂排版的文字和启用读屏支持的文档使用原始字形。数字宽度固定时，带有不同编号的相同中文日志可以共享行宽与换行位置。超过 2 MiB 的源码仍关闭语法高亮。超长单行、跨行选区和大量不同格式的段落仍可能占用较多内存。

HTML 设计视图先读取图片尺寸，图片进入可见区域时才解码像素。预览纹理的最长边取设备上限和 2,048 像素中的较小值，保留文档中的原始尺寸和纵横比。每篇文档的纹理缓存预算为 64 MiB。超出时先释放最久没显示的图片，当前可见的图片可以暂时超出预算。滚回去时可以重新解码。

编码后的单张图片限制为 64 MiB，图片解码器的分配预算为 256 MiB，单边上限为 32,768 像素。无法加载的图片显示占位符，源文件内容保持原样。

## HTML 设计视图（v0.1.6）

用相同的示例程序分别构建 v0.1.5 和 v0.1.6 的编辑器库。测试机使用 Linux x86-64、AMD EPYC 7763、Rust 1.95.0 和 egui `6d518fc7`。仅保留文本与富文本编辑器及其依赖，按 release 配置同时构建两个库的示例。固定逻辑 CPU 2，交替先后顺序，每轮每版各启动一个新进程，共 8 轮。下表的耗时是这 8 轮的中位数。倍数使用舍入前的读数计算。

两边都要启用 egui 的 `default_fonts`。一次试跑混用了两种构建，复制全文的字节数相同，但视口内有 25 和 23 个高亮区域，校验程序拒绝了这组结果。统一构建后对照了依赖特性，再重新测量全部 HTML 操作。这个测试只覆盖示例字体下的 CPU 排版和绘制，不包含桌面应用使用系统字体和 GPU 显示的耗时。

| 操作与逐轮数据 | v0.1.5 | v0.1.6 | 提速 |
| --- | ---: | ---: | ---: |
| [12,000 段，插入一个汉字并重绘](benchmarks/typing-015-016-12000.json) | 139.83 ms | 0.349 ms | 401× |
| [同上，退格并重绘](benchmarks/typing-015-016-12000.json) | 142.39 ms | 0.286 ms | 498× |
| [1,500 段，插入一个汉字并重绘](benchmarks/typing-015-016-1500.json) | 12.20 ms | 0.178 ms | 69× |
| [单段 12,000 个链接，设置文字颜色](benchmarks/format-015-016-12000.json) | 411.35 ms | 32.00 ms | 12.9× |
| [同上，清除格式](benchmarks/format-015-016-12000.json) | 3,475.44 ms | 17.27 ms | 201× |
| [单段 1,500 个链接，清除格式](benchmarks/format-015-016-1500.json) | 74.93 ms | 2.02 ms | 37.0× |
| [12,000 段，全选并首次绘制高亮](benchmarks/selection-015-016.json) | 7.09 ms | 0.100 ms | 71× |
| [同上，后续一帧重绘](benchmarks/selection-015-016.json) | 2.29 ms | 0.064 ms | 35.8× |
| [同上，复制全文为 HTML 和纯文本](benchmarks/selection-015-016.json) | 104.28 ms | 11.81 ms | 8.83× |
| [同上，用短文本替换全文](benchmarks/selection-015-016.json) | 48.60 ms | 10.90 ms | 4.46× |
| [倒数第二段内反向选择并复制短片段](benchmarks/fragment-015-016.json) | 38.42 ms | 0.012 ms | 3,193× |

### 每轮具体做了什么

- [输入和退格](../crates/rich-editor/examples/typing_perf.rs)在首屏第二段的加粗文字中输入“好”并退格，重复三组，每步计入下一帧 egui 更新。每轮分别取三次的中位数，核对光标、全文和修改标记。这里的段落高度不变，可以复用其余排版。改变行高、段落结构、字体或窗口宽度等情况可能需要重排整个页面。测试直接调用编辑操作，不含系统输入法。
- [批量格式](../crates/rich-editor/examples/format_perf.rs)在一个段落中交错放置普通文字和链接。先全选，再分别计时上色和清除格式，不含绘制。每轮检查链接数、选区内容及撤销和重做后的 HTML。
- [全选](../crates/rich-editor/examples/selection_perf.rs)先绘制四帧，再计时全选与首帧。后续三次重绘取中位数，每帧核对高亮数量。复制结果逐行核对纯文本，并检查完整 HTML。替换只计前台编辑耗时，之后验证撤销能逐字恢复。大页面的旧排版缓冲区有时在后台释放，替换计时不含等待释放、下一帧或撤销。
- [短片段](../crates/rich-editor/examples/fragment_perf.rs)选择 12,000 段文章中倒数第二段跨越加粗、普通文字和链接的一小段。选区预先设好，计时生成 62 字节 HTML 和 20 字节纯文本，每轮取六次均值。新实现只处理该段。两项复制都不含操作系统剪贴板。

### 复测

将上述四个示例的同一份源码放入两版的 `crates/rich-editor/examples/` 目录。分别在两个源码目录中运行第一条命令，使用不同的构建目录。在新版源码目录运行第二条命令，将两个路径替换为编译出的同名示例程序。可换用其他可用的 CPU 编号，非 Linux 系统省略 `--cpu`。

```sh
cargo build --locked --release -p weave-text-editor -p weave-rich-editor --examples
python3 scripts/bench-rich.py /path/v015/typing_perf /path/v016/typing_perf \
  --mode typing --size 12000 --cpu 2 --rounds 8
```

其他三项分别使用 `format_perf`、`selection_perf` 和 `fragment_perf`，对应 `--mode format`、`--mode selection` 和 `--mode fragment`。程序输出每轮样本和统计值，便于检查数据波动。完整工作区和精简测试工程的依赖特性可能有差异，建议在同一台机器上比较按相同方式构建的两个版本。

检查已有的 HTML 数据只需要 Python，可在仓库根目录运行以下命令。脚本会逐轮检查样本的实际段数或链接数、输出大小及计时次数，然后从原始读数重新计算中位数和倍数。`--verify` 不会执行报告中列出的程序。

```sh
python3 scripts/bench-rich.py --verify docs/benchmarks/typing-*.json \
  docs/benchmarks/format-*.json docs/benchmarks/selection-*.json \
  docs/benchmarks/fragment-*.json --rounds 8
```

## v0.1.5 复查

[原标签复测](benchmarks/selection-014-015.json)使用 v0.1.4 和 v0.1.5 的源代码及相同的 `selection_perf`，在同一逻辑 CPU 上交替运行八轮。此表更正原记录中的样本数和文档长度。此前标注为 12,000 段的一组读数来自 6,000 段，已用上表独立测量的 12,000 段数据替代。

| 操作（1,500 段） | v0.1.4 中位数 | v0.1.5 中位数 | 提速 |
| --- | ---: | ---: | ---: |
| 首次全选并绘制可见高亮 | 486.45 ms | 0.496 ms | 980× |
| 之后一帧重绘 | 480.40 ms | 0.209 ms | 2,295× |
| 复制选区为 HTML 和纯文本 | 15.13 ms | 3.99 ms | 3.80× |
| 替换全选内容 | 8.39 ms | 6.54 ms | 1.28× |

[命令行旧版复测](benchmarks/cli-014-015.jsonl)使用 Linux x64 的两个发布包。每项预热一次后各测六次，交替运行。测量包括进程启动、打开文件以及使用 `--dry-run` 处理批量操作，生成文件和校验不计时。

| 操作 | v0.1.4 中位数 | v0.1.5 中位数 | 提速 |
| --- | ---: | ---: | ---: |
| 稀疏工作表，写入 12 次并读取远端单元格 | 1,671 ms | 16.87 ms | 99.0× |
| 1,800 段 DOCX，分散读取 128 段 | 1,259 ms | 31.01 ms | 40.6× |

## 命令行和标签栏（v0.1.6）

### 命令行往返耗时

使用 [命令行基准](../scripts/bench-cli.py) 比较 v0.1.5 的 Linux x64 发布包和 v0.1.6 的本地 release 构建。两版读取同一份文件，固定在逻辑 CPU 2 上。每项先预热一轮，再交替运行八轮。计时从启动进程开始，包含文件解析、处理和读取完整 JSON 输出。测试脚本在计时后检查结果，并确认源文件逐字节不变。批处理使用 `--dry-run`，不含生成新文件和落盘的时间。

| 操作 | v0.1.5 中位数 | v0.1.6 中位数 | 旧版耗时 ÷ 新版耗时 | 新版更快的轮次 |
| --- | ---: | ---: | ---: | ---: |
| 稀疏工作表，写入 12 次并读取远端单元格 | 14.81 ms | 18.52 ms | 0.80× | 2/8 |
| 1,800 段 DOCX，分散读取 128 段 | 34.75 ms | 33.38 ms | 1.04× | 4/8 |
| 30,000 行 × 26 列的稀疏工作表，输出完整 TSV | 201.43 ms | 24.64 ms | 8.17× | 8/8 |
| 12,000 段 DOCX，分散读取 10,000 段 | 729.26 ms | 309.15 ms | 2.36× | 8/8 |

[逐轮样本](benchmarks/cli-015-016.jsonl) 按基线和候选版排列。比值小于 1 表示本次测量中新版更慢。短任务受进程启动和共享机器负载影响。表格仅 A1 和 Z30000 有值，TSV 仍包含 780,000 个位置。需要读取少量有效单元格时，可以使用 [`view book.xlsx cells --json`](cli.md)，该命令的输出与 TSV 不同，未计入表中。

```sh
taskset -c 2 python3 scripts/bench-cli.py /path/v014/weave-office /path/v015/weave-office --repeats 6
taskset -c 2 python3 scripts/bench-cli.py /path/v015/weave-office /path/v016/weave-office --extended --repeats 8
```

### 真实保存

[命令行保存测试](benchmarks/save-015-016.jsonl)使用不同大小的 CRLF 文本，将第一段从 `header` 改为 `edited` 并原地保存。每轮开始前重置输入，结束后逐字节核对全文。计时包含进程启动、读取和解析、应用编辑、编码、同步写入及替换文件。重置和独立核对均不计时。预热和交替顺序与上表相同。

| 操作 | v0.1.5 中位数 | v0.1.6 中位数 | 旧版耗时 ÷ 新版耗时 | 新版更快的轮次 |
| --- | ---: | ---: | ---: | ---: |
| 64 KiB 文本，改首段并保存 | 20.27 ms | 20.02 ms | 1.01× | 6/8 |
| 1 MiB 文本，改首段并保存 | 100.96 ms | 79.99 ms | 1.26× | 6/8 |
| 8 MiB 文本，改首段并保存 | 286.24 ms | 265.83 ms | 1.08× | 4/8 |

在支持文件交换的系统上，v0.1.6 会读取换出的文件，核对内容后才清理备份。这样做会增加 I/O。早期候选版的[八轮测试](https://github.com/cfy114514/Weave-Office/blob/3521163386acd53a65200f92ea891a96e2120d5f/docs/benchmarks/save-015-016.jsonl)和[三十二轮复测](https://github.com/cfy114514/Weave-Office/blob/3521163386acd53a65200f92ea891a96e2120d5f/docs/benchmarks/save-repeat-015-016.jsonl)都观察到文本保存的中位耗时上升。

随后保留全部磁盘检查，改进了[普通段落的导出](../crates/cli/src/engines.rs)。对于只有普通文字的段落，直接用 CRLF 拼接原有字符串，省去将全文转换成富文本中间表示的开销。遇到列表、表格、对象、修订或特殊换行等情况时，整份文档仍交给完整导出器。上表和下方 32 轮复测均在改动后重新测量。结果只代表本地文件系统和预热缓存下的总耗时，网络共享和带有复杂格式的文件可能不同。

```sh
taskset -c 2 python3 scripts/bench-cli.py /path/v015/weave-office /path/v016/weave-office --save --repeats 8
```

### 大量标签

[标题栏测试](../src/app/tab_bar_perf.rs) 在宽 1,280、高 860 的 egui 窗口中测量标题栏绘制。未加载文档内容。两版使用相同的 Cargo test 配置，保留调试断言，关闭调试信息。对照使用 v0.1.5 的 `src/app.rs`，候选使用 v0.1.6 的实现。每种数量先绘制 12 帧，再对 100 帧计时，计算每帧平均值。固定逻辑 CPU 2，预热一轮，交替运行八轮，表中为各轮平均值的中位数。

| 窗口内打开的文档 | 旧标题栏 | 新标题栏 | 旧版耗时 ÷ 新版耗时 | 新版更快的轮次 |
| --- | ---: | ---: | ---: | ---: |
| 4 个标签 | 1.39 ms | 1.30 ms | 1.07× | 6/8 |
| 36 个标签 | 6.19 ms | 1.20 ms | 5.16× | 8/8 |
| 240 个标签 | 33.03 ms | 1.27 ms | 26.1× | 8/8 |

[逐轮样本](benchmarks/tabs-015-016.json) 使用微秒，表中换算为毫秒。新版限制绘制范围，只为屏幕附近的标签创建控件。此项计时不含编辑区域、原生窗口合成或 GPU，不能据此推断应用的整体帧率。复测旧版时把同一份 `src/app/tab_bar_perf.rs` 及其模块声明加到相应源码中。在两个源码目录中分别运行以下命令。

```sh
CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked --workspace --lib tab_bar_benchmark -- --ignored --nocapture
```

## 增加轮次的复测

为区分稳定差异和运行波动，保留上面的 8 轮数据，另用各项测试对应的程序和同一逻辑 CPU 分别重跑[短命令](benchmarks/short-repeat-015-016.jsonl) 64 轮、[文本保存](benchmarks/save-repeat-015-016.jsonl) 32 轮和[全部文本编辑操作](benchmarks/editor-repeat-015-016.json) 24 轮。两组结果独立统计。命令行用毫秒，编辑器用微秒。

增加轮次后，12 次工作表写入和中英德混合查找的两版中位耗时相差均不到 2%，先前的差距没有稳定复现。64 KiB 文本保存的两版中位耗时仅相差 0.06 毫秒。1 MiB 和 8 MiB 文本原地保存的新版中位数分别低 16.7% 和 19.5%。其中 8 MiB 的 32 对样本中有 28 对是新版更快。同步写盘和进程调度会影响结果，不能把全部差值归给某一项改动。

有些编辑操作仍值得跟踪。重绘含 2,000 个标题的大纲时，新版的中位数从 314.21 µs 增至 383.05 µs，24 对中有 8 对更快。24,000 行末尾追加一个字符再撤销，从 47.61 µs 增至 53.26 µs，24 对中有 12 对更快。这里计量的是单次操作，不能据此推断打开文件或整篇编辑的总耗时。

<details>
<summary>展开 16 项复测中位数和逐轮对比</summary>

| 操作 | v0.1.5 | v0.1.6 | 旧版耗时 ÷ 新版耗时 | 新版更快的轮次 |
| --- | ---: | ---: | ---: | ---: |
| 稀疏工作表，写入 12 次并读取远端单元格 | 11.61 ms | 11.46 ms | 1.01× | 30/64 |
| 1,800 段 DOCX，分散读取 128 段 | 30.27 ms | 30.65 ms | 0.99× | 32/64 |
| 64 KiB 文本，改首段并保存 | 24.19 ms | 24.25 ms | 1.00× | 14/32 |
| 1 MiB 文本，改首段并保存 | 61.87 ms | 51.52 ms | 1.20× | 18/32 |
| 8 MiB 文本，改首段并保存 | 282.80 ms | 227.66 ms | 1.24× | 28/32 |
| 查找 ASCII 源码中的内容 | 3,443.87 µs | 2,971.56 µs | 1.16× | 16/24 |
| 查找中英德混合文本 | 12,734.20 µs | 12,904.47 µs | 0.99× | 12/24 |
| 查找未命中的重复前缀 | 275.96 µs | 257.22 µs | 1.07× | 16/24 |
| 查询标签修改状态 | 0.0055 µs | 0.0040 µs | 1.38× | 14/24 |
| 切换自动换行 | 0.0330 µs | 0.0330 µs | 1.00× | 11/24 |
| 24,000 行末尾追加一个字符再撤销 | 47.61 µs | 53.26 µs | 0.89× | 12/24 |
| 修改 1,500 行代码中的一个字符并更新两帧 | 3,661.35 µs | 3,756.23 µs | 0.97× | 14/24 |
| 重绘 3,000 行代码 | 185.79 µs | 202.26 µs | 0.92× | 12/24 |
| 重绘 2,000 个 Markdown 任务框 | 200.63 µs | 194.56 µs | 1.03× | 12/24 |
| 重绘含 1,000 行数据的 Markdown 表格 | 208.09 µs | 205.55 µs | 1.01× | 13/24 |
| 重绘 2,000 个标题和大纲 | 314.21 µs | 383.05 µs | 0.82× | 8/24 |

</details>

## 窗口空闲时的 CPU 占用（v0.1.6）

[窗口测试](../scripts/bench-idle.py)比较 v0.1.5 的 Linux x64 发布包和 v0.1.6 的本地 release 构建。每个进程使用独立的临时用户目录。程序打开首页或一份合成文档，确认窗口标题和可见状态后静置 3 秒，再连续采样 5 秒。结束时检查窗口仍可见且输入文件未变。每种窗口启动三对进程，第二轮交换先后顺序。

表中数值为三轮的中位数，表示平均占用的逻辑 CPU 核数。1.0 表示 5 秒内各线程合计使用 5 秒 CPU 时间，结果可以大于 1。[原始记录](benchmarks/idle-015-016.json)每组先列旧版，再列新版，每次记录进程 CPU 时间的时钟滴答数和实际经过的纳秒数。系统每秒 100 滴答。读数为 0 表示本次采样没有观察到增加，不能据此推断完全不耗电。

| 窗口 | v0.1.5（核） | v0.1.6（核） |
| --- | ---: | ---: |
| 首页 | 3.479 | 低于计时分辨率 |
| 纯文本 | 3.275 | 低于计时分辨率 |
| Markdown | 3.053 | 低于计时分辨率 |
| HTML | 3.233 | 低于计时分辨率 |
| 文字（DOCX） | 3.526 | 低于计时分辨率 |
| 电子表格（XLSX） | 3.487 | 低于计时分辨率 |
| 演示（PPTX） | 3.459 | 低于计时分辨率 |
| PDF | 3.763 | 低于计时分辨率 |

在 24 次各约 5 秒的采样中，新版有 22 次未观测到 CPU 时间增加，另 2 次各增加 1 个滴答（10 毫秒）。旧版在八种窗口中均持续消耗 CPU 时间。

v0.1.5 每帧都向窗口系统发送标题，即使没有变化，也会触发下一帧。v0.1.6 在标题或未保存标记改变时才发送。光标闪烁、输入、定时恢复和后台任务仍可触发绘制。这里使用 1366 × 900 的 Xvfb 显示器和软件 OpenGL，计入应用进程中的渲染线程，不计 X 服务器。该实验能检验是否在持续重绘，不能直接估算日常电脑上的耗电量或硬件加速后的占用。

在有 Xvfb、xauth、xwininfo 和软件 OpenGL 的 Linux 上运行以下命令。两份程序均需支持图形界面。

```sh
xvfb-run -a -s "-screen 0 1366x900x24 -noreset -nolisten tcp" \
  python3 scripts/bench-idle.py /path/v015/weave-office /path/v016/weave-office > idle.json
python3 scripts/bench-idle.py --verify idle.json
```

## 校验原始数据

以下命令从仓库根目录运行，只读取已经归档的测量文件。校验程序会从各轮读数重新计算中位数、耗时比值和可用的配对统计。它不能验证测试机器当时的负载，也不能代替在另一台机器上复测。

```sh
python3 scripts/bench-idle.py --verify docs/benchmarks/idle-015-016.json
python3 scripts/bench-cli.py --verify docs/benchmarks/short-repeat-015-016.jsonl --repeats 64
python3 scripts/bench-cli.py --verify docs/benchmarks/save-repeat-015-016.jsonl --save --repeats 32
python3 scripts/bench-editor.py --verify docs/benchmarks/editor-repeat-015-016.json --mode editor --cpu 2 --rounds 24
python3 scripts/bench-cli.py --verify docs/benchmarks/cli-014-015.jsonl --repeats 6
python3 scripts/bench-cli.py --verify docs/benchmarks/cli-015-016.jsonl --extended --repeats 8
python3 scripts/bench-cli.py --verify docs/benchmarks/save-015-016.jsonl --save --repeats 8
python3 scripts/bench-editor.py --verify docs/benchmarks/editor-015-016.json --mode editor --cpu 2 --rounds 8
python3 scripts/bench-editor.py --verify docs/benchmarks/tabs-015-016.json --mode tabs --cpu 2 --rounds 8
python3 scripts/bench-rich.py --verify docs/benchmarks/selection-*.json docs/benchmarks/typing-*.json docs/benchmarks/format-*.json docs/benchmarks/fragment-*.json --cpu 2 --rounds 8
```

要重新测量，[文本和标题栏脚本](../scripts/bench-editor.py)需要同一配置下分别构建的两个可执行文件。文本测试使用 release 模式的 `editor_perf` 示例，标题栏使用包含 `tab_bar_benchmark` 的 `weave_office` 库测试程序。用 `cargo test --locked --workspace --lib --no-run` 可在编译日志中找到后者。脚本先运行一对预热样本，随后每轮交换两个程序的运行顺序。示例使用 Linux 逻辑 CPU 2，其他系统可省略 `--cpu 2`。

```sh
python3 scripts/bench-editor.py /path/v015/editor_perf /path/v016/editor_perf --mode editor --cpu 2 --rounds 8
python3 scripts/bench-editor.py /path/v015/weave_office-test /path/v016/weave_office-test --mode tabs --cpu 2 --rounds 8
```
