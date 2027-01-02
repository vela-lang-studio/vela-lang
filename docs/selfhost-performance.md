# 自举工具链单文件基准

在 [`4d74961`](https://github.com/vela-lang-studio/vela-lang/commit/4d749614c2c48b5cc32e7060edd87790eb1096d8) 上，**编译器自身的优化方式**显著影响用户程序的编译时间。以 4,096 个函数为例，直接自举的编译器开发构建耗时 1,323.55 毫秒，超过 rustc 的 1,020.90 毫秒。让 Xeno 用 Clang 优化自身，再做相同的开发构建，耗时 140.76 毫秒。两次生成的用户程序 SHA-256 一致。下面区分构建编译器、编译用户程序和运行用户程序。

后续[缩短商余的优化构建时间](bootstrap-release-cost.md)沿用相同的标量函数生成器，给出包含链接的对照和小项目回退。本文保留原始基点的数据。

## 测量对象

[自举工具链项目](bootstrap-toolchain.md)含七个包。三份自举编译器使用同一份源码。表中简称是[原始记录](../benchmarks/results/selfhost-cold.json)里的字段。

| 编译器 | 生成方法 | 可执行文件字节 | SHA-256 前缀 |
| --- | --- | ---: | --- |
| `direct` | Xeno 开发后端生成对象并自行链接 | 1,671,168 | `08a656fafc9d` |
| `gcc` | 上一行工具以 `--release --cc /usr/bin/gcc` 构建编译器 | 1,476,952 | `8bae69c34493` |
| `clang` | 同一工具以 `--release --cc /usr/bin/clang` 构建编译器 | 1,634,040 | `25566462d480` |

三种编译器分别组装全部包、执行锁定离线示例并重建工具。项目目录分别与原项目一致，示例都输出 `42`，重建的直接 ELF 都匹配第一行。三份 C11 源码均为 5,783,343 字节，摘要前缀 `9f6caa1066d5`。由重建的直接 ELF 再生成两份优化编译器，分别与表中对应版本逐字节相同。单次自编译实测 GCC 26.94 秒、Clang 25.64 秒。这两项是生成编译器的成本，未计入下表。从全新 Rust 种子启动的三代和保留对象重链也匹配第一行。

## 检查和开发构建

Intel Core i5-14490F，Linux x86-64，rustc 1.99.1，GCC 15.2，Clang 21.1。工具和数据位于 iSCSI 上，每次创建新目录并启动独立进程。固定逻辑 CPU 2，使用 powersave，主机有其他工作，未锁频或清空系统页缓存。每个尺寸和命令预热 2 次，测量 8 次。顺序逐轮轮转并反向，四种编译器在每个位置各出现两次。

[基准程序](../benchmarks/selfhost_bench.py)复用[同一批函数及独立答案](../benchmarks/bench.py)。各辅助函数的源码逐字节相同，执行分支、取余、除法和加法。入口按顺序调用所有函数，分别给定输入字节 17 和 59。每份可执行文件都需产生正确输出且标准错误为空。所有计时从启动进程前到进程退出，输入生成、摘要核对和构建后的试运行单独排除。冷构建没有项目缓存或增量编译。Xeno 和 Rust 的标准库、启动代码及 I/O 实现有差异。

下表每格为检查与开发构建的中位耗时，单位毫秒，两个命令分别计时。Xeno 使用 `check` 和 `build`。Rust 使用 `--emit=metadata` 和 `--emit=link`，均开启溢出检查、`panic=abort`、`debuginfo=0` 和 `opt-level=0`。构建均包含链接。两边检查的实际工作不同，Xeno 在检查函数体时也会调用目标操作。

| 辅助函数个数 | direct | gcc | clang | rustc |
| ---: | ---: | ---: | ---: | ---: |
| 64 | 3.882 / 5.216 | 1.548 / 2.488 | 1.398 / 2.419 | 26.963 / 72.211 |
| 256 | 13.825 / 19.075 | 2.659 / 4.951 | 2.470 / 4.579 | 45.258 / 112.033 |
| 512 | 34.328 / 41.743 | 5.267 / 8.410 | 4.981 / 7.722 | 72.867 / 172.072 |
| 1,024 | 102.189 / 107.024 | 14.496 / 18.322 | 12.994 / 15.936 | 129.757 / 284.378 |
| 2,048 | 351.560 / 368.221 | 41.736 / 53.345 | 36.881 / 52.194 | 222.376 / 513.893 |
| 4,096 | 1,270.109 / 1,323.553 | 140.717 / 161.333 | 133.338 / 140.761 | 446.174 / 1,020.896 |

两款优化过的编译器开发构建耗时为 rustc 的 1/6.33 至 1/29.85，六档均达到[五倍参考线](requirements.md)。直接自举编译器只在 64 和 256 两档达到该线。2,048 增至 4,096 个函数时，三款自举编译器的检查耗时分别增至 3.61、3.37 和 3.62 倍，rustc 增至 2.01 倍。实测揭示了增长问题，不能外推到任意语法和项目。

[后续函数索引测量](bootstrap-lookup.md)复查了这个增长问题，保留原始输入和顺序偏差对照。

## 函数声明顺序

[位置试验](../benchmarks/selfhost_lookup.py)只移动声明。定义 n 个各加一的函数，先把每个调用一次，再调用 `f0000` 共 n 次。把 `f0000` 从第一项移至第 n 项时，正文、调用顺序、程序总字节数和两组答案都不变。先实际构建并执行两版，再用逻辑 CPU 8 交替测量检查，预热两轮后取八轮中位数。每格依次是首位和末位的毫秒数。

| 辅助函数个数 | [direct](../benchmarks/results/selfhost-position-xeno.json) | [gcc](../benchmarks/results/selfhost-position-gcc.json) | [clang](../benchmarks/results/selfhost-position-clang.json) |
| ---: | ---: | ---: | ---: |
| 256 | 13.252 / 19.024 | 2.425 / 2.948 | 2.657 / 3.389 |
| 512 | 38.518 / 61.731 | 4.959 / 7.178 | 4.322 / 6.475 |
| 1,024 | 117.498 / 219.096 | 13.784 / 22.761 | 11.797 / 21.685 |
| 2,048 | 382.845 / 708.126 | 43.548 / 77.481 | 34.220 / 62.396 |

该版[声明检查](https://github.com/vela-lang-studio/vela-lang/blob/4d749614c2c48b5cc32e7060edd87790eb1096d8/bootstrap/frontend/declarations.xeno#L1-L10)和[调用解析](https://github.com/vela-lang-studio/vela-lang/blob/4d749614c2c48b5cc32e7060edd87790eb1096d8/bootstrap/frontend/calls.xeno#L223-L229)都从头顺序查找。仅后 n 次调用，就需额外检查 n × (n − 1) 个候选。2,048 档为 4,192,256 个候选，这是按查找逻辑推导的计数。查找还受模块和名字比较开销影响，不能将总时间差全部归于单一指令。

## 用户程序的优化构建

下表固定用户程序使用的 C 编译器，把生成 Xeno 编译器的方式保留为列。Xeno 的 `--release` 生成 C11、以 `-O3` 编译成目标文件、调用宿主链接器并检查结果。rustc 改用 `opt-level=3`，保持溢出检查。每组都重新测量 rustc，使用同组对照。表中为毫秒中位数。

| 用户程序工具 | 辅助函数个数 | direct | gcc | clang | rustc |
| --- | ---: | ---: | ---: | ---: | ---: |
| [GCC](../benchmarks/results/selfhost-gcc.json) | 64 | 170.619 | 166.753 | 159.137 | 137.387 |
| GCC | 512 | 1,483.627 | 1,633.667 | 1,620.143 | 805.117 |
| GCC | 2,048 | 7,431.385 | 6,673.348 | 6,831.227 | 12,190.363 |
| [Clang](../benchmarks/results/selfhost-clang.json) | 64 | 122.312 | 118.598 | 128.614 | 94.149 |
| Clang | 512 | 675.723 | 656.993 | 719.285 | 779.570 |
| Clang | 2,048 | 3,223.988 | 2,760.274 | 2,609.754 | 11,158.988 |

64 个函数时，两个优化构建组的 rustc 均快于三款自举编译器。所有尺寸中最大的同组加速比为 4.28 倍，未达到五倍。外部编译和链接的成本仍在总量内。

## 运行成本和除法

核对输出后再分别计时。每轮对两个输入各运行一次，五个产物按轮转及反向顺序执行。预热 2 轮，测量 20 轮，共 40 个独立进程样本。首轮使用[逻辑 CPU 2](../benchmarks/results/selfhost-run.json)，复测使用[逻辑 CPU 8](../benchmarks/results/selfhost-run-repeat.json)。下表分别给出两次测量的毫秒中位数。三种编译器生成同一类 Xeno 程序时都需匹配同一个 SHA-256，故每种产物只计一列。

| 负载 | 开发 ELF | 优化 GCC | 优化 Clang | Rust 开发 | Rust 优化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1,000 万次模乘递推 | 56.508 / 58.988 | 33.767 / 35.239 | 35.281 / 36.756 | 59.753 / 62.310 | 30.956 / 32.261 |
| 100 万次最大公约数 | 57.939 / 62.305 | 48.168 / 50.503 | 37.189 / 39.485 | 60.472 / 64.063 | 37.472 / 41.057 |
| 400 万整数压入再弹出 | 27.416 / 44.083 | 14.008 / 21.282 | 13.739 / 21.090 | 36.881 / 59.253 | 14.952 / 21.238 |

两批原始样本合并后分别取中位数，再除以同负载的优化 Rust 中位数。GCC 三项为 1.093、**1.258**、0.974 倍，Clang 为 1.141、0.982、0.944 倍。GCC 生成的最大公约数程序分两次为 1.285 和 1.230 倍，首次和合并值都超过 1.25 参考线。开发 ELF 相对优化 Rust 为 1.831、1.528、2.003 倍。各轮来自不同 CPU 和不同机器负载，尤其向量时间变化明显，合并值只作描述。Rust 产物包含临时源码路径，两轮摘要不同。Xeno 各类产物的两轮摘要各自相同。

对照了最大公约数内层循环的真实指令。开发 ELF 在文件偏移 `0x1769` 处用 `idiv rcx`，GCC 版本在地址 `0x11a6` 处也用 64 位有符号除法。Clang 在 `0x1262` 使用 `idiv r10`，还在 `0x127e` 使用 `div r10d`。rustc 也有 `idiv r11` 和 `div r11d`。后两者将两个操作数按位或再右移 32 位，高位全零时可走 32 位无符号除法。这是值得隔离测量的差异，尚未证明它能解释全部耗时差。种子已有[相应选择](fast-integers.md#指令选择和正确性边界)，任何移植都须保留除零和最小负数除以负一等陷阱语义。

## 复验

原始样本记录的基准工作树提交为 `6f13d28`。位置试验脚本当时在工作树中，随后以 `2615a36` 提交。按 `2615a36` 复验即可，三个提交的编译器源码相同。下述命令在该版本仓库根目录执行。需要 [Linux 自举环境](bootstrap-toolchain.md#构建和复验)、Rust、Python 3、GNU binutils、GCC、Clang 和可用的 CPU 编号。预先将 `TMPDIR`、`CARGO_TARGET_DIR` 和 `XENO_CACHE_DIR` 设为预期存储卷上的绝对目录。编译和链接阶段会运行受信任的宿主工具。

```sh
set -eu
export PYTHONDONTWRITEBYTECODE=1 CARGO_INCREMENTAL=0 LEAN_NUM_THREADS=1
d=$(mktemp -d)
cargo build --locked --offline --bin xeno
XENO="$CARGO_TARGET_DIR/debug/xeno" scripts/bootstrap-toolchain.sh -o "$d/xeno"
isolated() { env -i PATH=/nonexistent TMPDIR="$TMPDIR" "$@"; }
isolated "$d/xeno" bootstrap -o "$d/project"
for cc in gcc clang; do
    isolated "$d/xeno" build "$d/project" --locked --offline --release \
        --cc "$(command -v "$cc")" -o "$d/$cc"
done
for compiler in xeno gcc clang; do
    isolated "$d/$compiler" bootstrap -o "$d/project-$compiler"
    diff -r "$d/project" "$d/project-$compiler"
    isolated "$d/$compiler" build "$d/project-$compiler" --locked --offline -o "$d/check-$compiler"
    cmp "$d/xeno" "$d/check-$compiler"
    isolated "$d/$compiler" build "$d/project-$compiler" --locked --offline --emit c -o "$d/$compiler.c"
    cmp "$d/xeno.c" "$d/$compiler.c"
    test "$(isolated "$d/$compiler" run examples/offline --offline --locked)" = 42
done
sha256sum "$d/xeno" "$d/gcc" "$d/clang" "$d/xeno.c"
python3 benchmarks/selfhost_bench_check.py "$d"
measure() { taskset -c 2 python3 benchmarks/selfhost_bench.py "$d" "$@"; }
measure cold --sizes 64 256 512 1024 2048 4096 > "$d/cold.json"
measure cold --release-cc gcc > "$d/gcc.json"
measure cold --release-cc clang > "$d/clang.json"
measure --samples 20 run > "$d/run.json"
taskset -c 8 python3 benchmarks/selfhost_bench.py "$d" --samples 20 run > "$d/run-repeat.json"
for compiler in xeno gcc clang; do
    taskset -c 8 python3 benchmarks/selfhost_lookup.py "$d/$compiler" > "$d/position-$compiler.json"
done
```

另可在同一 shell 中生成用于检查除法的程序。GNU objdump 读取有节表的优化文件，直接 ELF 则按原始二进制查看。不同版本地址会变化。

```sh
python3 - "$d" <<'PY'
import sys
from pathlib import Path
sys.path.insert(0, "benchmarks")
import bench
from selfhost_bench import compile_once
root = Path(sys.argv[1])
_, _, src, answers = next(case for case in bench.workloads(100) if case[0] == "gcd")
for name, cc in [("elf", None), ("gcc", "gcc"), ("clang", "clang"), ("rust", None)]:
    compiler = None if name == "rust" else root / "xeno"
    stage = "build" if name == "elf" else "release"
    _, exe = compile_once(root, src, answers, compiler, stage, cc)
    exe.rename(root / ("gcd-" + name))
PY
objdump -D -b binary -m i386:x86-64 -M intel "$d/gcd-elf" > "$d/elf.dis"
for tool in gcc clang rust; do
    objdump -d -M intel "$d/gcd-$tool" > "$d/$tool.dis"
done
```

## 架构复查与证据范围

按 `improve-codebase-architecture` 复查 [V02 至 V04、V10、V15 至 V18](requirements.md)。复用原有的输入生成、Rust 参数、进程计时和答案核对。编译器自身的构建方式和用户产物分列记录。原始数据保留顺序、各次耗时、环境和编译器摘要。[烟测](../benchmarks/selfhost_bench_check.py)覆盖手算答案、重复尺寸拒绝、各类编译器产物一致性与位置试验。多次运行同一实现、对照输出和固定点检查都不能保证通用语义保持。日常编译未请求 SMT 或机器码证书，计时结果不能替代[形式化验证](certificates.md)。
