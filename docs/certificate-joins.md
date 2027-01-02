# 证明条件分支汇合后的机器码

[机器码证书](certificates.md)支持一个分支提前返回、两个分支修改外层变量、嵌套条件以及省略 `else`。对仍能继续执行的路径，后续语句只生成一次。每条完整路径依然需要显式 `return`。

## 可重放的例子

[取绝对值](../proof/examples/magnitude.xeno)先排除最小整数，再根据输入的符号决定写入哪个值。

```xeno
pub extern "C" fn magnitude(x: i64) -> i64
    requires x != -9223372036854775808;
    ensures result >= 0;
    ensures result == x || result == -x;
{
    let mut value = 0;
    if x < 0 {
        value = -x;
    } else {
        value = x;
    }
    return value;
}
```

[手写证明](../proof/examples/magnitude.lean)先以零给出合法输入，再证明取负在允许的范围内有定义。两个分支分别产生非负值，且都使用同一处返回。对任意合规调用，`Certified` 把功能保证连到真实字节在机器模型中的运行结果。

使用 Lean 4.19.0，在仓库根目录运行以下命令。自动模式还需 Z3。完整链接对照额外使用 Python 3、C 编译器和 GNU `objdump`。

```sh
cargo test --test certificate_joins
cargo build
python3 scripts/check-certificates.py target/debug/xeno
```

[测试](../tests/certificate_joins.rs)覆盖两个变量的共同更新、提前返回后跳过断言，并让真实 C 调用者检查取绝对值的 8,194 组输入。脚本核对 `magnitude` 在目标文件、链接后可执行文件和 Lean 证书中的 365 字节。它还把唯一局部槽的写入偏移从 0 改成 8，并把控制汇合的 `JNZ` 改成 `JZ`。这些变体只用于验证拒绝行为，不会执行。

## 语句和指令的对应

[Lean 模型](../proof/Compiler.lean)中的 `executeBlock` 在正常继续时给出更新后的变量环境，在返回时给出结果，发生陷阱时终止。顺序组合 `Block.seq first next` 只在第一段正常继续时求值第二段。低层 `lowerBlock` 把第二段放在两条分支的共同出口。[独立编码器](../src/backends/certified_amd64/amd64.rs)把它写成 AMD64 字节。

| 路径 | 真实指令的作用 | 证明中的要求 |
| --- | --- | --- |
| 局部声明 | `PUSH RAX` 为新值留一个栈槽 | 所有原有位置上移一格，新位置与已有位置互异 |
| 赋值 | 先算出右侧，再用 `MOV [RSP+disp32], RAX` 写回 | 偏移以字节计且按 8 对齐，目标在局部区，其他变量及调用者栈保持原值 |
| 正常继续 | 需要标记时置 `R11D = 0` | 变量环境和当前栈逐项对应 |
| 提前返回 | 保留 `RAX` 中的返回值，需要标记时置 `R11D = 1` | 跳过后续语句，仍检查函数后置条件 |
| 结束局部作用域 | 保留标记时用 `LEA RSP,[RSP+8]` 释放一个槽，否则用 `POP R11` | 删除本层绑定，保留外层变量的更新 |
| 共享后续语句 | `TEST R11,R11` 后的 `JNZ rel32` 在提前返回时跨过后续指令 | 跳转距离等于实际被跨过的字节数，未选中路径不执行 |

`Distinct`、`Located` 和 `writeWithinLocals` 共同保护局部位置与调用者栈。定理 `blocks` 对控制流结构归纳，`bodyCorrect` 用空局部环境实例化它。最终 `translation` 还检查调用者的返回地址和返回后的栈内容。

## 机器码大小上界

令 `N` 为证书中的语法节点数。每个表达式和语句块构造器各计一，前置、后置中每条条件再加一。顺序组合将第一段和后续段各计一次。字面量和变量编号按节点计数。`byteBound` 证明函数机器码字节数最多为 **7 + 28 × N**。

一次二元比较在两个子表达式之外最多占 28 字节，已计入保存操作数、比较和条件移动。两路分支的选择指令占 14 字节。顺序组合的测试和条件跳转共 9 字节。另加的 7 字节容纳保存与恢复结果及返回指令。解码器为每条指令证明消耗的字节数，因而长度结论适用于证书里的实际 `text`。自动模式下可在重放文件末尾添加下面的 Lean 命题来读取上界，手写模式使用 `Xeno.object_correct.1.1`。

```lean
example : Xeno.text.length ≤ Xeno.subject.codeBound := Xeno.object_correct.1
```

以下程序在 `let` 与 `return` 之间重复相同的条件语句。实测 1、5、10 次分别占 159、735、1,455 字节。该例中每多一次增加 144 字节。

```xeno
pub extern "C" fn chain(x: i64) -> i64 {
    let mut v = x;
    if x < 0 { v = v ^ 1; } else { v = v ^ 2; }
    return v;
}
```

该上界只覆盖 ELF 中的函数指令，不包括对象元数据、Lean 证明文本或检查时间。

## 执行途中栈空间上界

`StackBound` 对实际解码出的指令列表取任意前缀。如果这段前缀执行后仍有机器状态，当前栈的长度至多是初始栈长度加上 `subject.stackWords` 个 64 位字。初始栈已经包含调用者的返回地址。因而函数额外需要的栈空间至多为 **8 × subject.stackWords** 字节。

`performPushes` 逐条检查指令。只有 `PUSH RAX`、`PUSH RCX`、`PUSH RDX` 可以让栈增加一个字。所有跳转都向前，`runPushes` 按指令序列归纳，证明每条压栈指令至多贡献一次。`stackBound` 再把这个计数与实际解码结果相连，且证明 `subject.stackWords ≤ text.length`。这个保守上界计入了互斥分支和稍后弹出的栈槽，可能高于实际峰值。

[连续十次分支的测试](../tests/certificate_joins.rs)给上例加了后置条件 `ensures result == x;`。按上述计数，声明局部变量占一个字，十次分支共计三十个字，检查后置条件再占一个字。自动证书重放时可以追加以下检查。若使用手写证明，第一条命题的证明项改用 `Xeno.object_correct.1.2.1`。

```lean
example : Xeno.StackBound Xeno.subject Xeno.text := Xeno.object_correct.2.1
set_option maxRecDepth 8192 in
example : Xeno.subject.stackWords = 32 := by decide
```

## 检查器资源限制

证书生成仍受 256 个语句节点的路径深度预算、Lean 计算与递归预算、单次 30 秒检查和各 64 KiB 输出限制约束。达到限制时返回诊断。前端与源码到模型的对应、硬件和 ABI、调用者及物理栈空间等假设见[证书的可信基](certificates.md)。
