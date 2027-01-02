# 调用前的局部值如何保留到返回后

[framed_size](../proof/examples/framed_size.xeno) 计算带有等长头尾的帧大小。它先把可选字段长度加上四个固定字节，检查上限，再用同一个局部值计算包长和尾部长度。

```xeno
let mut header = options;
header = header + 4;
assert header <= 1024;
let size = packet_size(payload, header);
return size + header;
```

[手写证明](../proof/examples/framed_size.lean)覆盖全部 `0 ≤ payload ≤ 65535`、`0 ≤ options ≤ 1020` 的输入。更新后的 `header` 介于 4 和 1024 之间。辅助函数的契约保证返回 `payload + header`，因此入口返回 `payload + 2 × (options + 4)`，至多 67583。每一步加法、断言、前后置条件的求值都需要证明安全。

## 独立重放

在 Linux x86-64 的仓库根目录执行以下命令。手证只需项目构建环境和 Lean 4.19.0。最后的自动模式对照另需 Z3，链接测试使用 C 编译器、GNU binutils 和 Python 3。

```sh
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
src=proof/examples/framed_size.xeno
proof=proof/examples/framed_size.lean
out=$(mktemp -d)
"$xeno" build "$src" --emit certified-obj -o "$out/frame.o" \
  --proof "$proof" --emit-lean "$out/Replay.lean"
"$xeno" verify "$src" --object "$out/frame.o" --proof "$proof"
cat "$out/Replay.lean" proof/examples/framed_size_scope.lean > "$out/Scope.lean"
lean -DwarningAsError=true "$out/Scope.lean"
objdump -d -Mintel "$out/frame.o"
"$xeno" build "$src" --emit certified-obj -o "$out/auto.o"
cmp "$out/frame.o" "$out/auto.o"
cargo test --locked --test certificate_prefix
python3 scripts/check-certificates.py "$xeno"
```

独立执行 Lean 会检查重放文件中固定的函数、字节与定理。`verify --object` 还将当前源码与整个 ELF 重新比对。手证在 `PATH` 仅含 Lean 的环境中可以构建和复核，产生的 ELF 与自动模式逐字节相同。

## 调用点的证明义务

[反射器](../src/backends/certified_amd64/mod.rs)保留原来的四字段 `Calls.Function`。前缀非空时，证书另含 `prologue` 和 `continuation`。直接写 `return helper(...);` 时后者为 `none`，绑定结果时后者记录绑定编号和余下的语句。手证的目标是 `Calls.Meets subject continuation prologue`。旧的[直接返回](certificate-calls.md)和[返回后继续执行](certificate-resume.md)用法仍有效，省略前缀表示空列表。

1. [前缀模型](../proof/Prefix.lean)按源顺序解释局部声明、写入和断言。每一步建立或保持局部值与栈槽的一一对应。声明要使用新编号，赋值只能写已建立的槽，断言必须求值为真。遇到非法操作、断言失败或算术陷阱时，机器执行必须观察到陷阱。
2. [调用模型](../proof/Calls.lean)从成功的前缀取得环境，以更新后的值和原始参数求实参。保存原始参数、压入较早的实参和暂存表达式左值都会移动栈顶。`shiftLayout` 和 `prepareCorrect` 证明调整后的槽仍指向正确的值。
3. 辅助函数须满足自己的完整契约。每个合法入口输入都必须顺利执行前缀和实参求值，并满足辅助函数前置条件。对**任何满足辅助函数后置条件的返回值**，调用方都要证明后续计算成功并满足入口后置条件。两函数各自需要可满足的前置条件。
4. 返回时允许暂存寄存器和标志任意变化。模型检查辅助函数保留的栈、返回地址和 `RAX`，恢复原始参数，再用仍然存活的局部槽执行余下的块。块可以更新这些局部。最后弹出局部与填充，保留最终的 `RAX`，检查入口后置条件并返回 C 调用方。
5. `Calls.translationFrom` 从实际字节的解码等式推出 `Calls.Preserves subject text continuation prologue`。手证模式用 `Calls.link` 合成 `Calls.Certified subject text continuation prologue`。自动模式另依赖 IR 总正确性检查和 Z3。两条路径都核对 `Xeno.object_correct` 的实际公理依赖。

## 代码和栈上界

设前缀声明了 `n` 个局部。`d = n + n % 2` 个字在调用前后保持存活，包含奇数个局部需要的一个底部填充字。其上另有六个原始参数寄存器和一个对齐字。实参全部装入寄存器后，额外深度为 `d + 7` 个字。只要入口满足 System V 对齐且栈空间足够，`CALL` 前 `RSP` 对齐到 16 字节，压入返回地址后辅助函数入口的 `RSP` 除以 16 余 8。

**用导出的 `objectStackWords` 查询整个调用的额外栈上界**。它等于 `subject.stackWords continuation prologue`。上界取下表三段的最大值，按每字 8 字节计算，对每段的所有指令前缀成立。每段保守计入全部压栈，即使某次执行没有选择其中的分支。

| 阶段 | 保守计数 | 本例 |
| --- | --- | ---: |
| 前置检查、前缀、保存寄存器和实参 | `pushes (subject.before prologue)` | 17 字 |
| 调用帧、内部返回地址和辅助函数 | `d + 8 + subject.helper.stackWords` | 17 字 |
| 参数恢复后到外层返回 | `d + 1 + pushes (subject.after continuation prologue)` | 10 字 |

本例额外栈上界为 **136 字节**。省略 `prologue` 得到的是另一段程序的 15 字上界。[独立检查](../proof/examples/framed_size_scope.lean)同时核对两个数。相对于没有前缀的同一调用模型，代码长度上界增加 `prologue.bytes + n % 2 + 2 × d`。三项分别计入前缀动作、底部填充和返回时的弹栈。Lean 算出的整段代码长度上界为 2049 字节，实际指令占 776 字节。

## 机器实测和反例

[链接脚本](../scripts/check-certificates.py)逐字节比较重放文件、ELF 对象和 C 可执行文件。`framed_size` 的对象没有重定位项。[C 调用方](../proof/examples/linked.c)遍历全部 66,912,256 对合法参数，按独立公式检查结果。[额外 C 测试](../tests/certificate_prefix.rs)在含 `INT64_MIN` 和 `INT64_MAX` 的五个输入值上，检查 15,625 组六实参直接调用和 125 组三槽调用。后者在返回后按条件写回整数和布尔局部。两个例子也都用 Lean 检查栈界。

| 程序 | 入口 | 调用帧及辅助函数 | 恢复后到返回 | 额外栈上界 |
| --- | ---: | ---: | ---: | ---: |
| `route` 直接传六个实参 | 20 字 | 16 字 | 3 字 | 160 字节 |
| `select_mask` 恢复后分支 | 15 字 | 15 字 | 19 字 | 152 字节 |

在位置无关的可执行文件中用 GDB 逐条执行 `(0, 0)`、`(32, 6)`、`(65535, 1020)`，三次各执行 214 条指令，额外栈峰值均为 96 字节。表中偏移相对于函数入口，深度为执行该处指令前的额外字节数。

| 偏移 | 观测 | 深度 |
| --- | --- | ---: |
| `0x13d` | 第一实参已入栈，第二实参从 `[rsp+64]` 读取更新后的头部长度 | 80 |
| `0x148` | `CALL` 前栈对齐，`RDI` 和 `RSI` 分别为负载和头部长度 | 72 |
| `0x1f7`、`0x307` | 辅助函数入口和返回前的栈顶都是基址加 `0x14d` | 80 |
| `0x14d` | 辅助函数返回，`RAX` 为包长 | 72 |
| `0x157` | 参数已恢复，栈顶再次为头部长度 | 16 |
| `0x164` | 栈顶为暂存的包长，从 `[rsp+16]` 读取头部长度 | 32 |
| `0x17d`、`0x1f6` | 入口后置检查开始时和外层返回前，栈顶均为 C 返回地址 | 0 |

- [独立反证](../proof/examples/framed_size_scope.lean)用零输入证明四个改动会使契约无法成立，包括追加失败断言、使写入溢出、实参误用旧值和返回后读取原参数。四条 `¬Calls.Meets` 定理都仅依赖 `propext`。另有 `cannotOmitPrefix` 定理，证明即使保留返回后的语句，省去前缀也不能证明同一段机器码有效。测试会逐条核对主定理和五条反证的公理报告。
- 链接脚本分别改动底部填充、局部写入偏移、断言比较、第二实参读取偏移和返回后读取偏移。替换对象字节会触发整份对象比对失败，单独替换重放文件的字节会使 Lean 解码等式失败。
- 另外从 C 调用六组违反入口契约的参数，包含负数和上界加一，均观察到 `SIGILL`。模型把指令陷阱归为统一的停止结果，操作系统的信号行为属于实测。

## 支持范围与可信基

入口和本地辅助函数各有零到六个整数参数并返回整数，分别遵循[证书的类型限制](certificates.md)。入口调用该辅助函数一次，调用必须位于顶层 `return` 或 `let`、`let mut` 右侧。此前只允许受检的整数或 `bool` 局部、局部赋值和断言。调用后和辅助函数体沿用[标量块](certificates.md)，允许分支。前缀、调用和余下的块共用 256 层语句预算，辅助函数单独计算。超过工具的时间、递归或输出限制时检查失败。

调用前分支、循环与调用混合、嵌套调用、递归、外部函数、窄整数、堆对象、`old`、`modifies` 和函数级 `decreases` 都不在此证书范围。沿用[调用证书的可信基](certificate-calls.md#边界)，包括前端到 Lean 的反射、ELF 封装和提取、Lean 工具链与标准公理、机器模型和实际硬件的一致性。假定入口遵守 ABI、地址和栈有效、代码与栈分离且无异步干扰。链接、装载、外部实现和实际耗时仍在定理之外。
