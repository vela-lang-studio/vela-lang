# 从运行时源码重建原生驱动

在 Linux x86-64 上，已有的 Xeno 驱动可直接把仓库中的 [runtime.S](../src/backends/x86_64/runtime.S) 组装成下一代使用的机器码和入口表。`pack --driver`、`pack --native`、默认 `pack` 以及 `bootstrap -o` 都读取当前文件。只要源码仍在下述子集内，改指令、改标签位置或增删内部消息均可离线重建，无需重新调用 Rust、Python 或 GNU 汇编器。当前进程生成程序时仍使用自身携带的运行时。要让新程序用上改动，先用重打包的源码构建下一代，再用它编译程序。

## 分包和职责

[driver 清单](../bootstrap/targets/driver)选择[运行时汇编器](../bootstrap/assembler/x86_64/sources)。[打包层](../bootstrap/pack/runtime.xeno)负责读取仓库路径、检查公开入口并写出 `runtime_image()` 和各个 `rt_名称()`。单独的 `native` 目标只带生成好的镜像和绑定。C、解释器、验证器等独立目标不需要汇编器。宿主文件访问、驱动参数和发布策略留在原来的模块。

`asm_runtime` 接收源码字节、是否启用自举附加入口和输出符号表，返回从零开始布局的 `.text`。它不调用外部进程或读取文件。符号表逐项存放偏移、名称字节数和名称字节。只导出已定义、首字符不为 `_` 的公开标签，按地址再按名称字节排序。公开入口必须位于镜像内。打包器拒绝没有任何公开入口的运行时，实际需要哪些 `rt_` 函数仍由消费它们的编译器源码决定。

- [字节扫描](../bootstrap/assembler/x86_64/source.xeno)和[宏展开](../bootstrap/assembler/x86_64/macros.xeno)保留原始偏移。错误输出以 `#error runtime.S byte N` 开头，`N` 从零计数，通常指向指令或指令所在宏定义的起点。失败时不会发布打包文件或多包目录。
- [操作数](../bootstrap/assembler/x86_64/operands.xeno)和[指令编码](../bootstrap/assembler/x86_64/encoding.xeno)负责整数宽度、立即数范围、REX、ModR/M 和 SIB。内存操作数按基址、索引、比例和位移编码，禁止无宽度的内存立即数和两个内存操作数。
- [符号解析](../bootstrap/assembler/x86_64/symbols.xeno)和[布局](../bootstrap/assembler/x86_64/layout.xeno)支持向前引用。条件跳转和直接 `jmp` 先使用短形式。每一轮根据已增长的指令重算距离，超出有符号单字节范围时放宽，直到没有变化。每次变化至少放宽一个跳转，已放宽的跳转不会缩短。`call`、RIP 相对地址和标签差在最终布局中回填。复查后，放宽和写入通过同一个具名记录读取回填信息。

## 支持范围

这是为仓库运行时设计的有限 Intel 语法。开头依次为 `.intel_syntax noprefix` 和 `.text`。允许空行、`#` 注释、LF 或 CRLF，每行一条语句，可以带标签。支持 `.global`、已定义的无符号 32 位 `.equ` 常量、`.ascii`、`.asciz`、单层 `.ifdef XENO_BOOTSTRAP_OBJECT` 和 `.endif`。可定义一个接收标签和普通双引号消息的非递归宏，在宏体中使用两个形参和 `\@`。未实现嵌套条件、`.else`、`.elseif`、节切换、外部重定位或文件包含。

编码范围以[实际指令分派](../bootstrap/assembler/x86_64/encoding.xeno)和[差分测试](../tests/runtime_assembler.rs)为准。覆盖小写通用寄存器、整数传送和零扩展、算术、比较、移位、栈、条件跳转、直接调用、运行时使用的字符串指令及系统调用。整数用十进制或 `0x`，带前导零的多位数会被拒绝。单引号仅接受一个可打印的普通 ASCII 字节，反斜线和单引号本身除外。寄存器同名符号按大小写不敏感规则拒绝。早期版本会误读混合大小写寄存器、单个反斜线和禁用块的 `.else`，三类反例均已加入回归。

从空环境冷启动仍需已有 Xeno 二进制，或用 Rust 种子与[初始打包脚本](../scripts/bootstrap-native-source.py)生成首代。后一路径仍用 GNU `as`、`ld`、`objcopy` 和 `nm`，也提供独立参考。GNU 工具能接受的其他汇编语法可能被 Xeno 拒绝。可信基仍含初始编译器、运行时源码和执行平台，汇编器没有经过机器码语义证明。此功能没有增加交叉编译目标或通用汇编命令。

## 从旧二代升级

以下命令在仓库根目录执行，`OLD_DRIVER` 为 `19eefd4` 二代的绝对路径，`TMPDIR` 指向允许执行程序的临时目录。旧版还检查运行时摘要，所以第一次过渡打包必须用它当时的运行时源码。这里的两个版本使用相同的 `runtime.S`。过渡代包含新汇编器和旧打包器留下的历史绑定。它重新打包时会去掉 `runtime_digest` 和 `runtime_bindings`，因此从后两代开始比较。

```sh
set -eu
work=$(mktemp -d)
env -i PATH=/nonexistent "$OLD_DRIVER" pack --driver -o "$work/transition.xeno"
env -i PATH=/nonexistent "$OLD_DRIVER" build "$work/transition.xeno" -o "$work/transition"
env -i PATH=/nonexistent "$work/transition" pack --driver -o "$work/second.xeno"
env -i PATH=/nonexistent "$work/transition" build "$work/second.xeno" -o "$work/second"
env -i PATH=/nonexistent "$work/second" pack --driver -o "$work/third.xeno"
env -i PATH=/nonexistent "$work/second" build "$work/third.xeno" -o "$work/third"
cmp "$work/second.xeno" "$work/third.xeno"
cmp "$work/second" "$work/third"
```

更早的 `1c3b8af` 不能识别新增的 `.cjs` 模型条目。先在单独的源码副本中，用 `git show 1c3b8af:bootstrap/models` 的内容临时替换该副本的 `bootstrap/models`，只执行第一次 `pack --driver`，随即恢复副本的新版清单再继续。该模型属于 JIT 目标，过渡驱动源码与 `19eefd4` 打包结果相同。全程不需要改动日常工作树。

## 复验和证据

```sh
cargo test --locked --offline --test runtime_assembler --test packaging --test bootstrap_linker --test selfhost
scripts/bootstrap-driver.sh
```

功能提交 `c4da8c1` 在 Linux x86-64 实测通过 71 项测试。[自举脚本](../scripts/bootstrap-driver.sh)比较了各目标、离线构建和第 2 至 4 代驱动，并检查 28 项标量终止性义务。两条旧二代升级路径都在 `PATH=/nonexistent` 下得到与新种子二代相同的 471,040 字节驱动，SHA-256 为 `0f52eec175497fa1a70613f4497696f62ba2a200971c368ea113a3a13d146fd8`。摘要只标识该提交的实验产物。

| 组装模式 | 镜像字节数 | 公开入口数 | 镜像 SHA-256 |
| --- | ---: | ---: | --- |
| 生产运行时 | 4,233 | 36 | `ca92eb2f69e220b79561ea3c3a049fabf6ebed281c2d7d95c46dec355094fa80` |
| 启用 `XENO_BOOTSTRAP_OBJECT` | 4,428 | 41 | `45b3dfd4b28262ee45d531086dc35eeb7123cb894d29f652b5970348df7d9f7d` |

[独立测试](../tests/runtime_assembler.rs)按模式比较 GNU 链接到地址零后的每个字节与每个公开符号，改变栈帧、错误消息长度和条件入口，另测跳转阈值、错误位置和非法输入。[驱动测试](../tests/selfhost.rs)在临时副本中将输出换行的指令序列加长，令换行变成感叹号。单文件和多包驱动重建后编译的程序都输出 `42!`，未知指令则在发布前被拒绝。以上为差分验证和行为检查，不能据此推出所有汇编输入都等价。

整合分支调试版与发布版各通过 90 项回归，三代多包工具链和重新链接的产物逐字节相同，SHA-256 为 `91520784a4cd5535a5f6fb570613dcb6ecab60850c04a57023ca91f291b9a487`。
