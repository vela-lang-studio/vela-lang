# Rust 种子与自举工具的日用差异

Linux x86-64 上，直接生成的 Xeno 工具及 GCC、Clang 优化版都能单独验证三份标准库源码。在运行纯库项目时，解释器和 JIT 都会说明缺少应用入口并指出选中的库文件。下面的差异会影响脚本迁移，尤其是锁、缓存、显式输出和失败时的两个输出流。

## 复现

已有种子与自举工具时，只需运行最后两行。第一行对照命令行为，第二行对照日用项目的九种产物。只传一款自举工具也可以。验收需要 Python 3、Z3、Node，首次组装和优化还需要仓库的[构建环境](bootstrap-toolchain.md)。

~~~sh
set -eu
mountpoint -q /home/loki/RemoteWorkspace || exit 1
base="$HOME/RemoteWorkspace/.cache/xeno/tmp"
mkdir -p "$base"
d=$(mktemp -d "$base/parity.XXXXXXXX")
export TMPDIR="$d" TEMP="$d" TMP="$d" XDG_CACHE_HOME="$d/xdg"
export CARGO_TARGET_DIR="$d/target" XENO_CACHE_DIR="$d/cache"
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 LEAN_NUM_THREADS=1 PYTHONDONTWRITEBYTECODE=1
mkdir -m 700 "$XDG_CACHE_HOME" "$XENO_CACHE_DIR"
cargo build --offline --locked --bin xeno
seed="$CARGO_TARGET_DIR/debug/xeno"
XENO="$seed" scripts/bootstrap-toolchain.sh -o "$d/xeno"
"$d/xeno" bootstrap -o "$d/project"
for cc in gcc clang; do
    "$d/xeno" build "$d/project" --locked --offline --release --cc "$(command -v "$cc")" -o "$d/$cc"
    "$d/$cc" build "$d/project" --locked --offline -o "$d/rebuilt-$cc"
    cmp "$d/xeno" "$d/rebuilt-$cc"
done
python3 -B scripts/bootstrap-parity.py --seed "$seed" "$d/xeno" "$d/gcc" "$d/clang"
python3 -B scripts/bootstrap-daily.py --seed "$seed" "$d/xeno" "$d/gcc" "$d/clang"
~~~

[对照脚本](../scripts/bootstrap-parity.py)为每个工具单独建立临时工作区，复制离线项目，隔离缓存和构建输出。进程只继承 PATH 以查找 Node 和 Z3，并显式指定临时路径和缓存。脚本拒绝重复的编译器映像，任何预期行为变化都会使验收失败。成功后 JSON 按工具的 SHA-256 列出版本和独立重放数量。[日用项目脚本](../scripts/bootstrap-daily.py)另以空搜索路径覆盖升级、测试、重链和交付。

在 `07e4b65` 上使用 Node 24.20.0、Z3 5.5.0 复验。四款工具都报告 `xeno 0.1.0`。本次工具 SHA-256 前 12 位依次为种子 `90e13329862d`、直接 ELF `3d69ba8e61ca`、GCC 15.2 优化版 `3fbb45b830fc`、Clang 21.1.8 优化版 `306af296df9c`。种子的调试信息包含构建路径，换用其他工作目录可能改变摘要。

## 已修复的入口问题

在 `32b14a4` 上，种子能验证普通函数，自举工具会在调用 Z3 前报 `missing main`。`5031656` 让验证目标复用前端的检查模式，单文件无需声明进程入口或导出 C 函数。下表直接验证原文件，没有拼接测试入口。

| 输入 | 总正确性查询 | 要求 sat | 要求 unsat |
| --- | ---: | ---: | ---: |
| [math.xeno](../std/math.xeno) | 24 | 4 | 20 |
| [mem.xeno](../std/mem.xeno) | 24 | 2 | 22 |
| [bytes.xeno](../std/bytes.xeno) | 1,338 | 24 | 1,314 |
| 私有函数 `next` | 5 | 1 | 4 |

四款工具各自完成 1,391 项查询。脚本分别用 `verify --total --emit-smt` 生成文件，要求每个查询都有预期结果，再逐项比较独立 Z3 重放的返回值。前置条件一致性需要 `sat`，排除反例需要 `unsat`。四个标准库使用样例 `alignment`、`byte_order`、`packed_frame` 和 `write_range` 都输出 42。这里核验的是源码级契约和这些调用样例，机器码证明仍需独立证据。

[验证负例](../tests/bootstrap_verify/buffer.rs)覆盖无入口文件中未调用函数的假契约、非法主函数参数、未声明变量、宿主输出、C 导入、矛盾前置条件和零义务。失败的验证不发布 SMT 文件。无入口函数能通过验证，`run` 和生成应用的 `build --verified`、`build --total` 仍会失败，且没有生成物。项目应用仍须有 `main`，项目库仍禁止定义 `main`。

`95b1818` 将纯库项目的运行提示统一放在项目快照读取后、引擎选择前。执行 `run lib --locked` 及追加 `--jit` 都返回 1，指出 `lib/src/lib.xeno` 并说明需要带主函数的应用。旧解释器错误会要求导出 C 函数。[回归测试](../tests/selfhost/toolchain.rs)还覆盖不受支持的锁版本优先报错、双入口选应用、显式传入同名独立单文件时正常运行。

## 迁移脚本时优先处理的差异

| 优先级与场景 | Rust 种子 | 自举工具 | 建议 |
| --- | --- | --- | --- |
| 高，失败输出 | `check/build/verify/run` 遇到未声明变量都在 stderr 标出路径、行列及源码 | 四条命令及 `build --total`、`run --jit`、`build --emit wasm`、`build --emit c`、`build --release` 在 stdout 保留 `#error byte 22 unknown local`，另在 stderr 报 `bad.xeno:1:23`。无宿主和受证对象的 [C 导出用例](bootstrap-c-diagnostics.md)报告 `export.xeno:2:10`。暂无源码摘录 | 先检查退出码，分流保存两路输出。[定位范围](bootstrap-diagnostics.md)区分前端错误、运行时陷阱和验证反例 |
| 高，程序已经输出后失败 | 解释器和 JIT 都在 stdout 留下 `hello`，断言诊断走 stderr | 两种引擎都在 `hello` 后继续写 stdout 错误协议，同时在 stderr 指出断言位置 | 失败时丢弃本次结果，避免把错误当成程序数据。更改旧协议需要专门的兼容方案 |
| 高，已有显式目标 | 对样例重复 `build good.xeno -o answer` 会替换已有文件 | 第二次拒绝，旧 inode 与内容都保留 | 显式输出选新路径。日常重复构建可用默认输出 |
| 高，锁已失效 | 将根版本从 0.1.0 改到 0.2.0 后，默认 `check app` 刷新锁 | 默认检查报告 `version differs from lock`，原锁不变 | 两者都在 `build --locked` 时先拒绝旧锁，即使有缓存。明确运行 `update app --offline` 后再锁定 |
| 中，持久缓存 | 只设 `XDG_CACHE_HOME` 时第二次构建命中。显式缓存有包级 `.part` | 只设 XDG 时两次都构建，显式缓存有 `xeno-*.build` | 两者都能使用独立的 `XENO_CACHE_DIR`。缓存格式不互通 |
| 中，无验证义务 | 单独结构体的 `verify --total` 成功并报告 0 项 | 以 `missing SMT obligations` 失败 | 仅需类型检查时使用 `check`，零项不得作为证明覆盖率 |
| 低，Wasm 参数 | 接受 `--target wasm` 作为 `--emit wasm` 的别名 | 前者被拒绝，未创建输出文件 | 共同使用 `--emit wasm`，本轮保持既有平台范围 |

## 自举工具独有的命令行为

- 无参数时，种子打印帮助。自举工具从 stdin 编译源码并把 ELF 写入 stdout，需要帮助时用 `--help`。
- 在相同的三个包上，`build app --locked --offline --session` 连收两次构建请求，报告 `reused=0` 和 `reused=3`。种子拒绝 `--session`。会话内复用与上表的持久缓存独立。
- 自举工具支持 `--node PATH` 和 `--solver PATH`，种子拒绝这两个选项。两者都可从 PATH 运行 JIT 和验证，都拒绝向 JIT 传递程序参数。
- `pack`、`bootstrap`、`bootstrap --rebuild` 和 [`bootstrap --replay-core`](bootstrap-replay-core.md) 属于自举工具的组装与重建流程，另见[独立重建](bootstrap-rebuild.md)。这组命令由组装和重建专项覆盖。

## 架构复查

[验证入口](../bootstrap/verification/buffer.xeno)继续由同一个前端遍历所有正文，项目应用和库规则统一留在 [checked_entry](../bootstrap/frontend/functions.xeno)。验证器没有模拟入口，没有引入第二套语义检查。检查模式下仍由[证明程序](../bootstrap/verification/program.xeno)拒绝外部导入。解释与 JIT 的[运行入口](../bootstrap/cli/toolchain/entry.xeno)读取现有项目快照的入口路径，避免重复打开文件，保留锁失败优先级。独立复查重放了项目应用、纯库、非法入口和验证后拒绝生成可执行文件的情况。

验收按可观察行为覆盖差异，工具之间不共享缓存，也不复用验证回复。三款自举工具重复构建得到逐字节相同的直接 ELF，[日用验收](bootstrap-readiness.md)的九种产物相同。这些结果只说明所列样例在当前宿主环境的行为，仍需分别评估其他源码、宿主依赖、编译性能和机器码证明范围。

## 合流复验

在 `6d9cbba` 上重新检查四款工具。种子、直接 ELF、GCC 和 Clang 版的摘要前 12 位依次为 `90e13329862d`、`e33a3eb0636f`、`fa92e86046b1`、`714f05040ed5`。每个工具分别重放三份标准库的 1,386 条查询，以及无入口私有函数的 5 条查询。结果 JSON 的 SHA-256 为 `521b161f8ce7ddb068897b646ab72f467267bbb357fb69fd047829ddd484a8c6`。

直接将包含合法 `main` 的单文件命名为 `src/lib.xeno`、`mysrc/lib.xeno` 或 `lib.xeno`，三次执行都得到 42。只有项目选出的库入口触发纯库提示。
