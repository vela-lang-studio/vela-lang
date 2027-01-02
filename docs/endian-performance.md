# 有契约的大小端读写基准

基准程序每轮用[标准库](bytes.md)从向量中按大端读取一个 `u64`，与累积值和循环下标异或，再向同一位置按小端写回。在最初的逐字节断言对照中，GCC 生成的程序从 Rust 运行耗时的 1.722 倍降到 0.909 倍，Clang 从 0.865 倍降到 0.755 倍。两者均满足[原生运行的 1.25 倍判据](requirements.md)。加入使用相同移位加法并用按位或检查的 Rust 对照后，优化后的 GCC 和 Clang 分别为其运行时间的 1.125 和 0.937 倍。这是一个有重复读写、运行时检查和真实数据依赖的负载。单项结果无法推及其他应用，优化构建仍需等待 C 编译和链接。

## 对照与复现

[Xeno](../benchmarks/endian.xeno) 与 [Rust](../benchmarks/endian.rs) 都用 1,032 个 `i64` 元素存放逻辑字节。每个进程从标准输入读一个字节，初始化向量，访问偏移 `(i * 17) & 1023`，循环 200 万次。两份 Rust 对照都使用同样的索引和字节范围检查、逐字节写入结果断言、写后等长断言及受检查的整数运算。`rust` 用 `from_be_bytes` 和逐字节读取后置断言。`rust_matched` 使用与优化后 Xeno 相同的按位权加法和按位或后置检查。两边的优化器都可以消去能判定为多余的检查。

[测量脚本](../benchmarks/endian.py)用 Python 的 `int.from_bytes` 和 `int.to_bytes` 独立计算预期结果。每次构建后分别用输入 17 和 59 检查输出 `5655665511290412220` 和 `6587066209225968041`。执行计时也逐次核对标准输出、标准错误和退出状态。

在 Linux x86-64 上运行以下命令。需要已下载的种子依赖和可用的 GCC、Clang、rustc 及 Python 3。按本机可用的逻辑 CPU 调整 `taskset`。

```sh
set -eu
cargo build --release --locked --offline
export XENO="${CARGO_TARGET_DIR:-target}/release/xeno"
out=$(mktemp)
taskset -c 4 python3 -B benchmarks/endian.py > "$out"
python3 - "$out" <<'PY'
import json, sys
rows = json.load(open(sys.argv[1]))["results"]
assert set(rows) == {"rust", "rust_matched", "gcc", "clang"}
for name, row in rows.items():
    print(name, row["median_ms"], row["relative_to_rust"], row["relative_to_matched"])
    assert row["outputs"] == [5655665511290412220, 6587066209225968041]
    assert len(row["release_ms"]) == len(row["execute_ms"]) == 48
    if name in ("gcc", "clang"):
        assert max(row["relative_to_rust"], row["relative_to_matched"]) <= 1.25
PY
```

冷构建每次使用新输出目录和独立的 Xeno 缓存目录，计入链接。Xeno 用 `build --release` 和宿主 C 编译器的 `-O3`，rustc 用 `opt-level=3`、`overflow-checks=yes`、`panic=abort`、`debuginfo=0`。种子构建、生成预期结果、SMT 证明和核对输出都在计时窗口外。未清空系统页面缓存。热运行复用各自最后一次构建的产物，每次启动新进程，计入启动、输入、计算、输出和退出。

## 实测

Intel Core i5-14490F 逻辑 CPU 4，Linux x86-64，调频策略 powersave，GCC 15.2.0，Clang 21.1.8，rustc 1.99.1，Python 3.14.4。构建和运行各预热 4 轮，再测 32 轮。三种工具按六种排列轮换，每个排列连续使用两个输入。表中为独立进程中位耗时，单位毫秒。比值按同一轮测量中的 Rust 中位数计算。

| 版本 | 工具 | 冷构建 | 热运行 | 运行耗时 ÷ Rust |
| --- | --- | ---: | ---: | ---: |
| [基线 01fb2c9](../benchmarks/results/endian-before.json) | Xeno + GCC | 64.570 | 14.168 | 1.722 |
| 基线 | Xeno + Clang | 68.911 | 7.112 | 0.865 |
| 基线 | Rust | 84.477 | 8.225 | 1.000 |
| [优化 4d1ae34](../benchmarks/results/endian.json) | Xeno + GCC | 59.887 | 7.483 | 0.909 |
| 优化 | Xeno + Clang | 67.591 | 6.217 | 0.755 |
| 优化 | Rust | 84.344 | 8.234 | 1.000 |

[同一优化版本的另一组样本](../benchmarks/results/endian-repeat.json)中，三种程序都明显变慢，GCC、Clang、Rust 分别为 15.350、13.086、16.966 毫秒，耗时比分别为 0.905、0.771、1.000。CPU 亲和性无法排除调频和其他进程的影响。保留两组原始数据，表中采用 Rust 耗时与基线接近的一组。

### 使用相同读取表达式复测

[四组原始数据](../benchmarks/results/endian-matched.json)使用提交 `453807a`。同一台机器、相同 CPU 和编译参数。当前脚本在四轮预热后计时 48 轮，四种产物的 24 种顺序分别跑两次，每个输入一次。旧版的 32 轮不能平均覆盖全部六种顺序。新对照也明确保留了 Rust 源码中两种表达方式造成的耗时差异。

| 产物 | 冷构建，毫秒 | 运行，毫秒 | 相对逐字节 Rust | 相对移位加法 Rust |
| --- | ---: | ---: | ---: | ---: |
| Xeno + GCC | 61.370 | 7.631 | 0.914 | 1.125 |
| Xeno + Clang | 70.155 | 6.355 | 0.761 | 0.937 |
| Rust 逐字节 | 87.779 | 8.347 | 1.000 | 1.230 |
| Rust 移位加法 | 85.898 | 6.784 | 0.813 | 1.000 |

两种原生后端在这个负载的两份对照下达到运行耗时判据。GCC 生成的程序比移位加法 Rust 慢约 12.5%。优化编译的冷耗时仍高于 Rust 的五分之一。

## 优化和复核

- [原生运行时](../src/backends/c/runtime.h)把向量存储声明为指向未知长度数组的指针。使用 `(*v->data)[i]` 访问同一批 `int64_t` 元素。容量倍增前仍检查分配字节数，读写先检查下标，弹出先检查非空。GCC 的优化输出把相邻访问表示为同一基址的不同偏移，消除了本例原先七次写后重读。改动集中在向量实现，所有端序共用它。
- [两种 64 位读取](../std/bytes.xeno)保留偏移及各字节的前置条件。后置条件规定移位后按位或拼接的完整字值，函数体用带溢出检查的加法按位权求和。每个字节只占独立的 8 位，各项非负，总和最多为 `2^64 - 1`。每步都无溢出，拼接与求和相等。[调用方证明](../tests/bytes.rs)在任意合法输入上从结果分别取出八个字节，逐个证明等于原来的元素。反向测试从给定整数的八个字节推出完整返回值，并将最高位的移位量改为 57 验证反例。写入契约及长度断言保持不变。
- 架构复查保留通用的向量访问和契约求值路径。标准库用普通 Xeno 表达端序，C 后端无需识别函数名。复用[现有测量工具](../benchmarks/bench.py)的编译参数、计时和结果核对，以独立进程比较四种构建产物。

按[验证与执行步骤](bytes.md#验证与执行)重放了库和计数器示例的 `verify --total` 查询。另在临时副本中把最高字节的实现左移量从 56 改为 57，保留规格。静态验证给出后置条件反例。输入八个值为 1 的字节时，解释器、JIT、独立 Wasm、直接 ELF、GCC 和 Clang 均以 `postcondition failed` 失败。负字节、256 和短缓冲区均触发前置条件失败。两种端序读取八个 `0xff` 均得到最大 `u64`。

验证结论覆盖库和示例的带类型 IR。计时程序入口的 `io::read` 尚不支持静态验证。对照结果和运行时陷阱测试不能证明 C 优化器、分配器或最终机器码的正确性。
