# 自举 C 后端的有界整数加减

2027-01-02，比较 `f077cc5` 与 `9d1991b`。改动在自举 C 后端。Rust 种子、直接 ELF 后端、运行库、前端、验证和链接流程均未改动。

在 2,048 函数样本的三组完整优化构建中，GCC 的中位耗时降低 21.1% 至 28.7%，Clang 降低 3.8% 至 5.4%。GCC 在该档峰值内存中位数上升 30.8%。用同组 rustc 的中位耗时除以最快组合的中位耗时得到 5.062 倍，换核复测为 4.501 倍。小输入与七包实测仍有回退。

## 可以直接发射哪些加减

[发射器](../bootstrap/backends/c/operators.xeno)给当前函数的两个 `i64` 临时值记下足够条件 `−2^62 ≤ x < 2^62`。两个值相加最小为 `−2^63`，最大为 `2^63−2`。相减则落在 `[−2^63+1, 2^63−1]`。两端记录与当前操作数完整编号都匹配，才在求值后的临时值间直接写 `+` 或 `-`。这一次的结果可能已经超出原范围，因此不继续传递。

| 产生临时值的表达式 | 记录条件 | 原因 |
| --- | --- | --- |
| 字面量 `n` | `−2^62 ≤ n < 2^62` | 64 位有符号解释与原值一致 |
| `x / d` | 正字面量 `d ≥ 2` | 截断向零，最小输入除以二恰在左端点 |
| `x % d` | 正字面量 `d ≤ 2^62` | 余数的绝对值小于除数，允许负余数 |
| `x & d` | 正字面量 `d < 2^62` | 掩码清掉最高两位，结果在 `[0,d]` 内 |

乘法、移位、取负、类型转换、窄整数和无符号值均沿用原规则。正字面量的商余仍按[原条件](bootstrap-release-cost.md)排除零和负一，其余商余仍保留动态检查。没有调整运算次序、错误分支位置、契约或 C ABI。

[Lean 证明](../proof/BoundedArithmetic.lean)用 `BitVec 64` 的有符号解释与 `Int.tdiv`、`Int.tmod` 衔接，覆盖表内四种来源、单步加减及六个越界反例。包括除数为一、余数除数过大、掩码的第 62 位或符号位为一、字面量跨过开闭端点。六条结论仅使用现有公理白名单。证明范围限于数值，编号跟踪、C 求值、宿主优化及链接仍依赖实现与测试。

按 `improve-codebase-architecture` 独立复核，状态由流式与库式输出共用的 C 发射器持有。[输出头](../bootstrap/backends/c/program.xeno)从四字增到七字，新增正字面量的值与两个有界编号。[已声明序列](../bootstrap/backends/c/types.xeno)按同一头长跳过状态。右端常量被消费时可用结果替换它，留下先前的左端记录。只保留两个编号，遗忘时按原逻辑生成检查。

[完整临时编号](../bootstrap/ir/temporaries.xeno)带有类型，在函数内单调分配。函数入口清空正字面量编号与两个有界编号，旧字面量值失去匹配入口。短路合流只改布尔临时值。[契约](../bootstrap/frontend/contracts.xeno)中的 `modifies`、`decreases` 虽然恢复编号，在 C 路径不发射这些操作数，`old` 的两次处理也不会复用已发射的编号。没有向 IR、其他后端或公共命令传递范围状态。

## 失败、回归与独立验算

[回归](../tests/bootstrap_c_library.rs)先在 `x / 2 + 1` 上看见旧版生成多余的加法溢出分支，随后分别加入逆序相减、余数和掩码。双包用例比较库式与流式输出，分别经 GCC、Clang `-O3 -Werror` 编译，按十组输入核对溢出退出码、标准输出、错误原因和字节位置。独立复核后补入 `modifies`、`old`、`decreases`、加法结果再次相加和下一函数复用编号。隔离副本中逐项放宽商、余、掩码条件，删除函数复位或让结果继续传递，分别由第 1、2、3、0、8 号输入拦截。

[独立算术对照](../benchmarks/bootstrap_bounded_check.py)用 Python 无限精度整数计算预期，按绝对值整除后恢复符号，余数由被除数减去商与除数的乘积求得。15 个被操作数、10 个除数或掩码、6 个偏移、商余和按位与、左右两个顺序、加减两类，共 10,800 组。旧新两版各配 GCC 和 Clang，共 43,200 次执行全部吻合，含 5,188 次陷阱。另复跑[八种位宽和符号的商余对照](../benchmarks/bootstrap_release_check.py)，2,592 组 × 4 份成品共 10,368 次执行吻合，含 1,296 次陷阱。

## 阶段成本和取舍

[一次剖析](../benchmarks/results/bootstrap-bounded-profile.json)对 2,048 个辅助函数分别用 `gcc -ftime-report`、`clang -ftime-report -ftime-trace -ftime-trace-granularity=5`。C 从 1,486,120 字节缩至 1,331,735 字节，`__builtin_add_overflow` 从 4,096 处减至 2,048 处。每个帮助函数中，`x / 3` 加小偏移可静态排除溢出，另一条路径的 `x` 仍不受限。

| 编译 C 的阶段 | 旧版秒数 | 新版秒数 |
| --- | ---: | ---: |
| GCC 总计 | 6.16 | 4.17 |
| GCC 解析 | 0.17 | 0.11 |
| GCC 函数展开 | 5.00 | 3.11 |
| Clang 总计 | 2.818 | 2.287 |
| Clang 前端 | 0.483 | 0.365 |
| Clang 优化 | 1.326 | 1.014 |
| Clang 代码生成 | 1.004 | 0.903 |

另在临时 C 副本上做消融。四轮 2,048 函数 Clang 编译对象的 CPU 中位数依次为原样 1,791.2 ms、消去 `x + 0` 后 1,801.9 ms、普通 `inline` 后 1,770.2 ms、给一元 `i64` 辅助函数强制内联后 1,559.3 ms。每轮仍链接并执行两个输入。强制内联会改变递归与多处调用的可编译性和代码体积，未纳入。编译器没有添加内联提示，继续使用 `-std=c11 -O3 -pipe`。

## 完整冷构建

[计时脚本](../benchmarks/bootstrap_release.py)从公开 `build --release --cc` 启动到链接并写出成品，逐轮轮换顺序。每次使用新进程和全新输出目录，禁用自举项目缓存。与之匹配的 Rust 程序用 `-C opt-level=3 -C panic=abort -C debuginfo=0 -C overflow-checks=yes --emit=link`。输入生成、独立重放和验答不计入命令用时。两个输入字节 17 和 59 分别验证，每次的输出和状态均受检查。离线项目和验证窗口示例应输出 42。

Core i5-14490F，Linux 7.0.0-48-generic，powersave，rustc 1.99.1、GCC 15.2、Clang 21.1.8。工具、缓存和临时产物位于 iSCSI。共享主机未锁频，未清页缓存。JSON 记录样本、工具摘要、核号和首尾负载。下表为进程毫秒中位数，箭头左旧右新，倍率为同组 rustc 中位数除以新版 Clang 列中位数。每组预热一轮，计时十轮。

| 驱动与数据 | 函数 | GCC | Clang | rustc | Clang 倍率 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [直接，CPU 4](../benchmarks/results/bootstrap-bounded-direct-4.json) | 64 | 133.714 → 147.448 | 129.557 → 115.214 | 109.031 | 0.946 |
| 直接，CPU 4 | 512 | 1,512.176 → 1,068.620 | 682.812 → 678.134 | 767.150 | 1.131 |
| [直接，CPU 6](../benchmarks/results/bootstrap-bounded-direct-6.json) | 2,048 | 6,120.220 → 4,825.831 | 2,620.629 → 2,478.734 | 11,689.258 | 4.716 |
| [Clang，CPU 10](../benchmarks/results/bootstrap-bounded-clang-10.json) | 64 | 179.797 → 175.237 | 156.037 → 146.776 | 132.658 | 0.904 |
| Clang，CPU 10 | 512 | 1,710.280 → 1,359.948 | 843.111 → 731.650 | 888.215 | 1.214 |
| Clang，CPU 10 | 2,048 | 6,558.284 → 4,677.820 | 2,520.865 → 2,401.507 | 12,156.067 | 5.062 |
| [Clang，CPU 8](../benchmarks/results/bootstrap-bounded-clang-8.json) | 2,048 | 6,971.977 → 5,311.588 | 3,032.826 → 2,918.830 | 13,138.474 | 4.501 |

2,048 函数的三组中，GCC 每轮都更快。Clang 分别只有 5、7、4 轮更快，CPU 8 上逐轮新旧耗时比的中位数为 1.016。按每轮 rustc 与新版 Clang 配对求比，三组中位数为 4.695、4.888、4.519，超过五倍的轮数为 1、4、1。CPU 10 的 5.062 只适用于分开取中位数的这一组。64 函数仍比 rustc 慢，直接驱动配 GCC 的中位时间还上升 10.3%。优化冷构建未稳定达到五倍。

每组还独立重放一次发射 C、从标准输入编译对象和链接，每轮完整构建与对应重放的产物 SHA-256 匹配。直接驱动的 2,048 函数发射用时 59.274 → 58.455 ms，GCC 编译 4,750.434 → 3,605.433 ms、链接 12.415 → 11.841 ms，Clang 编译 2,173.175 → 1,815.509 ms、链接 25.709 → 21.273 ms。直接驱动的 512 函数单次发射出现明显长尾，墙钟 16.834 → 340.956 ms，进程 CPU 14.089 → 15.236 ms。各阶段有独立的进程启动和文件开销。

[小程序](../benchmarks/results/bootstrap-bounded-small-8.json)固定 CPU 8，预热一轮，计时十二轮。仅单函数的 C 由 17,863 缩至 17,791 字节，其余三项 C 逐字节相同。每项的旧新成品按外部工具分别比较也都相同。

| 负载 | GCC 毫秒 | Clang 毫秒 | rustc 毫秒 |
| --- | ---: | ---: | ---: |
| 单函数 | 54.544 → 54.799 | 75.891 → 79.284 | 76.687 |
| 离线三包 | 52.186 → 53.050 | 79.950 → 78.716 | — |
| 验证窗口 | 82.860 → 82.690 | 90.995 → 90.005 | — |
| 32 个向量函数 | 251.116 → 247.444 | 590.590 → 580.662 | 444.472 |

## 内存和成品

[前三档各六轮](../benchmarks/results/bootstrap-bounded-memory-6.json)，[4,096 函数四轮](../benchmarks/results/bootstrap-bounded-large-6.json)，不预热。另用 CPU 6 在完整命令外加 `/usr/bin/time -f %M`。每格为各轮最高 RSS 的中位数，单位 KiB，不把同时存在的进程相加。每轮都执行两个输入并核对摘要。[符号数据](../benchmarks/results/bootstrap-bounded-symbols.json)按相同 SHA-256 关联 `nm -S --size-sort` 中 `t f` 后接数字的局部文本符号与最大符号。

| 函数 | GCC RSS | Clang RSS | GCC 局部函数 | GCC 成品字节 |
| --- | ---: | ---: | ---: | ---: |
| 64 | 37,508 → 36,920 | 99,226 → 99,080 | 0 → 0 | 20,440 → 20,440 |
| 512 | 90,206 → 104,256 | 115,758 → 115,216 | 300 → 1 | 82,664 → 65,528 |
| 2,048 | 297,074 → 388,482 | 176,346 → 175,242 | 1,197 → 1 | 286,104 → 221,176 |
| 4,096 | 484,636 → 546,426 | 259,972 → 256,136 | 2,391 → 1 | 569,256 → 417,784 |

GCC 输出中独立保留的辅助函数减少，最大函数变大，512、2,048、4,096 档编译内存分别上升 15.6%、30.8%、12.8%。符号数只能观察生成结果，不能单独确定内存分配原因。Clang 四档成品旧新逐字节相同。单独测内存时，2,048 函数的 Clang 用时中位数反而从 2,191.171 升至 2,228.235 ms。4,096 档 GCC 从 14,304.899 降至 9,454.881 ms，Clang 从 8,100.366 降至 5,527.839 ms。该档没有同步测 rustc，不计算倍率。

## 用户程序运行

[运行比较](../benchmarks/bootstrap_bounded_run.py)按 `bench.functions` 生成相同的辅助函数。外层循环重复调用整条链，累计结果并递增后进入下一轮，总计 6,553,600 次辅助调用。另测一百万个十进制数的数位处理和一千万次带符号的掩码偏移。程序从标准输入读入 17 或 59，独立计算期望值，核对进程状态、标准输出和空诊断。两个输入各预热两轮、计时十六轮，下表为每格 32 个进程耗时的毫秒中位数，包含启动退出。

[CPU 4](../benchmarks/results/bootstrap-bounded-run-4.json)使用 `74f94c2` 的脚本，按顺序把调用直接写进循环体。

| 负载 | GCC | Clang | 优化 Rust |
| --- | ---: | ---: | ---: |
| 64 函数 | 6.256 → 6.089 | 6.088 → 6.076 | 6.644 |
| 512 函数 | 14.661 → 8.811 | 9.903 → 9.426 | 12.676 |
| 2,048 函数 | 16.338 → 13.260 | 12.854 → 13.046 | 13.682 |
| 十进制数位 | 7.719 → 7.352 | 8.395 → 8.049 | 8.831 |
| 掩码偏移 | 5.906 → 4.478 | 5.348 → 5.428 | 5.485 |

`0473875` 将这一循环体扩展到 4,096 个调用，本机外部 Clang 21.1.8 对旧新版输入都异常退出。独立重放 C 编译时均收到信号 11。两版公开构建报告 `#error link C compiler failed`，未生成目标可执行文件，见[失败记录](../benchmarks/results/bootstrap-bounded-profile.json)的 `clang_loop`。这组没有计入有效运行样本。保留原有资源限制和编译参数。

[CPU 2](../benchmarks/results/bootstrap-bounded-run-2.json)使用 `dca0466` 的脚本，四档都在 Xeno 和 Rust 中把整条调用链放入单独一个函数，循环体每轮调用它一次。

| 负载 | GCC | Clang | 优化 Rust |
| --- | ---: | ---: | ---: |
| 64 函数 | 5.709 → 5.743 | 5.677 → 5.688 | 5.803 |
| 512 函数 | 16.553 → 10.662 | 12.807 → 12.626 | 12.631 |
| 2,048 函数 | 15.894 → 12.845 | 12.090 → 11.895 | 12.630 |
| 4,096 函数 | 17.562 → 13.536 | 13.118 → 12.962 | 13.563 |
| 十进制数位 | 7.596 → 7.472 | 8.486 → 8.595 | 8.633 |
| 掩码偏移 | 5.586 → 4.487 | 4.353 → 4.026 | 5.096 |

分组版 GCC 512 至 4,096 档中位数低 19.2% 至 35.6%，64 函数却慢了 0.6%。十进制数位的 GCC 墙钟虽略降，进程 CPU 从 7.005 升至 7.080 ms。两个表内全部 Clang 成品和直接 ELF 在各自组内新旧字节相同。直接 ELF 分组版 4,096 档为 102.896 → 103.630 ms，远慢于同组优化 Rust，此次没有优化这一后端。

另在 [CPU 4 复跑七项控制负载](../benchmarks/results/bootstrap-bounded-division-4.json)。模乘、最大公约数、向量、窄正数、宽正数、负数和宽窄混合的直接 ELF、GCC、Clang 共 21 对成品，逐对摘要相同。七项中 GCC 进程中位数变化 −2.1% 至 +0.6%。相同字节下的耗时变化不能归因于机器码改进。

## 七包编译器

[冷构建](../benchmarks/results/bootstrap-bounded-compiler-6.json)固定 CPU 6，用直接驱动编译同一份旧七包源码，未预热，各两轮。C 从 6,322,693 缩至 6,321,085 字节，少 19 处加法检查与 2 处减法检查。新旧驱动编译同一份项目，以相同外部参数各自链接，成品必须重建旧项目得到相同的旧版直接 ELF，并运行离线三包输出 42。

| 外部工具 | 旧版两次，秒 | 新版两次，秒 | 中位耗时变化 | 成品字节 |
| --- | ---: | ---: | ---: | ---: |
| GCC | 29.466、37.150 | 33.607、34.068 | +1.6% | 1,637,192 → 1,637,176 |
| Clang | 34.527、32.979 | 27.371、31.812 | −12.3% | 1,789,240 → 1,789,240 |

两组旧新产物各自摘要不同。GCC 两轮各有一次回退和一次改善，独立单次重放 GCC 编译对象从 32.837 升到 42.397 秒，Clang 从 32.594 升到 33.727 秒。系统一分钟平均负载从 26.35 变为 15.77，样本不足以断言大型项目的稳定收益。

### 优化版编译器作为用户程序运行

[四个成品轮换](../benchmarks/results/bootstrap-bounded-rebuild.json)，使用刚才同源构建出的四份优化版编译器，各自反复重建同一旧项目。每轮先构建直接 ELF 再发射 C，逐字节与旧版参考值核对。各组预热两轮、计时 32 轮。单位为进程毫秒中位数。

| CPU | GCC 构建 ELF | GCC 发射 C | Clang 构建 ELF | Clang 发射 C |
| --- | ---: | ---: | ---: | ---: |
| 8 | 135.062 → 129.623 | 168.835 → 171.898 | 113.657 → 119.101 | 167.085 → 168.555 |
| 2 | 132.036 → 130.788 | 169.349 → 166.479 | 99.094 → 110.626 | 157.165 → 157.991 |
| 0 | 97.475 → 93.044 | 130.965 → 133.542 | 87.689 → 90.031 | 126.029 → 125.537 |

三组中 GCC 构建直接 ELF 的中位耗时均有下降。Clang 该项上升 2.7% 至 11.6%，对应进程 CPU 时间也上升了 2.1% 至 10.1%。进一步比较 Clang 成品的 `nm -S --size-sort`，共 992 个 `t` 或 `T` 符号有地址和长度。只有 C 包的 `parse_operand`（`f1464`）长度变化，从 11,514 增到 11,563 字节，后续 40 个符号地址移动。不能由此断言是某条指令导致的耗时变化。

在独立 C 副本中按表达式类型重建七种部分改写，全部重新编译链接，并核对重建结果。只替换[字符串八进制转义](../bootstrap/backends/c/operators.xeno)中的两处加法（`48 + ch / 64`、`48 + ch % 8`），Clang 成品就与完整改写逐字节相同。仅替换全部商加减、仅替换全部余数加减、仅替换掩码或仅替换两个字面量时，成品反而都与旧版相同。见[剖析数据](../benchmarks/results/bootstrap-bounded-profile.json)的 `compiler_clang_subsets`。

另[只比较两份 Clang 成品](../benchmarks/results/bootstrap-bounded-random.json)，用相同的启动路径和输出名，逐轮随机先后，只重建直接 ELF，每份仍与旧参考值比对。每组两轮预热、64 轮计时。

| CPU | 墙钟毫秒 | 进程 CPU 毫秒 | 逐轮新旧墙钟比中位数 |
| --- | ---: | ---: | ---: |
| 4 | 115.595 → 110.047 | 102.732 → 96.209 | 0.963 |
| 8 | 116.002 → 117.388 | 104.350 → 105.168 | 0.997 |
| 2 | 121.196 → 120.210 | 109.651 → 104.605 | 0.959 |
| 0 | 114.341 → 113.312 | 103.460 → 102.328 | 0.978 |

这四组独立比较的墙钟中位数变化为 −4.8% 至 +1.2%。未稳定复现四工具轮换的回退。两种测法的负载、执行顺序、启动路径及相邻任务不同，不能排除真实的工作负载相关回退。

### 自举固定点

各用自己的源码，旧新版直接 ELF 均为 1,613,824 字节，SHA-256 前缀分别为 `123270b1b277`、`f82de2dd9d3e`。新版编译新版项目的 C 为 6,324,979 字节，摘要前缀 `6d9763feb2a2`，与上面固定旧源码的测量分开。空 PATH 从已有自举工具升级、Rust 种子独立重建、连续三代和重新链接均复现各自对应的 ELF。GCC 和 Clang 构建的两套优化版也逐字节复现各自版本的 ELF 与 C。

两个版本均通过[重建脚本](../scripts/bootstrap-toolchain.sh)，含三种执行路径、Z3、92 条序列义务、两条 Lean 复核路径以及错误契约不得发布。下列 Cargo 命令在 GCC、Clang 下各通过 72 项，含三条原有算术定理和六条新增 Lean 结论、契约、独立 C 调用方、链接顺序与自举核心重放。

## 复验

在含本次提交的仓库根目录，照[常量除数的复验步骤](bootstrap-release-cost.md#复验)从开头到 `bench=benchmarks/bootstrap_release.py` 这一行准备两份工具和七包目录。把其中两处 `3a539c6` 改为 `f077cc5`，把 `fd66bd6` 改为 `9d1991b`。保持 iSCSI 缓存路径，仅对自举程序停用项目缓存。独立重建和计时可复用如下命令，核号按本机可用性选择。

```bash
taskset -c 4 python3 "$bench" "$old/xeno" "$new/xeno" --cases 64 512 > "$TMPDIR/direct-4.json"
taskset -c 6 python3 "$bench" "$old/xeno" "$new/xeno" --cases 2048 > "$TMPDIR/direct-6.json"
taskset -c 8 python3 "$bench" "$old/xeno" "$new/xeno" --cases 1 offline window v32 \
  --samples 12 > "$TMPDIR/small-8.json"
taskset -c 10 python3 "$bench" "$old/clang" "$new/clang" --cases 2048 512 64 > "$TMPDIR/clang-10.json"
taskset -c 8 python3 "$bench" "$old/clang" "$new/clang" --cases 2048 > "$TMPDIR/clang-8.json"
taskset -c 6 python3 "$bench" "$old/xeno" "$new/xeno" --cases compiler \
  --warmups 0 --samples 2 > "$TMPDIR/compiler-6.json"
git show 74f94c2:benchmarks/bootstrap_bounded_run.py > "$TMPDIR/loop.py"
taskset -c 4 env PYTHONPATH=benchmarks python3 "$TMPDIR/loop.py" \
  "$old/xeno" "$new/xeno" > "$TMPDIR/run-4.json"
taskset -c 2 python3 benchmarks/bootstrap_bounded_run.py \
  "$old/xeno" "$new/xeno" > "$TMPDIR/run-2.json"
taskset -c 4 env -u XENO_CACHE_DIR python3 benchmarks/bootstrap_division.py \
  "$old" "$new" run > "$TMPDIR/division-4.json"
python3 benchmarks/bootstrap_bounded_check.py "$old/xeno" "$new/xeno"
python3 benchmarks/bootstrap_release_check.py "$old/xeno" "$new/xeno"
lean -DwarningAsError=true proof/BoundedArithmetic.lean
for cc in gcc clang
do
  CC="$cc" cargo test --locked --offline --test bootstrap_c_library --test packaging \
    --test bootstrap --test bootstrap_cc
  CC="$cc" cargo test --locked --offline --test selfhost -- toolchain::c_backend \
    toolchain::optimized toolchain::release_order toolchain::replay_core
done
```

七包成品执行对照沿用上述复验页的第二段脚本，分别固定 CPU 8、2、0，把 `samples` 设为 32。只测两份 Clang 成品时，在同一目录创建指向当次可执行文件的链接 `tool`，使用该固定启动路径并输出到 `new`。每轮重置次序为 `["before", "after"]`，用该组共用的 `random.Random(1023)` 执行 `shuffle`，包括两轮预热。每次重建后核对直接 ELF 的字节，删除输出及链接。原始 JSON 保留顺序和各次耗时。

以下脚本复验 RSS、符号和产物摘要，使用前一段准备的两个可执行文件。

```bash
taskset -c 6 python3 - "$old/xeno" "$new/xeno" <<'PY'
from pathlib import Path
import json, os, re, shutil, subprocess, sys, tempfile
sys.path.insert(0, 'benchmarks')
import bench
from bootstrap_release import digest, order, workload

os.environ.pop("XENO_CACHE_DIR", None)
old, new = map(Path, sys.argv[1:])
tools = {phase + "_" + cc: (tool, shutil.which(cc))
         for phase, tool in (("before", old), ("after", new)) for cc in ("gcc", "clang")}
for size in ("64", "512", "2048", "4096"):
    rows = {key: {} for key in tools}
    with tempfile.TemporaryDirectory() as src:
        args, _, answers = workload(size, Path(src), old)
        for i in range(4 if size == "4096" else 6):
            for key in order(list(tools), i):
                with tempfile.TemporaryDirectory() as out:
                    tool, cc = tools[key]
                    exe, rss = Path(out) / "app", Path(out) / "rss"
                    cmd = ["/usr/bin/time", "-f", "%M", "-o", rss, tool, "build",
                           *args, "--release", "--cc", cc, "-o", exe]
                    elapsed, stdout, stderr = bench.run(cmd)
                    if stdout or stderr:
                        raise ValueError((key, stdout, stderr))
                    row = rows[key]
                    if not i:
                        lines = subprocess.check_output(["nm", "-S", "--size-sort", exe],
                                                        text=True).splitlines()
                        local = sum(bool(re.search(r" t f\d+", line)) for line in lines)
                        row.update(sha256=digest(exe), bytes=exe.stat().st_size,
                                   local_functions=local, largest=lines[-1])
                    if digest(exe) != row["sha256"]:
                        raise ValueError(key)
                    row.setdefault("maxrss_kib", []).append(int(rss.read_text()))
                    bench.record(row, "build", elapsed, True)
                    for seed, want in zip(bench.SEEDS, answers, strict=True):
                        bench.execute(exe, seed, want)
        print(size, json.dumps(bench.finish(rows)))
PY
```
