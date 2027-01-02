# Xeno 自举工具能承担哪些日常工作

实测基点为 `fff0702`，平台为 Linux x86-64。七包工具已经能在没有 Rust 和系统开发工具搜索路径的情况下重建自身，并独立完成一个离线项目从建包、升级、验证到交付的流程。完整替代种子仍有缺口，最直接的复现是解释运行编译器自己的 `--help`。全工具的形式化证明也仍未完成。本文保留该基点的行为，后续变更另标提交号。

在 `db537a1` 上重跑，三款工具的[嵌套编译](bootstrap-compact-vm.md)和帮助输出都已通过。相同输入得到相同的九种交付产物。`--version` 和[链接后函数复验](bootstrap-linked-function.md)也已合入。完整编译器仍有宿主操作、资源预算和受证语义等限制。

在 `0a72f5e` 上，已有工具可用 [`bootstrap --rebuild`](bootstrap-rebuild.md) 直接从检出的模块重建三代，逐项检查项目、目标文件和映像。四种启动入口均通过另一次默认构建和独立执行。这项复验只需 Xeno 与本机操作系统。

[命令差异及标准库验证](bootstrap-parity.md)另外对照了锁刷新、缓存、显式输出及不同种类的项目入口。自举验证器已能检查不含 `main` 的单文件。纯库项目由解释器和 JIT 统一报告入口错误。

## 安装后的验收

在仓库根目录执行。已有三份安装文件时可以直接运行最后一行。首次生成工具的依赖见[统一工具链](bootstrap-toolchain.md)。本次构建、临时目录和缓存均放在 iSCSI。

```sh
set -eu
mountpoint -q /home/loki/RemoteWorkspace
d=$(mktemp -d /home/loki/RemoteWorkspace/.cache/xeno/tmp/daily.XXXXXXXX)
export TMPDIR="$d" TEMP="$d" TMP="$d" XDG_CACHE_HOME="$d/xdg"
export CARGO_TARGET_DIR="$d/target" XENO_CACHE_DIR="$d/cache"
mkdir -m 700 "$XDG_CACHE_HOME" "$XENO_CACHE_DIR"
scripts/bootstrap-toolchain.sh -o "$d/xeno"
"$d/xeno" bootstrap -o "$d/project"
for cc in gcc clang; do
    "$d/xeno" build "$d/project" --locked --offline --release --cc "$(command -v "$cc")" -o "$d/$cc"
done
python3 -B scripts/bootstrap-daily.py "$d/xeno" "$d/gcc" "$d/clang"
```

[验收脚本](../scripts/bootstrap-daily.py)把每份编译器复制到独立临时目录后切换工作目录。子进程只得到 `PATH=/nonexistent` 和专用缓存、临时路径。普通开发构建用 Xeno 原生后端和链接器。验证显式调用 Z3，JIT 显式调用 Node，独立 Wasm 另用仓库的 [Node 执行器](../scripts/wasm.cjs)。Python 负责驱动和比较。此隔离检查工具依赖，不提供安全沙箱。

追加 `--seed /绝对路径/xeno` 可用 Rust 种子只读对照同一份锁、依赖树、清单检查与升级前后的解释运行。三个自举工具分别重新构建七包时都生成表中第一行的 ELF。工具体积与 SHA-256 前 12 位如下。

| 工具 | 字节 | 摘要 |
| --- | ---: | --- |
| 直接 ELF | 1,699,840 | `9c6686ac40b1` |
| GCC 15.2 优化版 | 1,514,784 | `ba568f6a23a4` |
| Clang 21.1.8 优化版 | 1,671,960 | `adf11e0f9481` |

Node 24.20.0、Z3 5.5.0 下，带种子与不带种子的两轮 JSON 逐字节相同，SHA-256 为 `ef5744ce810eb1f3bdeb9518580b4637bd5a97dcb86d2eefcb668f9dbabc9173`。脚本要求每份输入工具的内容不同，逐项核对九份产物的完整摘要。旧版 `1a3abcb` 会在要求报告显式缓存命中的步骤失败。

| 同一项目中的操作 | 实测结果 |
| --- | --- |
| `bill` 通过相对路径依赖 `scale → unit`，另选 `fees@^1` | 锁定 `fees 1.0.0`，`17 + 17 + 8` 得 42。目录和清单入口均可用 |
| 解释运行、JIT、独立 Wasm、带 `--total` 的原生构建与三种测试 | 均返回 42。保留目标后重新链接得到相同应用 |
| 加入 `fees 1.1.0` 后锁定重建，再 `update --offline` | 首次命中缓存，锁不动且仍得 42。更新后依赖树选中 1.1.0，得到 45 |
| 篡改已选包，把 11 改为 10 | 校验和不匹配，锁与应用的文件身份、时间戳和字节均保持不变 |
| 先构建错误契约 `ensures result == 42;`，再对同一快照强制验证 | `--total` 拒绝并给出后置条件反例，保留上次发布。恢复 `>= 42` 后可导出 SMT 查询 |
| 添加 `pub extern "C" fn invoice()`，输出头文件、目标、静态库和共享库 | Xeno 写的 C ABI 客户端经三种链接输入均得到 45 |

九份产物依次覆盖更新后的锁、初版 Wasm、应用目标、重链应用、更新后的 SMT、头文件、库目标、静态库和共享库。脚本之外另做双向 C 调用。用 GCC 编译包含 `bill.h` 的 `int main(void) { return invoice() == 45 ? 0 : 1; }`，分别链接 `bill-lib.o`、`libbill.a` 和 `libbill.so`，均退出 0。反向用 GCC 编译 `int64_t invoice(void) { return 45; }`，由 `-fPIC -c` 目标、`ar rcs` 归档和 `-shared -nostdlib` 共享库分别供 `xeno build client.xeno --allow-ffi --link FILE` 使用，均输出 45。这里覆盖零参数标量签名。应用另用 `--release --cc` 指定两款宿主 C 编译器也都得到 45。

## 把七包编译器自身当用户项目

在上面的 `d` 目录重现。下面各命令单独运行，表内列出基点的预期失败。

```sh
X="$d/xeno"
P="$d/project"
"$X" check "$P" --locked --offline
"$X" run "$P" --locked --offline -- --help
"$X" test "$P" --locked --offline
"$X" build "$P" --emit wasm -o "$d/compiler.wasm"
"$X" run "$P" --jit --node "$(command -v node)"
"$X" verify "$P" --total --solver "$(command -v z3)" --emit-smt "$d/compiler.smt2"
"$X" build "$P" --emit certified-obj -o "$d/compiler.o"
```

| 项目入口 | 基点结果与定位 |
| --- | --- |
| `check`、直接编译和重建 | 成功。用明确的 `-o` 时需要新路径，再次写入同名路径会失败。种子可复用已有输出。常规重复构建可用[默认输出](bootstrap-output.md) |
| `run … -- --help` | 种子可解释执行并打印帮助。自举在字节 1517613 报 `interpreter program limit exceeded`，对应 `src/main.xeno` 第 11465 行。[解释器程序](../bootstrap/backends/interpreter/program.xeno)限制为 1,048,576 个 `i64` 单元 |
| `test` | 包内没有 `tests/*.xeno`。副本加入 `tests/smoke.xeno`，内容为 `fn main() -> i64 { return 42; }`，普通和原生测试都通过。测试排除应用入口，未执行完整编译器 |
| Wasm、JIT 及上述副本的 JIT 测试 | 在字节 659178 拒绝宿主操作，对应 [`env::count()`](../bootstrap/backends/interpreter/host.xeno)。不能从小项目的 Wasm 支持推断可托管完整 CLI |
| `verify` 与 `verify --total` | 均在字节 187 拒绝 [`error_prefix` 的 `io::print`](../bootstrap/frontend/lexer.xeno)。未输出 SMT。字节位置属于该版本按锁顺序组合后的源 |
| `--emit certified-obj` | 明确要求单个源文件，未输出七包的受证目标 |

另在同一工具上以 Lean 4.19.0 跑通[加一示例](../proof/examples/successor.xeno)。`build --emit certified-obj --proof proof/examples/successor.lean` 检查手写 `Certified`。对该目标再执行 `verify --object`，自动路线检查三个标量义务和一个 Lean 定理。通过目标及其共享库调用 `successor(41)` 均得 42。执行通过不能证明最终链接。`--linked` 在此基点仍报不支持，另一个分支的工作不计入这次验收。适用边界见[受证对象](bootstrap-certificates.md)。

## 兼容性与下一步

- `--help` 都可用。无参数时种子显示帮助，自举保留标准输入编译协议，空输入报错，输入 `fn main()->i64{return 42;}` 输出 ELF。基点三工具均不识别 `-V` 和 `--version`，后续 `4176110` 已加入支持。
- 常规 `[package]` 表通过。顶层点键 `package.name`、`package.version` 或顶层内联 `package = { … }` 可由种子读取，早期自举工具拒绝。`6ac0eb1` 加入了[点键和内联表](bootstrap-project.md#点键和内联表)支持。`b4bdd04` 起，[转义键、转义值与多行字符串](bootstrap-strings.md)可由种子和自举工具交叉建锁、编辑并重建七包项目。种子也不接受本次自举 `test --jit --node` 和 `verify --solver` 的路径参数。
- 两边都拒绝省略 `return`、省略分号、向量移动后复用、常量零取余与越界窄化。自举输出 `#error byte` 并在标准错误报告断言，种子报告文件、行列和上下文。从 `0e6b9eb` 起，自举的 [`check`、直接原生 `build` 和会话](bootstrap-diagnostics.md)能在标准错误先报告源文件和行列，保留原有标准输出协议。`8e88452` 起，[解释器、验证和 JIT](bootstrap-diagnostics.md#运行和验证共用原快照)也能定位失败断言。[解释器的算术、下标、切片、参数和调用栈等错误](bootstrap-diagnostics.md#解释器运行时错误的复查)也可用原文件快照定位。[验证与 Wasm 前端](bootstrap-diagnostics.md#验证与-wasm-前端)复用文件位置。解释器的堆和工作量上限、C 及受证对象等入口仍可能只有组合字节位置。
- 基点四包项目增加 C 导出后，只有解释器能运行库测试。`694300b` 起，[三种测试引擎](bootstrap-project-tests.md#测试库里的-c-导出)都能直接调用库中的 Xeno 定义。日用脚本在升级后新增 `bill::invoice()` 测试，直接自举、GCC 和 Clang 优化的工具各自通过 `--total` 并输出 45，原有九份产物的摘要在三套工具间逐项一致。测试仍拒绝任何 C 导入。

本次按 `improve-codebase-architecture` 复查。建议首先将载荷编码收在解释器内部，保持资源预算和字节定位，用七包解释运行与超限负例共同验收。验证工作并行推进，先让纯检查函数与诊断输出分离，逐步列出可独立验证的函数及宿主信任边界。随后把纯包的真实用例随工具一起交付，再考虑 Wasm 的宿主接口。拒绝不支持的操作、锁校验、显式新建输出和证明门槛都应保留。

| [核心诉求](requirements.md) | 本次证据范围 |
| --- | --- |
| V01、V02、V08、V14 | 语法、安全负例、少量标准库和 Linux 系统程序。未证明 Rust 等级安全或完整系统能力 |
| V03、V04 | 未重新计时，参考[自举性能](selfhost-performance.md)。该基点只测锁定缓存。后续[构建会话](bootstrap-session.md)在七包连续五次构建时节省 29.9% 至 39.2% 的总时间，仍需衡量首次构建和内存成本。[开发后端](bootstrap-codegen.md)另测四档单文件编译和 15 项运行负载 |
| V05、V10、V16、V17、V18 | 七包重建、后端能力和架构边界。只测本机，不实现交叉编译 |
| V06、V07、V09 | 小项目多执行路径、契约与单对象证明。后续[链接器复验构建](bootstrap-verified-core.md)已在真实调用中使用受证函数。其余工具代码仍需逐步验证 |
| V11、V12、V13、V15 | 多包锁定、升级、负例、重链和双向标量 C ABI。未覆盖所有项目和 ABI 组合 |
| P01、P02、P05、P06、P07 | 复读需求和工程约定，独立实测、先检验失败再验收，产物留在 iSCSI |
| P03、P08、P04、P09 | 独立架构复查及分支提交。合流、周期审查计数与分支回收由集成流程统一记录 |
