# 本地辅助函数的机器码证书

[tail_room](../proof/examples/tail_room.xeno) 计算缓冲区在已用部分后再预留一个字节还能放多少数据。入口接受 `used`、`capacity`，要求 `0 <= used && used < capacity`，执行 `return distance(capacity, used + 1);`。辅助函数要求 `0 <= start && start <= end`，保证返回 `end - start`。这次调用调换了形参位置，还要证明加一不会溢出。

## 复核

用 Linux x86-64、Lean 4.19.0、GNU binutils 和 C 编译器执行以下命令。手证路径可在没有 Z3 的环境中运行。

```sh
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
src=proof/examples/tail_room.xeno
proof=proof/examples/tail_room.lean
out=$(mktemp -d)
"$xeno" build "$src" --emit certified-obj -o "$out/room.o" \
  --proof "$proof" --emit-lean "$out/Replay.lean"
"$xeno" verify "$src" --object "$out/room.o" --proof "$proof"
lean -DwarningAsError=true "$out/Replay.lean"
readelf -sWr "$out/room.o"
objdump -d -Mintel "$out/room.o"
python3 scripts/check-certificates.py "$xeno"
```

省略 `--proof` 时，自动模式调用总正确性验证器和 Z3 检查两函数的义务。Lean 在两条路径都证明 `Calls.Preserves`，包含可能陷阱时的语义保持、代码长度、栈上界和对齐。两条路径对这份源码生成的目标文件逐字节相同。重放导出的 Lean 文件检查其中固定的定理，重新关联当前源码及对象要执行 `verify --object`。

## 证明调用的两端

[Calls.lean](../proof/Calls.lean) 用 `Calls.Function` 记录入口前置条件、实参表达式列表、辅助函数和入口后置条件。高层语义 `meaning` 按源码顺序检查入口前置、计算实参、执行包含自身前后条件的辅助函数，最后用**原始入口参数**和返回值检查入口后置。任一环节失败会观察到陷阱。

[手证](../proof/examples/tail_room.lean) 证明 `Calls.Meets subject`，分成两部分。

1. 用已有的 `Xeno.Meets` 对所有参数证明辅助函数。前置条件有解且总能安全求值。满足前置时，后置表达式安全，函数体正常返回并满足规格。
2. 证明入口前置有解且总能安全求值。在合法入口上证明后置表达式安全、实参全部求值成功、辅助函数前置成立。对**任意**满足辅助函数后置的结果，推出入口后置。即使辅助函数体未变，单把辅助函数承诺改弱为 `result >= 0` 也会使这份手证失败。

`Calls.link` 将以上结论与机器码精化合成 `Calls.Certified`。对任意合法输入、代码基址、临时寄存器、外层返回地址和调用者栈，得到满足入口后置的正常返回值，同时返回到原来的地址并保留外层栈。签发时检查固定定理 `Xeno.object_correct` 的实际公理依赖。这个例子只用到 `propext`、`Classical.choice` 和 `Quot.sound`。

[独立反证](../proof/examples/tail_room_scope.lean)分别证明四个变体的 `¬Calls.Meets`。它们在入口不会传入的参数上引入不安全的辅助前置条件，在辅助函数不会返回的结果上引入不安全的后置条件，交换调用实参，或把辅助承诺减弱为仅保证结果非负。这些反证直接否定对应命题，独立于原证明项是否还能通过。运行 `cargo test --locked --test certificate_calls manual_call_links` 会重放反证并逐项核对公理依赖。

## 从字节复核调用和返回

[发射器](../src/backends/certified_amd64/amd64.rs) 把辅助函数置于入口的 `RET` 之后。两段合占一个 ELF 函数符号，不生成外部辅助函数符号或重定位项。Lean 按候选段长切分 `text`，要求每一段完整解码，所有字节、长度、寄存器和目标偏移都与独立生成的指令计划相符。它只接受建模的向前 `CALL rel32`。执行时使用实际解出的位移选取辅助函数的字节。

1. 入口压入一字对齐填充和六个原参数寄存器。`prepareCorrect` 证明逐个计算和压入实参时保留先前的值，计算失败时不进入辅助函数。`pass` 证明逆序弹栈把结果放进 [AMD64 System V](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex) 的 `RDI, RSI, RDX, RCX, R8, R9`。
2. 按 [AMD64 近调用规则](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24594.pdf#page=172) 解出 `E8` 后四个小端字节，要求有符号位移非负。机器模型将下一条指令地址压栈，从该地址加位移后的位置执行。复用[标量翻译定理](../proof/Compiler.lean)检查辅助函数的实际机器码，包含其前后条件、`RET` 和陷阱。
3. `resume` 检查弹出的地址等于内部返回地址。模型只从辅助函数正常返回取得 `RAX`、返回地址和剩余栈，其他调用者保存的寄存器和标志位取任意值。`restoreCorrect` 和 `resumeCorrect` 证明实际弹栈序列恢复入口参数，丢弃填充后执行入口后置和外层 `RET`。辅助函数陷阱直接传播。

## 资源和实验

`Calls.stackBound` 证明入口、辅助函数和返回段内**任意可执行前缀**的额外栈深度上界。单段的 `pushes` 计入该段所有压栈，即使分支未选中。传参和恢复所用的每条 `POP` 只会缩短栈。以下三个数取最大值，单位为 8 字节。

| 执行阶段 | 上界 | `tail_room` |
| --- | --- | ---: |
| 入口前置、保存寄存器和计算实参 | `pushes subject.before` | 12 |
| 辅助函数入口到返回 | `8 + subject.helper.stackWords` | 13 |
| 入口恢复寄存器后到返回 | `1 + pushes subject.after` | 4 |

成功传参后比入口多七个字，包含六个原寄存器和填充。若入口 `RSP` 除以 16 余 8 且有足够栈空间，`CALL` 前满足 16 字节对齐。压入内部返回地址后辅助函数入口也余 8。返回段第一条标量指令弹出填充，故表中最后一行保守地把它计入整段。`Calls.byteBound` 的机器码长度上界是 `55 + 28 × N + subject.helper.codeBound`，其中 `N` 是入口前置、实参及后置三个列表的 `conditionNodes` 之和。

[复核测试](../tests/certificate_calls.rs) 用 Lean 计算这份程序的栈上界 104 字节和机器码长度上界 1182 字节。[链接脚本](../scripts/check-certificates.py) 实测 Lean、目标文件及 C 可执行文件内的 416 字节一致。[C 调用方](../proof/examples/linked.c) 对容量 1 到 256 逐个检查所有合法已用量，共 32,896 对输入，另测两个 `INT64_MAX` 边界。

以下是 Linux x86-64 上用 GDB 在链接后的入口处断下并逐条 `stepi` 的记录。三组输入 `(3, 29)`、`(0, INT64_MAX)` 和 `(INT64_MAX - 1, INT64_MAX)` 的峰值均为 80 字节。表中深度为执行该偏移处的指令**之前**，入口 `RSP` 减去当前 `RSP`。

| 相对入口偏移 | 观测 | 深度 |
| --- | --- | ---: |
| `0x92` | `E8 5F 00 00 00`，寄存器为容量、已用量加一 | 56 |
| `0xf6` | 到达辅助函数，栈顶为基址加 `0x97` | 64 |
| `0x19f` | 辅助函数 `RET`，栈顶仍为内部返回地址 | 64 |
| `0x97` | 开始恢复，`RAX` 已有结果 | 56 |
| `0xa1` | 原参数已恢复，开始检查入口后置 | 0 |
| `0xf5` | 外层 `RET`，栈顶为 C 返回地址 | 0 |

脚本还把调用位移从 `0x5f` 改成 `0x5e`，使目标落在同一符号内另一条合法指令 `0xf5`。其余负例包括重复装入 `RDI`、重复恢复 `R8` 和把辅助函数减法改为加法。每次变更分别核验目标文件比对失败、单独修改 Lean 内的字节后解码等式失败。

## 边界

- 本路径接受一个 `pub extern "C"` 入口和一个同文件的 Xeno 辅助函数，声明顺序任意。二者各有零到六个整数参数并返回整数，分别遵循[证书的类型限制](certificates.md)。辅助函数只供目标文件内部直接调用。本页讨论入口函数体仅含一条 `return helper(...);` 的情形。还可[在调用前准备局部值并保留到返回后](certificate-prefix.md)，或[保存返回值并继续执行](certificate-resume.md)。辅助函数支持[原有标量语句](certificates.md)，包括局部、分支、断言及共同后续语句，沿用 256 个嵌套语句的预算。
- 嵌套调用、递归、外部 C 导入、标准库调用、在本路径中使用循环、函数级 `decreases`、`old` 和 `modifies` 都会被拒绝。已有[循环证书](certificate-loops.md)和[指令计数](certificate-steps.md)保留独立路径。本页没有给出调用的动态指令数或运行时间定理。
- 沿用[证书可信基](certificates.md#支持范围与可信基)，包括前端及 IR 到 Lean 表达式的反映、ELF 封装和提取、Lean 工具链与标准公理、机器模型和真实 ISA 的对应。自动模式另信任 IR 验证器与 Z3。要求入口遵循 ABI，代码连续装入且地址有效，外层返回地址有效，栈空间充足且与代码分离，无异步干扰。链接后字节相同及 GDB 记录属于实测，链接器、装载器、硬件、外部实现和通用后端仍在定理之外。
