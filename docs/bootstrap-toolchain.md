# 以多包项目重建 Xeno 工具链

这是[系统语言自举](requirements.md)的集成入口。最小的[项目驱动](bootstrap-driver.md)负责初次组装。它使用与普通用户项目相同的清单、依赖解析、锁、可见性检查、对象生成和链接器构建统一的 `xeno`。新工具也能再次组装并编译整个项目。各代之间由 Xeno [汇编运行时](runtime-assembler.md)并链接，不调用 Rust、Cargo、Python、外部汇编器或宿主链接器。

[日用验收](bootstrap-readiness.md)将编译器单独移出源码目录后，验证建包、升级、交付和拒绝路径。[解释七包工具](bootstrap-compact-vm.md)在没有外部工具搜索路径的环境下，用解释运行的编译器再构建一个程序。

安装完成后可用 [`bootstrap --rebuild -o 新目录`](bootstrap-rebuild.md) 从当前检出的源码执行三代重建。以下脚本还负责首次冷启动和跨执行后端复验。

## 构建和复验

在 Linux x86-64 仓库根目录运行。首次启动使用 Rust 种子、Python 3 和 GNU binutils。复验使用 Node.js 24.20.0、Z3、Lean 4.19.0、GNU `env` 与 `timeout`、util-linux `prlimit` 和支持[独占新建](host.md)的临时目录。已有种子可用 `XENO` 指定，否则脚本从锁定的 Cargo 依赖构建。`-o` 可省略，指定时须使用不存在的文件名。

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

[复验脚本](../scripts/bootstrap-toolchain.sh)删除种子副本，再用新驱动按仓库里的文件重建。它清空编译进程环境，令 `PATH` 指向不存在的目录，比较三次项目组装结果、三代可执行文件和保留对象再链接的可执行文件。Node、Z3 和 Lean 只在需要相应功能的步骤通过显式路径调用。脚本还在三个引擎中对两个独立测试入口做总正确性检查和执行，并确认错误的后置条件会阻止构建产物发布。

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

## 从源码到可复验的机器码

在前面创建的临时目录里，先以手写证明认证一个导出的函数，再用独立的自动路径复核同一对象。

```sh
"$X" build proof/examples/successor.xeno --emit certified-obj \
    --proof proof/examples/successor.lean --emit-lean "$d/hand.lean" -o "$d/successor.o"
"$X" verify proof/examples/successor.xeno --object "$d/successor.o" \
    --emit-lean "$d/auto.lean"
lean -DwarningAsError=true "$d/hand.lean"
lean -DwarningAsError=true "$d/auto.lean"
```

两条命令均要求单文件，并遵守[受证 AMD64 子集](bootstrap-certificates.md)。`--proof` 指定手写证明项，检查源契约与指令的组合定理 `Certified`，不启动 Z3。省略时，先用 Z3 验证总正确性，再由 Lean 检查指令精化定理 `Preserves`。单独重放自动生成的 Lean 文件不能替代源契约证明。`verify --object` 检查读入的对象，`build --emit certified-obj` 检查内存中将要发布的同一份字节。两者均不接受普通 `--verified`、`--total`、`--lib`、`--allow-ffi`、`--link` 或 `--emit-smt` 选项。

`verify --object` 另可指定 [`--linked IMAGE`](bootstrap-linked-function.md)。驱动从同一份对象和最终映像中比对函数，报告匹配长度与整个映像的 SHA-256。单独重放 Lean 文件仍只覆盖对象上的定理。[链接器复验构建](bootstrap-verified-core.md)把受证范围函数与实际七包调用方链接，另查调用目标并重建两代。

[宿主适配](../bootstrap/cli/toolchain/linux_tools.xeno)从 `/` 运行受信任的 Lean，清除 `LEAN_PATH` 和 `LEAN_SRC_PATH`，标准输入只传入生成的完整证明文件。默认查找 `lean`，也可指定 `--lean` 绝对路径。限制为 30 秒、超时后 1 秒强制结束，单个输出文件上限为 65,536 字节。非零退出、标准错误非空、定理数不符、未知公理和额外输出均失败。检查器、工具搜索路径和宿主运行环境属于可信基。详细限制见[证书模型](certificates.md)。

只有全部检查通过才发布对象和可选的 `.lean` 文件。双输出预检证明的父目录和名称，证明只允许独占新建。显式 `-o` 还预检对象的父目录和名称，再创建证明，最后独占创建对象。[默认构建](bootstrap-output.md)先发布对象，再创建证明，以免旧对象无法替换时留下新证明。每个名称单独发布。写入中断、权限变化或并发写者可能只留下第一份文件，应检查命令状态。输出目录须可读写。

统一工具还能用 [`bootstrap --replay-core`](bootstrap-replay-core.md) 构建含三个受证函数的编译器，核对调用方、对象、最终程序和附加定理，包括[槽链表](bootstrap-loan-chain.md)和[六处借用调用](bootstrap-loan-adapter.md)。普通自举仍然不依赖 Lean。

## 包和入口

[组合清单](../bootstrap/toolchain)的每行给出包的来源、独立入口和包入口。首行选择驱动，生成应用包 `xeno` 和 `src/main.xeno`。后续各行形成直接的路径依赖和独立的 `src/lib.xeno`。仅作为库使用的适配器用 `-` 标记没有独立入口的情况。普通项目使用自己的 `Xeno.toml`，无需接触编译器的源码清单。

| 模块 | 独立用途 | 作为依赖时的职责 |
| --- | --- | --- |
| [驱动](../bootstrap/cli/toolchain) | 原生编译、项目管理、链接和重建 | 选择命令、读取快照、执行宿主工具和发布结果 |
| [解释器](bootstrap-interpreter.md) | 从标准输入读取源码并执行 | 接收源码和参数起点，标准输入留给程序 |
| [C](bootstrap-c-library.md) | 流式写出使用运行时头文件的 C11 | 返回缓冲字节，可为应用和库嵌入运行时代码 |
| [Wasm](bootstrap-wasm.md) | 生成模块字节 | 向构建命令返回模块，向 JIT 同时给出入口位置和输入需求 |
| [即时编译](bootstrap-jit.md) | 仅作为库使用 | 执行随包内嵌的运行器，检查事件与退出状态 |
| [验证](bootstrap-verification.md) | 生成并逐项回放 SMT 查询 | 对同一份输入执行生成与检查，独立于宿主的进程选项 |
| [证书](bootstrap-certificates.md) | 生成对象、反射和检查 Lean 报告 | 按相同源码快照分别处理候选字节、定理和公理清单 |

每个包的私有名字互相隔离。共享前端按同一份源码清单组装到需要它的包，源码只有一处维护，但程序中存在多份专门化的前端。各后端通过编译期选择的函数实现配合前端。当前没有运行时插件加载或跨包消除重复机器码。

[源码选择](../bootstrap/pack/modules.xeno)先展开 `sources` 并检查每个相对路径的唯一性。[入口替换](../bootstrap/pack/toolchain.xeno)只替换目标中恰好出现一次的文件，替换后重新检查。标准库和[资源清单](../bootstrap/models)及 [C 头文件清单](../bootstrap/headers)按需嵌入，构建后的程序不依赖用户项目中的脚本。新建目录前先准备全部源码和清单。输出必须是新目录，父目录须存在。磁盘写入中断可能留下部分目录，不能据此认定构建成功。

## 检查与信任范围

- `build` 省略 `-o` 时按[格式和入口](bootstrap-output.md)选择默认名称。项目放在根目录的 `.xeno`，单文件放在当前目录的 `.xeno`。再次成功构建时可原子替换该名称。独立 `link` 仍要求显式指定新名称。
- [优化构建](bootstrap-cc.md#优化应用)使用 `build --release`，支持 `--cc`、[有序归档与 C 源](bootstrap-cc-order.md)和[共享库](bootstrap-cc-dynamic.md)。它会调用受信任的宿主 C 编译器和链接器。普通开发构建继续使用自举原生后端与链接器。
- [无宿主构建](bootstrap-cc.md#无宿主目标文件)用 `build --emit freestanding` 生成不依赖运行库的目标文件。`--cc` 指定绝对编译器路径。`--total` 会在启动编译器前完成源码验证。

- `run` 默认使用受资源预算限制的[解释器](bootstrap-interpreter.md)。`--` 后的参数按原始字节传递。`--jit` 不接受程序参数，输入按批次收集。模块没有导入读取操作时，驱动不会等待标准输入结束。引擎不可用、启动异常、协议损坏或程序陷阱都以失败结束。
- [`test`](bootstrap-project-tests.md) 收集并预检项目的所有测试，支持 `--native` 或 `--jit`、`--verified` 或 `--total`。按文件名顺序运行，进度和证明摘要写入标准错误。
- `verify` 对整个输入生成查询。`--total` 额外检查终止性。`build --verified` 在编译同一份快照前进行部分正确性检查，`build --total` 要求总正确性。仅在工具退出码为零、标准错误为空且[响应重放](../bootstrap/verification/replay.xeno)通过后发布结果。`--emit-smt` 只保存成功核验的查询，不能将回放文件替换为任意用户输入。
- 项目验证摘要会带上快照选取的 `src/main.xeno` 或 `src/lib.xeno` 路径，包括自动选择的库。反例诊断可以复询第一条失败义务的前缀，恢复标量、[结构体字段和定长数组](bootstrap-counterexamples.md)的候选值，未知结果则询问原因。复询不能将失败更改为成功，不额外发布结果。
- Z3 单次查询 5 秒，进程使用 Z3 的 30 秒预算。外部工具的具体实现和宿主环境仍受信任。未知、超时、不支持的模型、外部调用和额外响应都不能产生验证成功的结果。源程序证明和[受证机器码](bootstrap-certificates.md)的范围分别说明。
- [独立链接](bootstrap-linker.md)、[依赖编辑](bootstrap-edits.md)、`check`、`pack` 继续由同一份原生驱动实现。显式设置 `XENO_CACHE_DIR` 可启用[完整应用缓存](bootstrap-cache.md)。连续编辑项目时可用 [`build --session`](bootstrap-session.md) 在内存中按包复用函数。部分种子选项仍待迁入。执行和产物目标的选择分开，未增加跨平台原生编译选项。

## 可复现证据

在 `f0b6df3` 上，加入自举 C 后端后的七包项目完成原生自举和 [GCC、Clang 两条 C 重建](bootstrap-c-library.md#证据和限制)。发射 C 不需要宿主 C 编译器。升级时可用上一个版本的驱动 `pack --driver` 打包新版最小驱动并编译，再由新版驱动 `bootstrap` 嵌入新增资源。

在 `3ab4810` 上，包含项目测试命令的六包源码为 1,306,615 字节。三代及保留对象重链所得程序均为 1,429,504 字节，SHA-256 为 `5e9146a837b2d38b320423d1949567879faec9cc737843d32391684c26562b9b`。另用末代重建一次，结果相同。

在 `889302a` 上，加入运行时汇编器和证书库后的六包源码为 1,289,925 字节。三代可执行文件和显式重链接结果均为 1,413,120 字节，SHA-256 为 `0a7dc00110c568d50c2fc8128352d5ba5841d3b52260beaa348b38aa915d7594`。[实测命令](../tests/selfhost/toolchain/evidence.rs)覆盖实际手证、自动复查、输入篡改、额外响应、宿主异常、双入口、陈旧输出与 Wasm 包装。

在 `19eefd4` 上，五个包的 Xeno 源码共 891,321 字节。三代可执行文件及重新链接产物均为 974,848 字节，SHA-256 为 `2923a6b468016cf4352c0fce5659b12e7efd3fe27c028a1c2211e9b8ac0e35c0`。两次带 `--locked` 的重建耗时 0.60、0.52 秒，包含进程启动和写入，不含最初组装。样本只适用于这台机器和该提交。固定点能检验重建稳定性，无法排除各代共有的问题。

在 `8f6cbf3` 上，七包源码为 1,516,923 字节。三代、额外重建、保留对象重链和[旧驱动升级](bootstrap-output.md#从旧驱动升级)所得的原生文件均为 1,650,688 字节，SHA-256 为 `dfa66e3b74673eec70211a11e8a16b6f1ec22aa95b7f754a363765e8c65be474`。GCC 和 Clang 路径再次生成相同的 C 源码。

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

## 优化工具链的重建

在仓库根目录将 `X` 设为已有自举编译器的绝对路径。[重建脚本](../scripts/bootstrap-release.sh)在临时目录重新组装七个包，禁用项目缓存并隔离工具搜索路径。先构建直接 ELF，由它生成第一代优化工具，再用第一代重新打包、构建和优化。脚本比较两份项目树、直接 ELF、C11 和同一款宿主编译器生成的两代优化工具，另用第一代解释离线示例。`-o` 可省略，提供时指定尚不存在的文件名。

```sh
set -eu
d=$(mktemp -d)
CC=clang scripts/bootstrap-release.sh "$X" -o "$d/clang"
CC=gcc scripts/bootstrap-release.sh "$X" -o "$d/gcc"
```

在 `dd6194a` 上实测七包 Xeno 源码为 1,546,608 字节。从种子启动的三代、保留对象重链、再建一代、旧驱动升级和两款优化工具重建的直接 ELF 均为 1,683,456 字节，SHA-256 为 `896fc8339844acdc860dd7440c9a816b32f2bce44feef25615e6fcc5ef952cf7`。两条 C 路径的源码摘要前缀均为 `25d0a290382e`。GCC 15.2 优化工具为 1,489,576 字节，摘要前缀 `0aaa562f65e1`。Clang 21.1 优化工具为 1,642,672 字节，摘要前缀 `9ba2e970c2d6`。两组分别达到固定点。优化构建仍需可信的宿主 C 编译器和链接器。参见[自举编译及运行时测量](selfhost-performance.md)。
