# 稀疏画布结果包

格式：`long-screen/sparse-canvas`，version 2。网页的“项目 ZIP”与原生命令行的 `--package <file.zip>`（Rust `RunResult::write_package`、Python `Result.write_package`）写的是同一种包：条目、顺序和内容相同，只有运行本身不同的地方不同（项目 id 与时间戳、媒体与解码器、计时、`COMPUTE_BACKEND` 诊断、ZIP 容器自己的时间戳）。`project` 内嵌的 `schema` 字段是内部存储层版本（scan-time 特征改为 `scan-features/<frame>` 独立行，不再内联在 ScanRecord 上），与本导出格式的 `version` 是两回事。

`manifest.json` 保存项目、设置、媒体尺寸 / 名称 / 字节数、各画布原生坐标边界。每个独立画布有自己的坐标原点；fragment 之间没有声明空间邻接关系。bounds 是外接矩形，不是“全部被观察”的保证。

呈现画布可带 `presentation.bands`。其中 `top`、`bottom` 分别记录 `height`（原生行数）和实际像素来源 `frame`（从 0 起）；若初始横栏用一次完整观察去掉瞬态，`poseFrame: 0` 另记对应的起始位姿。没有这些字段的旧结果沿用原参照帧。内部 `frame-band/<canvas>/<edge>` 行缓存候选帧号和栏高；若与初始栏高不同，另存 `initialHeight`。在确认的停留边界上，`settledAt` 记录该帧的原生画布位姿，用来验证栏与正文是否重叠；若这一边界是从页面回弹读出的页面尽头，另带 `end: true`，呈现画布止于这次停留的视图，越过它的画布行（只在页面被拉过尽头时看到）由栏覆盖。没有 `end` 的旧缓存仍按逐像素重叠验证。条带图像可多带靠正文的一行，用来检验它与两侧既有界面能否接上，该行不计入栏高。没有这行的旧缓存沿用当时的选择。若接缝不连续，最终 `presentation.bands` 记录实际沿用的初始来源和栏高。ZIP 直接保存已合成的画布瓦片。

内部 `frame-reference` 行保存初始参照的 `frame`（从 0 起）和 PNG `image`。若一次完整观察证实了初始横栏去除瞬态后的外观，可选的 `topFrame`、`bottomFrame` 分别记录该侧实际采用的帧号。缺省时使用参照帧本身。呈现画布只声明合成后仍由选定观察提供的连续外缘行；移动页覆盖的行不计入 `presentation.bands` 的高度。

瓦片 PNG 现在由 Rust 核心里的 `png` crate（`=0.18.1`，及其传递依赖 fdeflate/flate2/miniz_oxide/crc32fast）编码，取代了此前手写的 Sub filter + 浏览器 `CompressionStream` + 手写 JS CRC32 表。这只改变编码器实现，PNG 字节流本身仍是标准、可被任意 PNG 阅读器打开；换编码器之后新写出的瓦片字节可能与旧版本不同（比如 filter 选择的启发式），但解码出的像素完全相同——比较两次运行是否等价时用 `--pixels`（`deno task fingerprint`）或 `--verify-tiles`（`benchmark-pipeline.ts`）的解码像素哈希，不要直接比较 PNG 字节。

```text
index.html                              可直接离线打开的查看器
manifest.json                           全局描述
README.txt                              阅读说明
tiles/<canvas>/<level>/<tileX>_<tileY>.png    # 标准 PNG；由 Rust 核心里的 `png` crate（image-rs）编码（见下）
coverage/<canvas>/<tileX>_<tileY>.bin
provisional/<canvas>/<tileX>_<tileY>.bin
quality/<canvas>/<tileX>_<tileY>.json
observations.jsonl                      每个完成合成帧的决定
analysis.jsonl                          每帧运动分析记录（不含特征描述子，见下）
poses.jsonl                             校正前后关键帧位置
pose-edges.jsonl                        持久化邻接约束（双向）
temporal.jsonl                          冲突区域与选择时刻，含参与合并的块级掩码
attachments.jsonl                       被回访证据整体接回主画布的片段及其刚性位移（接回的片段没有自己的 canvases[] 项）
diagnostics.jsonl                       持久化诊断
regions.json                            自动/手动区域记录，含 base64 编码的归属掩码
graph-summary.json                     优化残差与回环数量
memory-stats.json                      瓦片缓存计数与预算说明
performance.json                       各阶段耗时、精确重复帧跳过数、瓦片编解码/淘汰计数、分析加速后端与实测校准
```

## 瓦片坐标

默认 tileSize 512，Level 0 为原分辨率。世界坐标：

```text
worldX = tileX * tileSize + inTileX
worldY = tileY * tileSize + inTileY
```

负坐标用向下取整，不用向零截断。Level L 的 tile 覆盖原始世界 `tileSize * 2^L`，L≥1 是明确降采样的预览。主结果不被预览替代。缺失 tile、coverage=0 的像素是 hole；透明不是白色背景。

覆盖位图按 row-major，index=`y*tileSize+x`，一个 byte 的低位先使用：`(coverage[index>>3] >> (index&7)) & 1`。所有像素均有覆盖表示，质量和来源则是较粗的块级描述。

## quality JSON

`blockSize=16`，数组 row-major。`quality` 范围 0…255，来自未校准的启发式评分，不是正确率。`conflicts` 表示曾出现明显像素不一致；解决后不清除历史冲突标记。`frozen` 表示 stable 策略已锁定的时间块。

`ownerFrame`：0 为尚无来源；其他值等于零基源帧索引 + 1。它是整个块的代表来源，**不保证块中每个像素都来自这帧**（例如边界部分被之后观察补齐）。需要原视频与 observations、temporal 账本联合审计，不能把它解释成逐像素来源证书。揭示阶段（docs/ARCHITECTURE.md §七）整块拷入的块，`ownerFrame` 改成拷贝来源那一帧；逐像素多数改写的块、以及只改写一部分的块（页面停在尽头时被栏切开的块，只写停稳帧看得见的行），保持合成器原来的值。

`observedPixels` 是覆盖数量。`conflictPixels` 是处理期间多次观察产生的累计差异计数，**不是最终图中互不重复的坏像素个数**。`uncertainPixels` 记录不确定观察首次补入的像素，后续质量改变并不使它成为严格最终错误统计。`provisionalPixels` 是当前仍未被修复的瞬态像素净数（世界一致性掩码找不到支持它的相邻帧、且至少有一个相邻帧与它矛盾——典型是屏幕坐标覆盖物：悬浮按钮、滚动条、鼠标指针、toast）；它会随后续观察涨落，不是单调递增的累计值，也不保证降到零（见 docs/ARCHITECTURE.md §七，以及 issue #2 记录的已知局限）。

## provisional 位图

`provisional/<canvas>/<tileX>_<tileY>.bin` 只在 level 0 存在，与同目录下的 `coverage/*.bin` 完全同布局（row-major，低位先使用）。置位的像素是已覆盖、但世界一致性掩码判定为不一致（在录制时的相邻帧里找不到支持证据）的像素——内容仍然被保留（缺口比猜测更糟），只是标记为瞬态，等待后续一次一致的观察把它覆盖并清除标记。没有置位不代表像素一定正确，只代表它有相邻帧证据支持，或者完全没有可比较的相邻帧（此时按一致处理，例如整段录制仅出现一次的内容）。

## consistency/&lt;frame&gt; ——内部暂存，不导出

`consistency/<frame>` 是 `solve()`（`src/pipeline/solve/solve.ts`，投票环的求值在 `rust/long-screen/src/kernels/voting.rs`）位移展开一致性投票（docs/ARCHITECTURE.md §七）的中间结果：每个存在的行是一个 `{ [regionId]: ConsistencyVote }` 记录，`ConsistencyVote` = box（`x0, y0, w, h`）+ 两张位图 `bits` 与 `clean`。两者都是分析分辨率（不是原生分辨率）下、以 `(x0,y0)` 为原点、`w×h` 的 row-major、低位先使用位图：`bits` 置位表示该分析格结算时判定为不一致，`clean` 置位表示判定为干净（比例阈值的镜像，且要求比较次数 ≥3），两者都不置位表示比较次数不足以下结论——这是三态，不是一份位图（详见 ARCHITECTURE §七）。只有该帧的某个移动区域至少有一格拿到结论（`bits` 或 `clean` 任一置位）时才会写这一行，多数帧完全不写。渲染阶段读取它（连同相邻两帧的同一份记录）、按分析因子放大到原生分辨率，驱动 `provisional` 位图（见上）——`consistency/<frame>` 本身只是过程数据，不代表最终瞬态状态，也不按世界坐标或画布坐标组织，只按屏幕/分析坐标。这些行是内部暂存：**保留，不在 `exportProject` 的 ZIP 里导出**（不同于 `scan-features/`、`keyframe/`——那些在 `solve()` 结束时就被删除，重定位的视觉词倒排表只在 `solve()` 的内存里、不落盘；`consistency/` 会在整个运行结束后继续留在本地存储里，供后续检查/调试用，只是不打包进离线结果）。

## reveal/&lt;canvas&gt; ——内部记录，不导出

揭示阶段为每张移动画布写一行 `reveal/<canvasId>`：`{ version: 1, gx, gy, bw, bh, source }`。`(gx, gy)` 是 16px 世界块网格的原点（块坐标，世界坐标除以 16 向下取整），`bw × bh` 是网格大小，`source` 是 row-major 的 `Int32Array`，每块一个值：非负数是这一块**整块**拷自的零基源帧（块里每个像素都来自这一帧），`-1` 是揭示没有改写、保持合成器像素的块，`-2` 是像素可能来自多帧的块：逐像素多数改写的块，或只改写了一部分的块（页面停在尽头时被栏切开，停稳帧只写看得见的行，其余保持原样）。和 `ownerFrame` 不同，非负值是逐像素来源的证明，`scripts/check-recording-oracles.py` 的完整时刻检查只认它。这一行同一份 `reveal-summary`（物体数、动态分量数、各类块数、耗时）一样留在本地存储里，**不在 `exportProject` 的 ZIP 里导出**。

## 帧记录

`observations.jsonl` 每行包括零基 frame、秒 time，以及每个层的 canvasId、最终 placement、addedPixels、conflictPixels、uncertainPixels。placement 的 `occlusions`（屏幕坐标矩形，其中的像素没有合成）除了吸附遮挡带，还包括弹性越界时越过页面边缘的那几行底色（docs/ARCHITECTURE.md §七「弹性越界」）；只在有时出现。层的区域在这一帧里各行不在原位时（聊天气泡跟着手指像弹簧一样滞后，docs/ARCHITECTURE.md §七「弹簧滞后」），这一层的决定带 `deformed: true`，已知时还带 `lastRest`：各行离开原位之前最后一次静止的零基帧；渲染把其中一部分行放回停稳时的位置时，还带 `pieces`：`[{top, rows, dy}]`，从屏幕行 `top` 起的 `rows` 行（一个气泡和挂在它上面的东西，到两侧的背景行为止）按放置再下移 `dy` 行合成（负数为上移）；块离开的 `|dy|` 行重复块那一侧紧邻的背景行，在区域边缘则不合成；其余的行按放置合成。对话串追踪中，各行停住以后的决定不带 `deformed` 也可能带 `pieces`：多半是一块覆盖整个区域（再次停稳，整个区域按页面给的偏移放回），也有按气泡放回的几块。三者也只在有时出现。准确解码模式消费每个可解码的视频 observation；seek 模式是采样观察，并不是原视频帧索引。时间戳保留容器意义，fMP4 第一帧可能非零。

`analysis.jsonl` 有降采样运动场、假设、置信、zoom 检测等；它不是原始全尺寸画面，也不含每个特征点的 256-bit BRIEF 描述子（那些只在处理期间存在于 `scan-features/<frame>`，供回访检索用，解完即删，不进导出）。原文件既未包含，也未做强哈希绑定。

`regions.json` 是自动分层与手动区域的最终记录：每条 `Region` 包含 kind、rect、可选 crop/solid，以及归属掩码——`mask` 以 base64 编码（不是 jsonl 惯用的数字数组），配 `maskWidth`/`maskHeight`（掩码本身的像素尺寸）与 `factor`（原生→分析坐标的整数缩放，查表用 `floor(x/factor)`，不是四舍五入的比例）。运动区域可另带 `sticky`：候选黏性块的原生像素矩形列表（只在部分时间钉在屏幕上的面板，如只在部分帧出现的目录），求解时每一帧只在页面运动解释不了这块时把它当遮挡；没有候选块时不写这个键。

浮在页面上的底栏按固定区域写入 `regions.json`。求解用到的底栏识别前的正文矩形和标签只在扫描与求解之间传递。导出的区域记录描述各画布实际拥有的像素。

求解阶段找到的嵌套滚动容器（`NESTED_LAYER_FOUND`）作为一条额外的区域记录排在最后：它是父区域记录的副本（同样的 rect 与掩码，没有 `epochs` 和 `sticky`），换了 `id`、`name`，多两个字段：`parent` 是父区域的 id，`nest` 是 `{ canvas, footprint, open }`——容器在父区域画布 `canvas` 上的范围（原生像素）和碰到区域边缘、可能延伸出去的边（1 左、2 右、4 上、8 下）。它没有自己的像素：每一帧它占的是父区域在 `footprint` 减去父区域位姿、裁到区域里的那一块屏幕矩形，这一块记在父区域那一帧 placement 的 `occlusions` 里（父区域在那里不合成），容器自己的 placement 则把这块以外都记成 `occlusions`。父区域长图里容器的位置放的是容器某一个自身滚动状态的样子：属于那个状态的帧，父区域的 `occlusions` 不含这一块（`rust/long-screen/src/kernels/track/nested.rs::Moments`）。容器有自己的画布（`layer` 是它的 id）。只有容器自己那一遍确认过的容器才写进来；没确认的还给父区域，记录里没有它。

区域的归属可以随时间变（`epochs`，可选，只在有变化时出现）：`[{ from, exclusions }]` 按 `from` 升序，表示从第 `from` 帧起，这个区域在自己的 `exclusions` 之外再排除这些矩形，直到它的下一个时期开始；第一个时期之前没有额外排除。区域的 `rect` 整段不变，变的只是它拥有哪些像素——例如地址栏收起：栏的下半截在收起前属于栏，收起后属于页面。所有遍都按帧取对应时期的归属（`rust/long-screen/src/kernels/regions/epochs.rs`）。没有 `epochs` 的区域整段归属不变，与这个字段出现之前的记录完全相同。

固定区域可带 `until`（可选）：一个帧号，表示这块区域的画布不再采用这一帧之后的观察。只在一种情况下出现：浮动底栏是从较早的一帧读出来的，而录屏结束时它被挪开或不见了（例如停在整窗回弹的中途）。归属不变，图集和带外框的成品都不受它影响。键排在 `epochs`、`sticky` 之后。

## 时间与诊断

`temporal.jsonl` 的 rect 使用所属画布坐标，记录 chosenFrame / chosenTime / complete / revisions，以及一份 `blocks`：本次时间补丁实际覆盖的绝对 `[bx,by]` 16px 块坐标列表，不是 rect 对应的密集矩形——一个不规则形状的更新不会把整个外接矩形都标记为已合并。complete 指算法选择的区域在一次观察中完整可见，不代表语义视频边界正确或全页面同一时刻。

诊断字段包括 code、severity、message，以及可选 time、frame、canvasId、region、confidence、detail、action。`count` 是该事件自带的计数（例如解码器已经合并过的通知），`occurrences` 是这个诊断代码在本次运行中的累计触发次数——两者分开是为了不让"这一条事件自带的计数"被"运行总数"覆盖掉；单条实时事件用 `occurrences ?? count` 更新该代码的计数。界面警告徽章本身则以 `project.diagnostics`（每个代码的持久化总数）为准，配合 `project.severities`（每个代码见过的最高 severity，由 `Diagnostics.severities` 持久化）：只有已知 severity 的代码才计入徽章，没有已知 severity 的代码不计入，也从不默认当作 warning。UI 可分页查看全部持久化记录，不只是最后几条。若存储已经失败，最后错误可能只存在于 UI / 项目 error，不能宣称其日志一定提交成功。

## 单图与分页

单图 PNG 包含当前画布 bounds 的像素，包括透明孔洞；图内(0,0)对应 bounds.(x,y)。分页 ZIP 每张 `sheet_x_y.json` 给出原生世界坐标与实际宽高。相邻页最多重叠 32px，有意重叠不能当重复错误；重新组合时按世界坐标放置，不要直接把图片首尾追加。

用户裁切过的画布，单图、分页和复制只取裁切范围：单图的 (0,0) 对应裁切框左上角，分页从裁切框左上角起算，`sheet_x_y.json` 照旧是世界坐标。裁切框记在本地存储的 `crop/<canvas>` 行里（同一次结果的 `run/<id>/` 命名空间，世界坐标、整像素、落在画布内，`{ x, y, width, height }`；裁成整张就删掉这一行），随结果一起保留和删除。完整项目 ZIP 不受裁切影响，也不包含 `crop/` 行：它始终是整份重建结果。

## 诊断码

| 代码                                                                          | 含义                                                                                                                                                                                                                                                                                                                                                          |
| ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `MODEL_ASSUMPTIONS`                                                           | 声明本次重建采用的模型与其局限；`detail` 带 `noise`（本片源声明的每通道解码噪声，单位 RGB 级）、`lossless`、`source`、`codec`，记录世界一致性比较实际用的容差——无损片源为 0（逐像素精确），压缩视频为 10（H.264/VP9 振铃与色度重建余量），见 `MediaInfo.noise`                                                                                                |
| `MEDIA_NOTICE`                                                                | 容器层面的提醒（HDR 等自由文本 demuxer 警告）。`NONSTANDARD_SIGNED_CTTS_V0`（见下）、`TRUNCATED_RECORDING`（文件在 mdat/moof 中途结束）是消息前缀而非诊断码，总以 `MEDIA_NOTICE`、`warning` 出现                                                                                                                                                              |
| `FRAME_CONVERSION`                                                            | 解码后的帧怎样转成像素（`detail` 是转换器首帧的报告：`method`、`ms`，HDR 录屏还有 `hdr.transfer`、`hdr.verified`、`hdr.aboveShare`）                                                                                                                                                                                                                          |
| `HDR_UNCHECKED`                                                               | HDR 录屏的颜色换算没能和帧的编码值核对（没有 WebGL2、容器带旋转、或没有路线对得上），颜色是浏览器自己的                                                                                                                                                                                                                                                       |
| `HDR_ABOVE_WHITE`                                                             | HDR 录屏首帧有超过 5% 的像素比普通白还亮，已按白色处理；通常是录屏软件把普通白放在了 100 尼特以上                                                                                                                                                                                                                                                             |
| `SLOW_CONVERSION`                                                             | 按首帧实测，这个浏览器转换整段录屏要两分钟以上（`detail` 带 `ms`、`frames`、`estimatedSeconds`）                                                                                                                                                                                                                                                              |
| `REVEAL_SKIPPED`                                                              | 揭示阶段要的核心内存分配不下（画布太多或太大），这一步跳过，保留合成器的像素；`detail` 带 `stage`、`needMB`、`coreMB`                                                                                                                                                                                                                                         |
| `ANALYSIS_PYRAMID`                                                            | 运动分析在缩图尺度进行，输出未跟随降采样                                                                                                                                                                                                                                                                                                                      |
| `APPROXIMATE_DECODER`                                                         | 已明确启用原生 seek 兼容模式；不保证采到视频每一帧，短暂内容可能缺失                                                                                                                                                                                                                                                                                          |
| `COMPUTE_BACKEND`                                                             | 首帧分析后台校准结果（CPU 或 WebGPU box-luma + CPU 配准）；`detail` 带 `calibration`（cpuMS/gpuMS/bitExact）时说明已经拿到过一个 GPU 设备                                                                                                                                                                                                                     |
| `NEGATIVE_TIMESTAMP_SKIPPED`                                                  | 解码器输出了编辑列表起点之前的帧，按容器语义不展示（已计数）                                                                                                                                                                                                                                                                                                  |
| `NONMONOTONIC_TIMESTAMP`                                                      | 容器时间戳倒退，已按解码器展示顺序继续                                                                                                                                                                                                                                                                                                                        |
| `CONTAINER_SIZE_MISMATCH`                                                     | 容器声明尺寸与码流不符，以码流为准                                                                                                                                                                                                                                                                                                                            |
| `DECODE_PREFIX_ONLY`                                                          | 解码中断，只对已解码前缀继续处理。`DECODER_STALLED`（见下）是这类错误消息文本里的前缀，不是它自己的诊断码                                                                                                                                                                                                                                                     |
| `PASS_FRAME_COUNT_MISMATCH`                                                   | 某一遍（scan/solve/render）实际完成的帧数少于该遍预期帧数；结果被标记为 partial，已提交前缀保留                                                                                                                                                                                                                                                               |
| `AUTOMATIC_LAYER_MASK` / `MULTIPLE_SCROLL_LAYERS`                             | 自动分层结果                                                                                                                                                                                                                                                                                                                                                  |
| `MANUAL_UNASSIGNED` / `EXPLICITLY_EXCLUDED_REGION` / `MANUAL_REGION_PRIORITY` | 手动区域相关                                                                                                                                                                                                                                                                                                                                                  |
| `LOW_TEXTURE_UNOBSERVABLE` / `UNOBSERVABLE_FRAME`                             | 该帧（该区域）没有可辨认纹理，不画到任何位置                                                                                                                                                                                                                                                                                                                  |
| `UNRESOLVED_MOTION` / `AMBIGUOUS_PATTERN`                                     | 缺少可靠对齐依据 / 存在多个合理匹配                                                                                                                                                                                                                                                                                                                           |
| `TEMPORAL_UNDERSAMPLING`                                                      | 该帧持续时间偏长；高速移动期间可能存在从未被采集到的区域                                                                                                                                                                                                                                                                                                      |
| `THIN_OVERLAP_STEP`                                                           | 移动过快，位移只由很小的重叠决定                                                                                                                                                                                                                                                                                                                              |
| `TRAJECTORY_CORRECTED`                                                        | 回访证据更强，已改正当前及之后的轨迹（此前像素保持原样）                                                                                                                                                                                                                                                                                                      |
| `PARTIAL_CONTENT_CHANGE`                                                      | 部分区块与整体位移不一致（动画 / 懒加载 / 重排）                                                                                                                                                                                                                                                                                                              |
| `LOW_CONFIDENCE_PLACEMENT`                                                    | 低置信位置推断，对应像素在质量遮罩中标记。区域已启用内部配准区时，跟踪步骤带 `detail`：`registrationScreenRect` 是配准所用的屏幕矩形，`outputScreenRect` 是输出区域的屏幕矩形；这一步实际采用了完整区的后备位移时另有 `fullRegionFallback: true`                                                                                                              |
| `STICKY_OCCLUSION`                                                            | 顶端纹理支持屏幕固定而非页面位移；本次观察的固定遮挡不写入移动画布，原始参考界面保留在外框呈现中                                                                                                                                                                                                                                                              |
| `NESTED_LAYER_FOUND`                                                          | 移动区域里有一块自己滚动的容器（嵌套滚动）：`region` 与 `detail.footprint` 是它在该画布坐标里的范围（原生像素），`detail.open` 是它碰到区域边缘、可能延伸出去的边（1 左、2 右、4 上、8 下），`detail.frames` 是它自身滚动变化的帧数。只在容器自己那一遍求解确认之后报告，`canvas` 是父区域的画布；它另成一张长图（见上文 `regions.json` 的 `parent`／`nest`） |
| `RELOCALIZED` / `LOOP_CLOSURE`                                                | 通过历史锚点重新定位 / 加入全局约束                                                                                                                                                                                                                                                                                                                           |
| `INCONSISTENT_LOOP_REJECTED` / `AMBIGUOUS_LOOP`                               | 历史匹配与轨迹冲突或有多解，未强加                                                                                                                                                                                                                                                                                                                            |
| `FRAGMENT_ATTACHED`                                                           | 独立片段被回访证据整体接回已有画布                                                                                                                                                                                                                                                                                                                            |
| `UNPLACED_FRAGMENT` / `SCALE_CHANGE_FRAGMENT`                                 | 无法确认相对位置 / 检测到比例变化，保留独立片段                                                                                                                                                                                                                                                                                                               |
| `TEMPORAL_OR_ALIGNMENT_CONFLICT` / `INCOMPLETE_TEMPORAL_PATCH`                | 重叠区域存在明显差异 / 变化区域从未完整可见。前者每帧每画布一行：`region` 是最大的冲突分量（「定位」落在它上面），`detail.regions` 列出这一帧全部冲突分量，`count` 是分量数                                                                                                                                                                                   |
| `MISSING_SCAN_RECORD` / `MISSING_PLAN`                                        | 求解 / 渲染阶段缺少对应的 `scan/`/`plan/` 持久化记录；已停止在已提交的前缀，不当作零位移或空观察                                                                                                                                                                                                                                                              |
| `MEMORY_BUDGET_RAISED`                                                        | 瓦片缓存已从预算允许的块数提高，以容纳一帧触及的全部瓦片；`detail` 带具体块数与估算内存                                                                                                                                                                                                                                                                       |
| `FRAME_MEMORY_PRESSURE`                                                       | 单帧原始像素及参考帧占用已接近所选缓存预算；不会静默降低输出分辨率                                                                                                                                                                                                                                                                                            |
| `GRAPH_RESIDUAL`                                                              | 位置图残差未收敛到亚像素                                                                                                                                                                                                                                                                                                                                      |
| `RELOCALIZATION_BUDGET`                                                       | 重复纹理导致检索预算被截断                                                                                                                                                                                                                                                                                                                                    |
| `NONFINITE_POSE` / `PROCESSING_ERROR` / `PERSISTENCE_ERROR` / `EXPORT_ERROR`  | 错误路径                                                                                                                                                                                                                                                                                                                                                      |
| `NON_SQUARE_PIXELS`                                                           | 容器声明的显示尺寸与存储尺寸不同（非方形像素）；保留原始存储像素，不缩放                                                                                                                                                                                                                                                                                      |
| `PRESENTATION_FRAME`                                                          | 带外框呈现与原始二维内容分别保留；外框来自参考帧，延长部分只是装饰背景，不算已观察内容                                                                                                                                                                                                                                                                        |
| `PRESENTATION_TOO_SPARSE`                                                     | 带外框呈现画布所需瓦片数超过上限，已跳过；核心重建不受影响                                                                                                                                                                                                                                                                                                    |
| `PRESENTATION_REFERENCE_FAILED`                                               | 构建带外框呈现所需的参考帧失败；带外框视图被跳过，核心重建不受影响                                                                                                                                                                                                                                                                                            |
| `PRESENTATION_STAGE_FAILED`                                                   | 带外框呈现阶段整体失败；核心重建结果和状态不受影响                                                                                                                                                                                                                                                                                                            |
| `PYRAMID_FAILED`                                                              | 预览金字塔构建失败；原尺寸 Level 0 瓦片不受影响，仍可查看和导出                                                                                                                                                                                                                                                                                               |
| `ANALYSIS_PREFIX_ONLY`                                                        | 定位或渲染阶段中断；仅对已处理的前缀帧继续                                                                                                                                                                                                                                                                                                                    |
| `PERSISTENCE_PREFIX_ONLY`                                                     | 存储写入失败并已停止；仅已成功写入的前缀帧结果可用                                                                                                                                                                                                                                                                                                            |

以下诊断码只由界面产生（`src/ui/**`），不写入持久化的 `diagnostics.jsonl`，只出现在运行时的诊断列表里：

| 代码                       | 含义                                                                                                                                                 |
| -------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PREVIOUS_RUN_INTERRUPTED` | 打开页面时发现上一次重建的崩溃记录（`src/ui/flight.ts` 每秒写入 localStorage 的阶段/帧/内存/后台时长），页面被浏览器回收或崩溃、没有收到正常结束信号 |
| `INTERRUPTED_SESSION`      | 从本地存储恢复项目时发现上一次处理没有完成；仅已提交的数据可恢复，不支持断点续算                                                                     |
| `PROBE_FAILED`             | 逐帧解码探测（WebCodecs 读首帧）失败，将尝试浏览器原生播放器读取元数据                                                                               |
| `START_ERROR`              | 开始重建时抛出异常，重建未能开始                                                                                                                     |
| `WORKER_ERROR`             | Worker 报告了一个未被更具体诊断码覆盖的错误                                                                                                          |
