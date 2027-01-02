# 以多包项目重建 Xeno 工具链

这是[系统语言自举](requirements.md)的集成入口。最小的[项目驱动](bootstrap-driver.md)负责初次组装。它使用与普通用户项目相同的清单、依赖解析、锁、可见性检查、对象生成和链接器构建统一的 `xeno`。新工具也能再次组装并编译整个项目。各代之间由 Xeno [汇编运行时](runtime-assembler.md)并链接，不调用 Rust、Cargo、Python、外部汇编器或宿主链接器。

## 构建和复验

在 Linux x86-64 仓库根目录运行。首次启动使用 Rust 种子、Python 3 和 GNU binutils。复验使用 Node.js 24.20.0、Z3 和支持[独占新建](host.md)的临时目录。已有种子可用 `XENO` 指定，否则脚本从锁定的 Cargo 依赖构建。`-o` 可省略，指定时须使用不存在的文件名。

```sh
set -eu
d=$(mktemp -d)
scripts/bootstrap-toolchain.sh -o "$d/xeno"
export X="$d/xeno"
"$X" bootstrap -o "$d/project"
"$X" tree "$d/project" --locked
"$X" build "$d/project" --locked -o "$d/next"
cmp "$X" "$d/next"
```

[复验脚本](../scripts/bootstrap-toolchain.sh)删除种子副本，再用新驱动按仓库里的文件重建。它清空编译进程环境，令 `PATH` 指向不存在的目录，比较三次项目组装结果、三代可执行文件和保留对象再链接的可执行文件。Node 和 Z3 只在需要相应功能的步骤通过显式路径调用。脚本最后确认错误的后置条件会阻止构建产物发布。

沿用上面的目录。以下命令对同一份锁定源码进行解释、即时编译、验证和原生构建。

```sh
cp -R examples/offline "$d/answer"
"$X" run "$d/answer" --locked
"$X" run "$d/answer" --jit --locked
"$X" verify "$d/answer" --total --locked --emit-smt "$d/answer.smt2"
"$X" build "$d/answer" --locked --verified -o "$d/app"
"$d/app"
"$X" build "$d/answer" --emit wasm --locked -o "$d/app.wasm"
node --liftoff-only scripts/wasm.cjs "$d/app.wasm"
```

四种执行方式都应输出 `42`。`verify` 和要求验证的 `build` 会额外报告检查结果。显式 `--solver PATH` 接受含 `/` 的受信任程序路径。省略时驱动通过 `/usr/bin/env` 查找 `z3`。`--jit --node PATH` 接受绝对路径，默认从当前 `PATH` 找到 `node`。命令调用可信工具，工具搜索路径也必须可信。

## 包和入口

[组合清单](../bootstrap/toolchain)的每行给出包的来源、独立入口和包入口。首行选择驱动，生成应用包 `xeno` 和 `src/main.xeno`。后续各行形成直接的路径依赖和独立的 `src/lib.xeno`。仅作为库使用的适配器用 `-` 标记没有独立入口的情况。普通项目使用自己的 `Xeno.toml`，无需接触编译器的源码清单。

| 模块 | 独立用途 | 作为依赖时的职责 |
| --- | --- | --- |
| [驱动](../bootstrap/cli/toolchain) | 原生编译、项目管理、链接和重建 | 选择命令、读取快照、执行宿主工具和发布结果 |
| [解释器](bootstrap-interpreter.md) | 从标准输入读取源码并执行 | 接收源码和参数起点，标准输入留给程序 |
| [Wasm](bootstrap-wasm.md) | 生成模块字节 | 向构建命令返回模块，向 JIT 同时给出入口位置和输入需求 |
| [即时编译](bootstrap-jit.md) | 仅作为库使用 | 执行随包内嵌的运行器，检查事件与退出状态 |
| [验证](bootstrap-verification.md) | 生成并逐项回放 SMT 查询 | 对同一份输入执行生成与检查，独立于宿主的进程选项 |

每个包的私有名字互相隔离。共享前端按同一份源码清单组装到需要它的包，源码只有一处维护，但程序中存在多份专门化的前端。各后端通过编译期选择的函数实现配合前端。当前没有运行时插件加载或跨包消除重复机器码。

[源码选择](../bootstrap/pack/modules.xeno)先展开 `sources` 并检查每个相对路径的唯一性。[入口替换](../bootstrap/pack/toolchain.xeno)只替换目标中恰好出现一次的文件，替换后重新检查。标准库和[资源清单](../bootstrap/models)按需嵌入，构建后的程序不依赖用户项目中的脚本。新建目录前先准备全部源码和清单。输出必须是新目录，父目录须存在。磁盘写入中断可能留下部分目录，不能据此认定构建成功。

## 检查与信任范围

- `run` 默认使用受资源预算限制的[解释器](bootstrap-interpreter.md)。`--` 后的参数按原始字节传递。`--jit` 不接受程序参数，输入按批次收集。模块没有导入读取操作时，驱动不会等待标准输入结束。引擎不可用、启动异常、协议损坏或程序陷阱都以失败结束。
- `verify` 对整个输入生成查询。`--total` 额外检查终止性。`build --verified` 在编译同一份快照前进行部分正确性检查，`build --total` 要求总正确性。仅在工具退出码为零、标准错误为空且[响应重放](../bootstrap/verification/replay.xeno)通过后发布结果。`--emit-smt` 只保存成功核验的查询，不能将回放文件替换为任意用户输入。
- Z3 单次查询 5 秒，进程使用 Z3 的 30 秒预算。外部工具的具体实现和宿主环境仍受信任。未知、超时、不支持的模型、外部调用和额外响应都不能产生验证成功的结果。源程序证明和[受证机器码](bootstrap-certificates.md)的范围分别说明。
- [独立链接](bootstrap-linker.md)、[依赖编辑](bootstrap-edits.md)、`check`、`pack` 继续由同一份原生驱动实现。暂不提供所有种子选项和增量缓存。执行和产物目标的选择分开，未增加跨平台原生编译选项。

## 可复现证据

在 `19eefd4` 上，五个包的 Xeno 源码共 891,321 字节。三代可执行文件及重新链接产物均为 974,848 字节，SHA-256 为 `2923a6b468016cf4352c0fce5659b12e7efd3fe27c028a1c2211e9b8ac0e35c0`。两次带 `--locked` 的重建耗时 0.60、0.52 秒，包含进程启动和写入，不含最初组装。样本只适用于这台机器和该提交。固定点能检验重建稳定性，无法排除各代共有的问题。

[命令回归](../tests/selfhost/toolchain.rs)覆盖原始参数、输入流、嵌套清单、入口缺失、受保护文件、真实 Z3、进程异常和 JIT 陷阱。额外按以下步骤复核 `examples/verified` 的 16 个示例。该节点合计 1,696 项总正确性查询通过，64 份输出与种子解释器一致。需要已有的 `XENO` 或已构建的种子默认路径。

```sh
seed=${XENO:-target/release/xeno}
mkdir "$d/checks"
for src in examples/verified/*.xeno; do
    f="$d/checks/$(basename "$src" .xeno)"
    "$X" verify "$src" --total --emit-smt "$f.smt2"
    "$seed" run "$src" </dev/null > "$f.ref"
    "$X" run "$src" </dev/null > "$f.vm"
    "$X" run "$src" --jit </dev/null > "$f.jit"
    "$X" build "$src" -o "$f.app"
    "$f.app" </dev/null > "$f.native"
    "$X" build "$src" --emit wasm -o "$f.wasm"
    node --liftoff-only scripts/wasm.cjs "$f.wasm" </dev/null > "$f.module"
    for mode in vm jit native module; do cmp "$f.ref" "$f.$mode"; done
done
```
