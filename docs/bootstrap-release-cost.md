# 自举 C11 的常量除数与优化构建成本

2027-01-02，在同一台 Linux x86-64 主机上，直接自举编译器用 `build --release` 构建含 2,048 个辅助函数的程序，含链接的中位耗时用 GCC 降低 13.5%，用 Clang 降低 23.3%。改用 Clang 生成的自举编译器复测，分别降低 10.2% 和 19.9%。后一轮最快组合的速度是同轮 rustc 的 **4.93 倍**，仍低于 [V03](requirements.md) 的五倍参考线。64 个函数这一档，两款工具都慢于 rustc。两个小型示例没有一致改善。

## 同一份用户程序

旧版 `3a539c6`，新版 `fd66bd6`，该项实验的后续提交补充测试、测量和文档。以下数据只比较这两个版本。驱动指编译 Xeno 源码的工具。表头的 GCC、Clang 指驱动用来编译 C11 并链接的外部工具。各格为完整进程耗时的毫秒中位数，箭头从旧版指向新版。比值是同轮 rustc 耗时除以新版 Xeno 耗时。

| 驱动和负载 | GCC | Clang | rustc | 比值 GCC / Clang |
| --- | ---: | ---: | ---: | ---: |
| 直接，64 函数 | 219.511 → 189.966 | 189.231 → 156.709 | 139.118 | 0.732 / 0.888 |
| 直接，512 函数 | 1,906.108 → 1,643.643 | 983.983 → 800.315 | 870.994 | 0.530 / 1.088 |
| 直接，2,048 函数 | 6,796.144 → 5,877.260 | 3,190.370 → 2,445.551 | 11,561.178 | 1.967 / 4.727 |
| Clang，2,048 函数 | 7,124.913 → 6,399.770 | 3,149.822 → 2,521.548 | 12,420.037 | 1.941 / 4.926 |
| 直接，32 个向量函数 | 289.746 → 286.534 | 677.075 → 673.689 | 503.274 | 1.756 / 0.747 |
| 直接，[离线三包](../examples/offline) | 59.580 → 63.203 | 85.116 → 89.284 | — | — |
| 直接，[向量窗口](../examples/verified/vector_window.xeno) | 89.849 → 88.664 | 96.668 → 98.790 | — | — |

[64 和 512](../benchmarks/results/bootstrap-release-4.json)、[2,048](../benchmarks/results/bootstrap-release-2.json)、[优化驱动复测](../benchmarks/results/bootstrap-release-repeat-10.json)分别固定逻辑 CPU 4、2、10，各预热一次，测 10 次。[向量和两个示例](../benchmarks/results/bootstrap-release-6.json)固定 CPU 6，预热一次，测 12 次。三包和窗口没有匹配的 Rust 源码。前四行用[相同函数体](../benchmarks/bench.py)，第五行用[相同的向量操作](../benchmarks/direct_vectors.py)。Rust 参数为 `opt-level=3`、`panic=abort`、`debuginfo=0`，开启溢出检查。Xeno 从同一快照完成检查、C 发射、`-std=c11 -O3 -pipe` 编译、对象检查、链接、程序检查和发布。

[基准](../benchmarks/bootstrap_release.py)逐轮轮转执行顺序并按周期反向。所有构建都使用新的输出目录，关闭 Xeno 应用缓存，不复用目标文件。计时含进程启动和退出，另记录子进程的用户与系统 CPU 时间。输入生成和验答不计时。匹配 Rust 的程序分别用输入字节 17、59 核验退出状态和完整输出，两个示例都应输出 42。表内每一种 Xeno 成品按外部工具分别比较，前后 SHA-256 全部相同。两个示例连 C 文本也相同，构建耗时仍有 −1.3% 至 +6.1% 的波动。

主机为 Core i5-14490F、Linux 7.0.0-48-generic、powersave，rustc 1.99.1、GCC 15.2、Clang 21.1.8。工具、缓存和临时产物均在 iSCSI。其它任务同时运行，未锁频或清空系统页缓存。JSON 保留各次测量、工具摘要、开始和结束时的系统负载。不同核心与轮次各自对照，表中倍率仅用同轮数据计算。

## 时间花在哪里

初查在旧版 Clang 驱动的 `--cc` 路径包上一层 `/usr/bin/time`，分别记录实际编译和链接调用的 CPU 时间。512 函数单独发射 C 用 7.1 ms。完整优化构建用 GCC 2,147.9 ms、Clang 1,200.8 ms，其中外部编译约 2,100 和 1,140 ms，分别占 98% 和 95%。2,048 函数上相应占比为 99% 和 98%。这些单次采样只用于定位。

基准另在每一组前各独立重放一次 `--emit c`、从标准输入编译对象、链接可执行文件，再逐一核对每次完整构建的摘要。直接驱动在 CPU 2 上重放 2,048 函数的结果如下，单位为毫秒。这三步各有独立启动和文件开销，不能相加代替完整命令的计时。

| 步骤 | 旧版 | 新版 |
| --- | ---: | ---: |
| 发射 C | 104.462 | 71.557 |
| GCC 编译 / 链接 | 6,270.752 / 13.306 | 5,312.174 / 13.290 |
| Clang 编译 / 链接 | 2,776.851 / 23.414 | 1,999.174 / 25.667 |

这一组 C 从 2,365,802 字节缩为 1,486,120 字节，`__builtin_constant_p` 的选择从 4,096 处降至零。换用 Clang 驱动时，同一份 C 的单次发射却从 40.167 ms 升至 44.513 ms。整组用时主要受外部编译影响。向量组消除了 32 处选择，完整构建只快 0.5% 至 1.1%。

## 安全条件与架构复查

[运算符发射](../bootstrap/backends/c/operators.xeno)只记住最近发射的一个常量的完整临时编号。仅当类型是 `i64` 或 `u64` 且其内部 `i64` 值大于零时记录，遇到其它常量就清空。商余的右端与该编号相同，说明除数既非零也非负一，能排除有符号最小值与负一组合的溢出。此时在已求值的两个同类型临时值上直接发射 `/` 或 `%`。动态值、零、负数、最高位为一的 `u64` 及产生新编号的类型转换保持原有检查。后续经宿主内联才能识别的常量仍走[动态宽窄选择](bootstrap-division.md)。求值顺序、位置和陷阱规则保持不变。

按 `improve-codebase-architecture` 复查时，判断依据集中在 C 后端的公共发射路径，流式入口与库入口共用。[输出头](../bootstrap/backends/c/program.xeno)多一个单元，[已声明序列](../bootstrap/backends/c/types.xeno)从下一个单元开始。[临时编号](../bootstrap/ir/temporaries.xeno)包含完整类型，按函数重启。分支恢复借用状态，不回退已发射的编号。[契约](../bootstrap/frontend/contracts.xeno)的 `modifies` 和 `decreases` 会恢复编号，但 C 路径均不发射其操作数。整个变更没有给前端、IR、验证、宿主适配或其他目标增加状态，也未改变资源预算、C ABI 和平台选择。

独立复查建议覆盖证明子句和后续除数的编号重用。[双包回归](../tests/bootstrap_c_library.rs)先验证流式与库式输出相同，再用 `-O3 -Werror` 编译、运行并检查原因与位置。最初两处常量、两处动态的试验在旧版观测到四处动态选择，预期为两处。扩展后的回归包含三处动态除数、有符号最小值和无符号最大值除以一、无符号最大值对五取余。隔离副本中单独删除函数入口重置会让这三处动态选择全部消失，测试立即失败。

[独立差分](../benchmarks/bootstrap_release_check.py)为每种有符号和无符号的 8、16、32、64 位类型挑选九个边界值，两两组合，覆盖字面量、变量两种除数来源及商、余两类运算。Python 以绝对值整除再恢复符号，用被除数减去商与除数的乘积计算余数。共 2,592 组输入 × 两版 × 两款外部工具，10,368 次进程的退出状态、结果、诊断和字节位置均吻合，含 1,296 次陷阱。也复验了 Lean 的三条[原有算术定理](../proof/WordDivision.lean)。它们没有证明 C 优化器或整个编译与链接流程的正确性。

另在临时生成的 C 上做了单次消融。64 个向量函数在简化除数并禁止内联压入后，Clang 编译 CPU 时间从 1,732 降到 464 ms，对象却从 6,408 增至 31,208 字节。改为禁止内联扩容，GCC 从 438 增至 2,834 ms。七包上同时简化除数和消去 42,089 个局部值、向量借用中转，C 缩至 5,112,835 字节，GCC 编译链接的 CPU 时间仍从 39.0 升至 39.9 秒。再替换 13,450 个整数声明可缩至 4,880,944 字节，仍需处理跨语句赋值、别名、短路和宿主警告。这些改写没有纳入编译器。

## 七包同源重建

[直接驱动构建优化版编译器](../benchmarks/results/bootstrap-release-compiler-8.json)固定 CPU 8。两版都编译 `3a539c6` 的同一份七包快照。C 从 6,170,724 缩至 6,134,920 字节，210 处动态选择剩 48 处。未预热，每组完整命令只测两次。GCC 为 41.397、35.198 秒 → 40.900、31.302 秒，Clang 为 38.857、28.570 秒 → 29.188、29.970 秒。两个样本的中位数分别低 5.7% 和 12.3%。Clang 第二次反而慢了 1.400 秒。单次 C 发射 CPU 从 574.802 升至 579.886 ms。不能据此断言大型项目能稳定提速。

四个优化成品均能再生成同一份直接 ELF，并且运行离线示例输出 42。GCC 产物都是 1,578,208 字节，Clang 都是 1,730,472 字节，但各自前后摘要不同。用 `objcopy` 分离节后，GCC 的 `.text` 有 645 字节不同，包含比较方向和寄存器选择变化，`.rodata` 相同。Clang 的 `.text` 有 1,148 字节不同，包含对常量的地址引用，`.rodata` 中一份 `division by zero` 字符串的位置从 7,544 移到 7,782 字节。移去该字符串后两份只读数据一致。

下表检测这四个成品本身的执行成本。每个成品仍含旧版七包源程序的逻辑。每轮分别构建直接 ELF 和发射 C，逐字节核对全部产物与旧版参考值。两次预热之后每格列出进程毫秒中位数。64 轮试验中 GCC 成品发射 C 的 CPU 耗时中位数从 134.684 升至 139.239 ms，Clang 从 127.735 升至 129.931 ms。16 轮试验的变化方向不一，保留可能的执行成本回退。

| 核与轮数 | GCC 直接 ELF | GCC 发射 C | Clang 直接 ELF | Clang 发射 C |
| --- | ---: | ---: | ---: | ---: |
| [8，16 轮](../benchmarks/results/bootstrap-release-rebuild-8.json) | 118.853 → 119.940 | 166.443 → 158.787 | 111.982 → 101.432 | 149.111 → 157.596 |
| [2，16 轮](../benchmarks/results/bootstrap-release-rebuild-2.json) | 133.546 → 129.897 | 176.645 → 183.056 | 120.058 → 127.936 | 164.615 → 173.597 |
| [0，64 轮](../benchmarks/results/bootstrap-release-rebuild-0.json) | 129.894 → 133.482 | 173.199 → 178.980 | 121.305 → 120.407 | 166.653 → 165.014 |

另用各版本自己的七包源码做固定点核对。直接 ELF 都是 1,605,632 字节，摘要前缀分别为 `b57d4c0dd287`、`bbe0f03bf02a`。在本版上用两款外部工具得到的编译器都能再生成相应直接 ELF 和 C。新版编译自身新版源码的 C 是 6,135,919 字节，摘要前缀 `e6c0f550ac3c`，和上面用新版编译旧版源码的试验分开。

## 用户程序运行时间

[运行测量](../benchmarks/results/bootstrap-release-run-6.json)沿用[商余基准](bootstrap-division.md)，固定 CPU 6，两轮预热、16 轮计时，输入字节 17 和 59 各一次，每格共 32 个样本。表内为包含进程启动和退出的毫秒中位数，不含编译。每格 Xeno 的旧、新程序逐字节相同，七项和三种工具共 21 对。因而这里的测量差异不能归因于生成了更快或更慢的机器码。

| 负载 | 直接 ELF | GCC | Clang | Rust 优化 |
| --- | ---: | ---: | ---: | ---: |
| 1,000 万次模乘 | 36.999 → 36.893 | 34.625 → 34.813 | 36.183 → 36.199 | 31.731 |
| 100 万次最大公约数 | 45.306 → 44.372 | 38.649 → 38.966 | 38.543 → 38.909 | 39.416 |
| 400 万元素向量压入与弹出 | 28.248 → 28.456 | 19.862 → 19.982 | 19.107 → 18.958 | 19.494 |
| 窄正数求商 | 26.692 → 28.529 | 17.309 → 17.315 | 16.576 → 16.314 | 16.631 |
| 宽正数求商 | 33.647 → 37.801 | 26.917 → 27.433 | 27.426 → 27.246 | 27.174 |
| 负数求商 | 30.588 → 33.407 | 27.171 → 26.765 | 27.093 → 26.761 | 26.890 |
| 宽窄混合求商 | 38.632 → 35.999 | 22.341 → 22.363 | 23.810 → 23.401 | 24.077 |

后四项各 1,000 万次。新版两款优化工具耗时为同轮优化 Rust 的 0.929 至 1.141 倍。直接 ELF 的宽正数求商在相同字节下也慢了 12.3%。本轮不改变直接后端，不把跨优化级别的对照视为同级基准，未覆盖到的项目仍需评估。

## 复验

在仓库根目录执行。两版都已用 [Rust 种子重建脚本](../scripts/bootstrap-toolchain.sh)独立复验，连续三代和重链接均得到对应的直接 ELF。选用有空闲容量的核心替换示例中的 CPU 编号。计时脚本只对自举程序禁用项目缓存，临时目录、Rust 构建和种子缓存留在已挂载的 iSCSI 上。

```bash
set -eu
mountpoint -q /home/loki/RemoteWorkspace
base=/home/loki/RemoteWorkspace/.cache/xeno
mkdir -p "$base/tmp"
TMPDIR=$(mktemp -d "$base/tmp/release.XXXXXXXX")
export TMPDIR TMP="$TMPDIR" TEMP="$TMPDIR" PYTHONDONTWRITEBYTECODE=1
export XDG_CACHE_HOME="$TMPDIR/xdg" CARGO_TARGET_DIR="$TMPDIR/cargo"
export XENO_CACHE_DIR="$TMPDIR/cache" CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2
export LEAN_NUM_THREADS=1 RUST_TEST_THREADS=1
mkdir -p "$XDG_CACHE_HOME" "$CARGO_TARGET_DIR" "$XENO_CACHE_DIR"
unset XENO
old="$TMPDIR/before"
new="$TMPDIR/after"
xeno_tool() { env -u XENO_CACHE_DIR "$@"; }
for rev in 3a539c6 fd66bd6
do
  if test "$rev" = 3a539c6; then dir="$old"; else dir="$new"; fi
  mkdir -p "$dir/source"
  git archive "$rev" | tar -x -C "$dir/source"
  (cd "$dir/source"
   scripts/bootstrap-toolchain.sh -o "$dir/xeno"
   xeno_tool "$dir/xeno" bootstrap -o "$dir/project")
  xeno_tool "$dir/xeno" build "$dir/project" --locked --offline --emit c -o "$dir/xeno.c"
  for cc in gcc clang
  do
    xeno_tool "$dir/xeno" build "$dir/project" --locked --offline --release \
      --cc "$(command -v "$cc")" -o "$dir/$cc"
    xeno_tool "$dir/$cc" build "$dir/project" --locked --offline -o "$dir/$cc.elf"
    xeno_tool "$dir/$cc" build "$dir/project" --locked --offline --emit c -o "$dir/$cc.c"
    cmp "$dir/xeno" "$dir/$cc.elf"
    cmp "$dir/xeno.c" "$dir/$cc.c"
  done
done
bench=benchmarks/bootstrap_release.py
taskset -c 2 python3 "$bench" "$old/xeno" "$new/xeno" --cases 2048 >"$TMPDIR/2.json"
taskset -c 4 python3 "$bench" "$old/xeno" "$new/xeno" --cases 512 64 >"$TMPDIR/4.json"
taskset -c 6 python3 "$bench" "$old/xeno" "$new/xeno" --cases offline window v32 \
  --samples 12 >"$TMPDIR/6.json"
taskset -c 8 python3 "$bench" "$old/xeno" "$new/xeno" --cases compiler \
  --warmups 0 --samples 2 >"$TMPDIR/compiler-8.json"
taskset -c 10 python3 "$bench" "$old/clang" "$new/clang" --cases 2048 >"$TMPDIR/repeat-10.json"
taskset -c 6 env -u XENO_CACHE_DIR python3 benchmarks/bootstrap_division.py \
  "$old" "$new" run >"$TMPDIR/run-6.json"
python3 benchmarks/bootstrap_release_check.py "$old/xeno" "$new/xeno"
for cc in gcc clang
do
  CC="$cc" cargo test --locked --offline --test bootstrap_c_library --test packaging \
    --test bootstrap --test bootstrap_cc
  CC="$cc" cargo test --locked --offline --test selfhost -- \
    toolchain::c_backend toolchain::optimized toolchain::release_order
done
```

七包成品的运行对照使用相同旧源码。以下命令在上一个脚本之后执行。每次创建新的输出目录并比较全部 ELF 和 C 字节。

```bash
for cc in gcc clang
do
  xeno_tool "$new/xeno" build "$old/project" --locked --offline --release \
    --cc "$(command -v "$cc")" -o "$TMPDIR/tool-$cc"
done
for core in 8 2 0
do
  taskset -c "$core" python3 - >"$TMPDIR/rebuild-$core.json" <<'PY'
from pathlib import Path
import json, os, sys, tempfile
sys.path.insert(0, 'benchmarks')
import bench
from bootstrap_release import digest, observe, order

p = Path(os.environ['TMPDIR'])
old = p / 'before'
versions = {'old_' + cc: old / cc for cc in ('gcc', 'clang')}
versions.update({'new_' + cc: p / ('tool-' + cc) for cc in ('gcc', 'clang')})
rows = {key: {'sha256': digest(tool)} for key, tool in versions.items()}
affinity = sorted(os.sched_getaffinity(0))
data = dict(load_start=os.getloadavg(), affinity=affinity,
            samples=64 if affinity == [0] else 16, warmups=2, project=digest(old / 'xeno'))
os.environ.pop('XENO_CACHE_DIR', None)
for i in range(-data['warmups'], data['samples']):
    for key in order(list(rows), i):
        with tempfile.TemporaryDirectory() as d:
            for out, extra in [('xeno', []), ('xeno.c', ['--emit', 'c'])]:
                path = Path(d) / out
                cmd = [versions[key], 'build', old / 'project', '--offline', '--locked', *extra, '-o', path]
                observe(rows[key], 'build' if not extra else 'emit', cmd, i >= 0)
                if path.read_bytes() != (old / out).read_bytes():
                    raise ValueError((key, out))
data.update(load_end=os.getloadavg(), results=bench.finish(rows))
print(json.dumps(data, indent=2))
PY
done
```
