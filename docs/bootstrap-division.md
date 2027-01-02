# 自举编译器的整数除法与取余

[上次测量](selfhost-performance.md)中，GCC 优化的 Xeno 最大公约数循环耗时是优化 Rust 的 1.258 倍。本轮以相同输入重新测量旧版、新版和 Rust。三轮合并后，**GCC 耗时减少 22.3%，降至同轮优化 Rust 的 0.974 倍**。直接 ELF 的最大公约数和模乘递推分别减少 18.0% 和 34.7%。直接 ELF 在宽正数和宽窄混合连续求商上分别慢了 1.5% 和 2.1%。这些结果仅覆盖 [V04](requirements.md) 的一组运行负载。

## 用户程序

基线为 `5169203`。首轮用 `39b880c`，后两轮用 `cc2fcf3`，两版仅相差一行汇编器状态说明。三轮生成的所有 Xeno 用户程序按后端、版本和输入源码核对过 SHA-256，逐一相同。自举工具自身含源码位置，所以工具摘要不同。

在 Linux x86-64、Core i5-14490F、powersave 上使用 rustc 1.99.1、GCC 15.2、Clang 21.1。工具、缓存和临时文件都在 iSCSI。首轮固定逻辑 CPU 6，后两轮 CPU 4，未锁频或清空系统页缓存。测试机持续有其他工作，首轮开始和结束的一分钟负载为 35.9 和 25.9，后两轮分别为 27.8 和 25.2、20.5 和 21.8。[首轮](../benchmarks/results/bootstrap-division-run-first.json)、[第二轮](../benchmarks/results/bootstrap-division-run-repeat.json)和[第三轮](../benchmarks/results/bootstrap-division-run-third.json)保留每个样本的进程耗时和 CPU 时间。

[基准](../benchmarks/bootstrap_division.py)沿用[自举构建和校验](../benchmarks/selfhost_bench.py)与[独立答案](../benchmarks/bench.py)。每组先构建并验答，另预热 2 轮，测量 16 轮。每轮的输入依次是字节 17 和 59，8 种产物的执行顺序逐轮轮转再反向。每次都检查退出状态、完整标准输出和空标准错误。下表将三轮测量的 96 个样本合并取毫秒中位数，包含启动与退出，不含编译。每个 Xeno 单元格为旧版 → 新版。

| 工作量 | 直接 ELF | GCC 优化 | Clang 优化 | Rust 开发 | Rust 优化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1,000 万次模乘递推 | 58.743 → 38.372 | 35.165 → 35.054 | 36.356 → 36.390 | 61.789 | 31.922 |
| 100 万组最大公约数 | 62.828 → 51.505 | 51.173 → 39.761 | 39.385 → 39.709 | 64.161 | 40.830 |
| 400 万元素向量压入和弹出 | 40.921 → 41.288 | 20.200 → 20.281 | 20.200 → 20.359 | 51.921 | 20.583 |
| 窄正数求商 | 49.669 → 50.111 | 27.519 → 17.693 | 17.169 → 17.013 | 41.810 | 17.314 |
| 宽正数求商 | 54.888 → 55.719 | 28.008 → 27.829 | 27.736 → 27.845 | 47.302 | 27.986 |
| 负数求商 | 53.745 → 53.587 | 27.449 → 27.860 | 27.550 → 27.495 | 43.583 | 27.692 |
| 宽窄混合求商 | 54.353 → 55.468 | 27.193 → 23.267 | 23.077 → 23.545 | 46.839 | 24.306 |

后四项各 1,000 万次 `i64` 除法。令 `k = i & 65535`，除数是 `(k & 255) + 输入 + 1`。被除数依次为 `4294901760 + k`、`4398046511104 + k`、`-4294901760 - k`、`(k * k * 197) & 8589934591`。混合组每 65,536 次有 34,584 次落在窄范围。Python 按周期统计每个余类的贡献，以绝对值整除再恢复符号。最大公约数循环则依赖上一次的余数，和连续独立求商的成本不同。

| 新版与同轮 Rust 的耗时比 | ELF ÷ 开发 | GCC ÷ 优化 | Clang ÷ 优化 | ELF ÷ 优化，跨级参考 |
| --- | ---: | ---: | ---: | ---: |
| 模乘递推 | 0.621 | 1.098 | 1.140 | 1.202 |
| 最大公约数 | 0.803 | 0.974 | 0.973 | 1.261 |
| 向量 | 0.795 | 0.985 | 0.989 | 2.006 |
| 窄正数 | 1.199 | 1.022 | 0.983 | 2.894 |
| 宽正数 | 1.178 | 0.994 | 0.995 | 1.991 |
| 负数 | 1.230 | 1.006 | 0.993 | 1.935 |
| 宽窄混合 | 1.184 | 0.957 | 0.969 | 2.282 |

直接 ELF 与 Rust 开发模式对照，优化构建与 `opt-level=3` 的 Rust 对照。Rust 全程开启溢出检查。Xeno 通过 `--release` 生成 C11、使用 `-O3` 编译并链接。表中三种同级对照的合并值均低于 1.25 倍参考线。直接 ELF 与优化 Rust 仍有明显差距。GCC 与 Clang 的递推、向量、宽正数和负数程序在改动前后分别逐字节相同，这些格子的时间差也反映系统噪声。

## 代价与对照

直接 ELF 的宽正数求商三轮分别慢了 20.0%、3.4% 和 1.5%，进程 CPU 时间分别增加 15.8%、4.2% 和 4.3%。始终走宽操作的输入仍然要付出判宽成本。第三轮窄正数求商和向量的直接 ELF 分别慢了 10.8% 和 11.0%。Clang 的混合求商三轮合计慢了 2.0%。这些回退与下表中的开发构建成本都保留在评估内。

为分开常量和动态选择的成本，另从 `cc2fcf3` 生成[对照版本](../benchmarks/results/bootstrap-division-run-control.json)。它保留正字面量、紧凑立即数和全部 C11 改进，仅删去普通 x86-64 的动态判宽。逻辑 CPU 4、每格 32 个样本，计量方法同上。

| 工作量 | 只优化常量 | 另开动态判宽 | 同轮 Rust 开发 |
| --- | ---: | ---: | ---: |
| 模乘递推 | 39.989 | 39.454 | 63.926 |
| 最大公约数 | 60.198 | 51.399 | 64.606 |
| 向量 | 41.109 | 36.142 | 48.975 |
| 窄正数 | 54.881 | 53.460 | 47.874 |
| 宽正数 | 56.958 | 56.449 | 51.835 |
| 负数 | 41.421 | 42.958 | 34.753 |
| 宽窄混合 | 49.034 | 48.971 | 38.862 |

动态商余每处增加 25 字节。这次开启后最大公约数减少 14.6%，负数求商增加 3.7%，宽正数没有重现前三轮的退化。混合组与同轮 Rust 开发的比值为 1.260，超过参考线。两次向量的 ELF 字节完全相同，中位数却相差 12.1%，说明不能把所有波动归因于分支。两组模乘和各组 C 构建的对应文件也逐字节相同。保留动态选择的主要依据是依赖上一轮结果的最大公约数循环在不同对照中都稳定改善。

为检查布局是否能消除宽操作回退，还从首轮代码单独生成了三份试验工具。在 CPU 6 交错运行 10 轮，两个输入合计 20 个样本，表中为进程 CPU 毫秒中位数。交换分支、压缩第一条跳转或压缩两条跳转各有得失，均未采用。保留已有的跳转回填机制，避免硬编码块长度。

| 动态除法布局 | 最大公约数 | 窄正数 | 宽正数 | 负数 | 混合 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 旧版 | 60.453 | 48.278 | 49.209 | 49.872 | 61.313 |
| 本次保留 | 48.176 | 49.453 | 48.620 | 51.395 | 60.302 |
| 宽路径直落 | 48.254 | 47.143 | 53.454 | 48.792 | 63.198 |
| 条件短跳 | 48.196 | 50.292 | 52.142 | 46.897 | 62.110 |
| 两条短跳 | 49.094 | 49.846 | 50.700 | 50.987 | 61.854 |

## 编译器自编译

七包工具从锁定的本版源码完整重建，含链接。直接重建逐字节匹配输入工具，保留对象单独重链也相同。旧版 ELF 为 1,683,456 字节，新版 1,617,920 字节，减少 65,536 字节。生成的整套 C11 源码从 5,826,758 增至 5,853,654 字节，增加 0.46%。从 Rust 种子启动的三代、GCC 与 Clang 编译的自举工具均重建出相同的直接 ELF 和 C11。最终摘要前缀分别为 `2cca185ef211`、`fbeb85147620`。

下表分别列出完整重建进程的经过时间和累计 CPU 时间，单位毫秒。直接构建三轮各预热 2 次、测量 12 次。最后两行在 CPU 6 交错测量旧、新、新、旧，各 2 次，未另预热。优化重建还检查每份工具能否重新生成本版直接 ELF，该检查不计时。

| 版本与编译模式 | 经过时间，旧 → 新 | CPU 时间，旧 → 新 | 工具字节，旧 → 新 |
| --- | ---: | ---: | ---: |
| [开发首轮](../benchmarks/results/bootstrap-division-build-first.json) | 1,008.845 → 1,028.443 | 983.661 → 994.578 | 1,683,456 → 1,617,920 |
| [开发第二轮](../benchmarks/results/bootstrap-division-build-repeat.json) | 1,204.969 → 1,340.392 | 1,110.971 → 1,115.067 | 1,683,456 → 1,617,920 |
| [开发第三轮](../benchmarks/results/bootstrap-division-build-third.json) | 991.059 → 978.922 | 948.767 → 960.141 | 1,683,456 → 1,617,920 |
| [GCC 优化](../benchmarks/results/bootstrap-division-build-gcc.json) | 35,447.253 → 39,120.553 | 34,322.537 → 36,137.488 | 1,489,544 → 1,489,376 |
| [Clang 优化](../benchmarks/results/bootstrap-division-build-clang.json) | 34,947.238 → 35,109.980 | 34,559.105 → 34,836.918 | 1,642,672 → 1,646,768 |

开发第二轮的经过时间增加 11.2%，CPU 时间增加 0.4%。第三轮经过时间降低 1.2%，CPU 时间增加 1.2%。GCC 版经过时间增加 10.4%，新版两次分别用时 36.028 和 42.214 秒，样本太少，不能推断长期幅度。[只关闭动态判宽再打开](../benchmarks/results/bootstrap-division-build-control.json)时，两个自举工具都是 1,617,920 字节，重建经过时间从 1,008.231 变为 978.647 毫秒，CPU 时间从 995.505 变为 958.493 毫秒。V03 的完整编译速度仍需单独跟踪。

## 选择规则和证据

- [普通 x86-64 后端](../bootstrap/backends/x86_64/division.xeno)保留[定宽整数语义](adr/0002-integer-semantics.md)。动态除数先检查零。仅当两个 64 位操作数的按位或右移 32 位后为零，才用 `div ecx`。此时两数非负，除数截短后仍非零，商能装入 32 位。宽路径继续拒绝最小负数与负一的商和余数。其他位宽的检查不变。
- [C11 发射器](../bootstrap/backends/c/operators.xeno)先生成零和溢出检查。两个已求值的临时量经 `uint64_t` 转换后做相同判宽。使用 GCC 和 Clang 的 `__builtin_constant_p` 把常量除数留给宿主优化器。未加此条件的试验在 `x % 2147483647` 上多出一次条件跳转。最终版 GCC 生成的四个动态导出函数均含窄除法，常量版本无额外跳转。
- [直接 ELF 的立即数](../bootstrap/backends/x86_64/operators.xeno)位于 0 到 4,294,967,295 时用 `mov eax, imm32` 零扩展，超过范围或为负数时保留 `movabs`。仅对确认为正的 `i64` 右操作数使用常量除法。先照常求左操作数，即使除以 1 或模 1 也保留副作用。
- [链接后的 C 客户端](../tests/bootstrap_object/division.rs)核对 526 个动态商余，以及 188 组正字面量、每组 16 个被除数的 6,016 个商余。排除 C 自身未定义的算术组合，另由[双后端对照](../tests/bootstrap/division.rs)跟解释器逐一核对动态零、最小值与负一、32 位分界两侧、求值次数和陷阱字节位置。对照对象扣除运行时后，四个动态函数新增四处窄除法，376 个正字面量函数不再生成除法指令。自举 C11 的同一动态客户端在 GCC 与 Clang 的 `-O0` 和 `-O3` 下均通过 UBSan 检查。

### 独立的 Lean 定理

[WordDivision.lean](../proof/WordDivision.lean) 只依赖 `propext`、`Classical.choice`、`Quot.sound` 三种标准公理的子集。

1. `narrow` 对任意两个满足非零和判宽条件的 64 位位向量证明窄商、窄余数零扩展后同时等于原无符号和有符号结果。定理也证明窄除数非零、宽有符号除数为正以及商能装下。
2. 除数 `d ≥ 2` 时取 `s = floor(log₂(d − 1))`、`p = 2^(64+s)`。自举编译器没有 128 位整数。`bits` 证明从余数 `2^s < d` 开始逐位翻倍，64 次后商为 `floor(p/d)`。每步余数小于 `d`，第 n 步的商小于 `2^n`。比较 `r ≥ d − r` 再决定是否减去差值，避免先计算可能溢出的 `2r`。
3. 取 `m = floor(p/d) + 1`。由 `d ≤ 2^(s+1)` 和 `−2^63 ≤ x < 2^63` 得 `−p ≤ x*d < p`。`reciprocal` 在这两个界下证明 `floor(x*m/p) + [x < 0]` 等于向零截断的商 `q`，且 `x − q*d` 等于有符号余数。这也覆盖负数恰好整除和最小负数。

[种子中的推导](fast-integers.md)说明了如何用有符号宽乘实现该公式。乘数的高位为 1，`imul` 实际乘以 `m − 2^64`，高半部加回被除数后再算术右移。以上定理验证算术规则，尚未对开发后端的寄存器、指令字节、跳转、ABI 或链接逐字节精化证明。受证机器码后端和证书范围均未改变。

### 架构复查

按 `improve-codebase-architecture` 复查时，发现不同函数会重复使用临时编号。仅凭编号会把前一个函数的常量错认成本函数的动态除数。删除发射位置检查后，`prior` 和 `quot` 的 C 调用用例确实失败，恢复双重匹配后通过。常量记录与选择集中在普通 x86-64 除法模块。[保留槽 6 到 8](../bootstrap/backends/x86_64/assembler.xeno)保存编号、末位置和值，函数签名偏移从 16 或更大开始。C 路径在本地 `divide` 中处理宿主优化器和异常。公共前端、IR、运行时、目标选择和其他后端均无需调整。

## 复验

在仓库根目录运行，令 `TMPDIR`、`CARGO_TARGET_DIR` 和 `XENO_CACHE_DIR` 位于已挂载的 iSCSI 上。下例对照 `5169203` 和 `cc2fcf3`。首轮把后者替换为 `39b880c`、CPU 4 换为 CPU 6。归档时只压缩 JSON 数组内的空白，保留原始数值。

```bash
set -eu
mountpoint -q /home/loki/RemoteWorkspace
root=/home/loki/RemoteWorkspace/.cache/xeno
mkdir -p "$root/tmp"
TMPDIR=$(mktemp -d "$root/tmp/division.XXXXXXXX")
export TMPDIR
export TMP="$TMPDIR" TEMP="$TMPDIR" CARGO_TARGET_DIR="$TMPDIR/cargo"
export XENO_CACHE_DIR="$TMPDIR/cache" PYTHONDONTWRITEBYTECODE=1 LEAN_NUM_THREADS=1
unset XENO
for rev in 5169203 cc2fcf3
do
  dir="$TMPDIR/$rev"
  mkdir -p "$dir/source"
  git archive "$rev" | tar -x -C "$dir/source"
  (cd "$dir/source"
   scripts/bootstrap-toolchain.sh -o "$dir/xeno"
   "$dir/xeno" bootstrap -o "$dir/project")
done
old="$TMPDIR/5169203"
new="$TMPDIR/cc2fcf3"
bench=benchmarks/bootstrap_division.py
taskset -c 4 python3 "$bench" "$old" "$new" run >"$TMPDIR/run.json"
taskset -c 4 python3 "$bench" "$old" "$new" rebuild --samples 12 >"$TMPDIR/build.json"
for cc in gcc clang
do
  CC="$cc" "$new/source/scripts/bootstrap-toolchain-c.sh" "$new/xeno"
  taskset -c 6 python3 "$bench" "$old" "$new" rebuild --release-cc "$cc" \
    --samples 2 --warmups 0 >"$TMPDIR/build-$cc.json"
done
lean -DwarningAsError=true proof/WordDivision.lean
cargo test --locked --test bootstrap --test bootstrap_object
```

消融只在独立临时副本中进行。对照工具的 SHA-256 前缀为 `606d9e649442`，重建结果与自身一致。

```bash
control="$TMPDIR/literal"
mkdir -p "$control/source"
git archive cc2fcf3 | tar -x -C "$control/source"
(cd "$control/source"
 sed -i '/^    let mut done = 0;$/,/^    }$/d; /^    if done != 0/d' \
   bootstrap/backends/x86_64/division.xeno
 scripts/bootstrap-toolchain.sh -o "$control/xeno"
 "$control/xeno" bootstrap -o "$control/project")
taskset -c 4 python3 "$bench" "$control" "$new" run >"$TMPDIR/control-run.json"
taskset -c 4 python3 "$bench" "$control" "$new" rebuild --samples 12 >"$TMPDIR/control-build.json"
```

直接检查 GCC 的动态窄除法和字面量分支，以及普通 ELF 立即数的 32 位分界，可对同一探针分别生成 C11 与对象。

```bash
probe=$(mktemp -d "$TMPDIR/probe.XXXXXXXX")
cat >"$probe/probe.xeno" <<'EOF'
pub extern "C" fn quot(a:i64,b:i64)->i64 {return a/b;}
pub extern "C" fn rest(a:i64,b:i64)->i64 {return a%b;}
pub extern "C" fn uquot(a:u64,b:u64)->u64 {return a/b;}
pub extern "C" fn urest(a:u64,b:u64)->u64 {return a%b;}
pub extern "C" fn fixed(a:i64)->i64 {return a%2147483647;}
pub extern "C" fn small_mod(a:i64)->i64 {return a%4294967295;}
pub extern "C" fn wider(a:i64)->i64 {return a%4294967297;}
fn main(){return;}
EOF
"$new/xeno" build "$probe/probe.xeno" --emit c -o "$probe/probe.c"
"$new/xeno" build "$probe/probe.xeno" --emit obj -o "$probe/native.o"
gcc -std=c11 -O3 -c "$probe/probe.c" -o "$probe/gcc.o"
objdump -d -M att --no-show-raw-insn "$probe/gcc.o" "$probe/native.o" |
  grep -E '[[:space:]]i?div[[:space:]]|mov(abs)?[[:space:]]+\$0x(ffffffff|100000001),%[er]ax'
objdump --disassemble=fixed -M att --no-show-raw-insn "$probe/gcc.o"
```
