# 辅助函数返回后继续执行的机器码证书

[remaining](../proof/examples/remaining.xeno) 计算一次分配后剩余的额度。调用方把两个实参调换后传给 `grant`，用局部变量保存返回的获批量，再从**原来的可用量**中扣除。

```xeno
let taken = grant(request, available);
return available - taken;
```

[手写 Lean 证明](../proof/examples/remaining.lean) 对所有非负 `i64` 输入证明 `grant` 返回请求量与可用量中的较小值。请求量小于可用量时，`remaining` 返回两者之差。请求量达到或超过可用量时，`remaining` 返回零。两条路径都要证明后续减法不会溢出，并且后置条件本身可以安全求值。

## 重放

以下命令在 Linux x86-64 仓库根目录运行，需要 Lean 4.19.0、C 编译器和 GNU binutils。手证可以在没有 Z3 的环境中构建和复核。自动模式另需 Z3。

```sh
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
src=proof/examples/remaining.xeno
proof=proof/examples/remaining.lean
out=$(mktemp -d)
"$xeno" build "$src" --emit certified-obj -o "$out/remaining.o" \
  --proof "$proof" --emit-lean "$out/Replay.lean"
"$xeno" verify "$src" --object "$out/remaining.o" --proof "$proof"
cat "$out/Replay.lean" proof/examples/remaining_scope.lean > "$out/Scope.lean"
lean -DwarningAsError=true "$out/Scope.lean"
objdump -d -Mintel "$out/remaining.o"
"$xeno" build "$src" --emit certified-obj -o "$out/auto.o"
cmp "$out/remaining.o" "$out/auto.o"
cargo test --locked --test certificate_resume
python3 scripts/check-certificates.py "$xeno"
```

单独重放检查文件内固定的命题。`verify --object` 重新绑定当前源码、契约和目标文件。[附加证明](../proof/examples/remaining_scope.lean)计算具体代码和栈上界，并独立证明三条错误的契约无法成立。

## 绑定与恢复

[调用模型](../proof/Calls.lean)保留[直接返回辅助函数结果](certificate-calls.md)时的四字段 `Calls.Function`。有绑定时，导出的证书另含 `continuation`，记录局部编号、余下的语句块和辅助函数的返回位宽与符号。检查本例的契约和栈上界应写 `Calls.Meets subject continuation` 和 `subject.stackWords continuation`。省略最后一个参数表示直接返回，不能据此估算调用后继续执行时的栈深。重放文件中的 `objectStackWords` 已带上该目标需要的参数，直接求值即可取得完整上界，单位是 8 字节的机器字。

- `Calls.nextValue` 用标量模型的 `Block.bind` 把 `Binding.input` 读出的值绑定到该局部，再执行余下的块。`Calls.finalValue` 检查入口后置条件，此时 `result` 是整个入口函数的返回值。辅助函数或剩余语句发生陷阱时，机器模型也必须观察到陷阱。
- `Calls.nextCorrect` 复用[标量块精化](../proof/Compiler.lean)和局部栈槽证明。假定辅助函数返回时所有暂存寄存器和标志均可任意变化，只保留实际返回的值、地址和剩余栈。恢复入口参数后，`MOV R10,RAX` 保存原始返回字。`Binding.receive` 按需要扩展 `RAX`，随后 `PUSH RAX` 建立局部槽。由于原始值已经在 `RAX`，省去把 `R10` 再复制到 `RAX` 的指令。块结束时弹出局部槽，保留新的 `RAX`。
- `Calls.finishNext` 将该证明与入口后置检查、外层 `RET` 组合。`Calls.translationWith` 核对整段机器码的实际解码和偏移，证明 `Calls.Preserves subject text continuation`。直接调用继续使用 `Calls.translation`，`tail_room` 的 416 个字节保持不变。
- 自动模式依赖 [IR 总正确性检查](verification.md)与 Z3。手证模式要求先证明辅助函数的完整契约，再对**任意满足该后置条件的值**证明剩余语句正常返回并满足入口契约。`Calls.link` 将两部分合为 `Calls.Certified subject text continuation`。两条路径都检查机器码，并依照[共用规则](certificates.md)复核 `Xeno.object_correct` 的公理依赖。

## 字节与栈

[发射器](../src/backends/certified_amd64/amd64.rs)把两函数放在同一个导出符号内，`remaining.o` 无重定位项。[脚本](../scripts/check-certificates.py)核对了 Lean、ELF 对象和 C 可执行文件中相同的 757 个指令字节。绑定与剩余块合占 29 字节。相对于[直接调用上界](certificate-calls.md)，有绑定时的代码长度上界再加 `6 + W + 28 × N`。`N` 是剩余语句块的节点数，`6` 对应保存返回值、压栈和弹栈，`W` 是接收窄整数时的扩展指令字节数。64 位返回值的 `W = 0`，`remaining` 的整段机器码上界仍为 2028 字节。

栈深度上界仍取入口、辅助函数和返回段三者的最大值。返回段计入丢弃填充、绑定、剩余语句和入口后置检查。对每个可执行前缀，单段保守地计入所有压栈，包括未选分支。

| 程序 | 入口 | 辅助函数及调用帧 | 返回段及填充 | 额外栈上界 |
| --- | ---: | ---: | ---: | ---: |
| `remaining` | 11 字 | 15 字 | 8 字 | 120 字节 |
| [六参数分支测试](../tests/certificate_resume.rs) | 9 字 | 11 字 | 14 字 | 112 字节 |

第二例在调用后建立可变局部和副本，两臂分别更新局部，随后有两条断言和共同返回。Lean 计算表中上界，C 调用者检查 25 对输入，覆盖相等、大小关系和整数极值。

[链接后的 C 测试](../proof/examples/linked.c)对 `remaining` 遍历两个参数各 0 到 255 的所有组合，并检查三个极值，共 65,539 对输入。另用 GDB 在位置无关可执行文件中逐条执行 `(12,5)`、`(5,12)`、`(INT64_MAX,INT64_MAX)`、`(INT64_MAX,1)`、`(0,INT64_MAX)`。五组实测峰值均为 72 字节。以下偏移相对导出函数入口，深度为执行该处指令之前相对于入口额外占用的字节数。

| 偏移 | 观测 | 深度 |
| --- | --- | ---: |
| `0x83` | `CALL` 前保持 16 字节对齐，参数依次为请求量和可用量 | 56 |
| `0x192`、`0x2f4` | 辅助函数入口和 `RET` 前，栈顶是代码基址加 `0x88` | 64 |
| `0x88` | 辅助函数返回，`RAX` 为获批量 | 56 |
| `0x92` | 恢复原参数并丢弃填充，`RDI` 再次是可用量 | 0 |
| `0x96` | 获批量已入栈 | 8 |
| `0x9a` | 栈顶是暂存的可用量，`[rsp+8]` 是获批量 | 16 |
| `0xad` | `RAX` 是差值，即将弹出局部槽 | 8 |
| `0xaf`、`0x191` | 入口后置检查开始处和外层 `RET` 前，栈顶是 C 返回地址 | 0 |

## 接收窄整数

[wide_echo](../proof/examples/wide_echo.xeno) 把辅助函数返回的 `u8` 转成 `i64`。输入为 0 时，返回字 `256` 的低八位也是 0，满足辅助函数的 `ensures result == x;`。[手证](../proof/examples/wide_echo.lean)对任意满足辅助函数后置条件的返回字证明调用方正确。调用者恢复原始参数后，在偏移 `0x33` 处执行 `MOVZX EAX,AL`，将低八位零扩展后再压栈。[独立反证](../proof/examples/wide_echo_scope.lean)证明省略扩展或误读十六位都会破坏这条组合性质。反例利用契约允许的高位，无需假定这一份辅助函数实现真的会返回 256。

手写新的 `Calls.Binding` 时使用 `⟨id, body, width⟩`。旧的二字段构造式需给 `i64` 和 `u64` 补第三项 `none`。窄整数写成 `some .u8`、`some .i16` 等。实际扩展占 2 到 4 字节，编码和[重放步骤](certificate-widths.md)可单独核对。既有证明若只引用生成的 `continuation`，无需改动。已经导出的重放文件自带模型，也能继续单独检查。

## 反例和边界

- 把减法改成除法，`(3,0)` 会除零。直接返回可用量，`(3,2)` 会返回 3 而非 1。仅承诺辅助函数结果非负时，`(3,2)` 允许获批量为 1，入口结果可能为 2。这三条 `¬Calls.Meets` 定理都只依赖 `propext`，不依赖示例的正向手证。
- 自动模式另外检测到改用加法会溢出、用请求量替代可用量会违反后置。脚本分别改动 `CALL` 位移、恢复后的参数读取、局部槽读取偏移和减法。每次都检查对象比对失败，独立修改重放文件中的机器字节也会使 Lean 解码等式失败。
- 本例在首条语句中调用辅助函数。一般情形还允许[先准备局部、执行赋值与断言](certificate-prefix.md)。入口可以直接返回唯一本地调用的结果，或以 `let`、`let mut` 绑定这次调用。剩余语句沿用[标量范围](certificates.md)，支持局部、赋值、断言、分支和显式返回。绑定本身占用 256 个语句深度预算中的一个。调用前的分支、第二次调用、递归、外部调用和带循环的调用路径仍未覆盖。
- 沿用[调用证书的可信基](certificate-calls.md#边界)，包括源码到结构化 IR 和 Lean 表达式的对应、ELF 封装与提取、Lean 工具链及标准公理、机器模型和硬件行为的对应。假定 ABI 正确、地址有效、栈空间足够、没有异步干扰。链接对照和 GDB 记录属于实测。调用路径尚无动态指令数或耗时定理。
