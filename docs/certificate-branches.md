# 循环内的分支与机器码证书

[quota_grant.xeno](../proof/examples/quota_grant.xeno) 按请求逐个分配名额，额度用完时提前结束分配。对任意非负 `i64` 参数，[手写 Lean 证明](../proof/examples/quota_grant.lean)和[独立重放测试](../tests/certificate_state.rs)证明目标函数在最多 `requested + 1` 次循环头访问内返回 `min(requested, capacity)`。最后一次访问计入退出检查，机器码没有迭代次数限制。

```xeno
pub extern "C" fn quota_grant(requested: i64, capacity: i64) -> i64
    requires requested >= 0;
    requires capacity >= 0;
    ensures result <= requested;
    ensures result <= capacity;
    ensures result == requested || result == capacity;
{
    let mut granted = 0;
    let mut pending = requested;
    while pending > 0
        invariant 0 <= granted && granted <= capacity;
        invariant granted <= requested;
        invariant 0 <= pending;
        invariant granted == capacity || pending == requested - granted;
        decreases pending;
    {
        if granted < capacity {
            granted = granted + 1;
            pending = requested - granted;
        } else {
            pending = 0;
        }
    }
    return granted;
}
```

## 两条路径怎样保证结果

循环头处，已分配量 `granted` 不超过请求量和额度。只要还有额度，待处理量 `pending` 就等于请求量减去已分配量。循环体只有在 `pending > 0` 时执行。

- 额度未满时，`granted < capacity` 且 `granted < requested`。加一不会溢出。第二条赋值读取新值，得到非负且比原来小一的待处理量。
- 额度已满时，`granted = capacity`。待处理量从正数直接降到零，已分配量不变。

两条分支都重新建立循环不变式并严格降低自然数度量。退出时 `pending = 0`，所以已分配量恰为请求量或额度，结合两个上界得到最小值。重放测试从 `Loop.returnWithin` 提取实际返回值、原返回地址与调用者栈，按初始参数恢复访问上界，再把三条后置条件化成上述最小值等式。

## 哪些循环可以发证

沿用[多局部循环证书](certificate-state.md)的前置声明、单个顶层 `while`、显式 `invariant` 与 `decreases`、循环后直接 `return`。本轮扩大循环体，允许对已声明的可变整数局部顺序赋值，允许包含这些赋值和进一步分支的 `if/else`，可以省略 `else`。函数导出到 Linux AMD64 System V，至多六个整数参数，返回整数，遵循[证书的类型限制](certificates.md)。

[检查器](../src/backends/certified_amd64/mod.rs)把外层声明、`while`、`return`、全部分支节点及两臂中的所有语句计入同一个 256 条语句上限。源码规模限制与运行轮次无关。一个恰好 256 条语句的回归样例把 251 次原位赋值分到两臂，另有一次递减、声明、循环、分支和返回。该例曾在 `object_correct` 的字节核对处触及 Lean 的递归深度。将这一步的局部深度预算从 8,192 调至 16,384 后验证成功，257 条的负例仍在前端被拒绝。规模在限额内也可能受 30 秒时限、递归或其他资源约束。循环内局部声明、提前返回、嵌套循环、`assert`、调用、堆操作和函数级度量仍会被拒绝。

## 控制流如何绑定实际指令

[循环模型](../proof/Loop.lean)的 `Locals.Stores` 有结束、赋值和条件三种节点。条件节点各保存一份真分支、假分支与共同后继。条件在当前槽值上求值，选中分支按顺序执行，结果传给共同后继。条件或选中的赋值发生陷阱时，后续路径不再执行。

[AMD64 发射器](../src/backends/certified_amd64/amd64.rs)复用前向分支编码。真分支末尾跳过假分支，两臂共享一份后续代码。`Locals.Established.past` 证明这条跳转保持真分支的结果。`Locals.storesCorrect` 按更新结构做归纳，证明机器在共同后继处使用正确的栈槽，或与源码一致地陷阱。该性质经 `Loop.turnCorrect`、`Loop.translation` 和 `Loop.link` 组合到实际字节上的保证。`Loop.actualHeaderVisit` 证明每次到达循环头时，真实槽值都满足不变式且度量有定义、非负。

| 函数内偏移 | 实测指令效果 |
| --- | --- |
| `0x6f` | 进入循环头，检查不变式 |
| `0x1f8` | `pending` 为零时跳到 `0x28f` 的退出段 |
| `0x228` | 额度已满时跳到 `0x278` 的假分支 |
| `0x24c`、`0x258`、`0x26b` | 向 `[rsp+8]` 写入新分配量，暂存操作数后通过 `[rsp+16]` 读取它，再向 `[rsp]` 写入待处理量 |
| `0x273` | 真分支跳过假分支，落到 `0x28a` |
| `0x282` | 假分支把 `[rsp]` 清零 |
| `0x28a` | 两臂共用 `E9 E0 FD FF FF`，从下一条指令地址回退 544 字节至 `0x6f` |
| `0x356` | 返回 C 调用者 |

`Loop.byteBound` 给出长度上界 `21 + 3d + 8k + 14b + 28N` 字节。其中 `d` 为局部声明数，`k` 为赋值数，`b` 为循环体内的 `if` 数。每个分支的 14 字节包括测试、条件跳转和无条件跳转。`N` 计入初始化、循环守卫、分支条件、赋值右侧和返回式的表达式节点，还计入前置、不变式、后置的条款和表达式节点。两臂和后继各计一次，证明用的度量不发射指令。

本例 `d = 2`、`k = 3`、`b = 1`、`N = 69`，长度上界为 1,997 字节，实测为 855 字节。`Loop.stackBound` 的额外栈上界按入口、每轮和退出段的所有压栈指令各算一次，为 19 个字，即 152 字节。两种上界都与实际迭代次数无关。

另用 `left = n`、`tag = seed` 两个局部，在 `left > 0` 的循环体里重复 `if seed > left { tag = tag ^ left; } else { tag = tag ^ seed; }`，最后统一执行 `left = left - 1;`。该样本要求 `n >= 0`，维持 `left >= 0`，以 `left` 为度量并返回 `tag`。实测 1、8、16 个连续分支分别生成 332、1,116、2,012 字节，每多一条分支增加 112 字节。

在这些语义上还可以证明[实际执行的指令数](certificate-steps.md)。只统计走过的分支与真实回跳，完整合法调用至多执行 `208 + 125 × requested` 条模型指令。

## 复核

在仓库根目录运行，需要 Lean 4.19.0、Z3、GNU `objdump`、Python 3 和 C 编译器。手证路径无需 Z3。

```sh
cargo build --locked
xeno=target/debug/xeno
src=proof/examples/quota_grant.xeno
proof=proof/examples/quota_grant.lean
out=$(mktemp -d)
"$xeno" verify "$src" --total --emit-smt "$out/total.smt2"
z3 "$out/total.smt2"
"$xeno" build "$src" --emit certified-obj -o "$out/manual.o" \
  --proof "$proof" --emit-lean "$out/Replay.lean"
"$xeno" verify "$src" --object "$out/manual.o" --proof "$proof"
lean -DwarningAsError=true "$out/Replay.lean"
"$xeno" build "$src" --emit certified-obj -o "$out/auto.o"
cmp "$out/manual.o" "$out/auto.o"
objdump --disassemble=quota_grant --insn-width=16 "$out/manual.o"
cargo test --locked --test certificate_loops --test certificate_state -- --test-threads=2
python3 scripts/check-certificates.py "$xeno"
```

自动模式要求总正确性验证通过。实测 19 条查询中前置可满足性为一次 `sat`，其余为 18 次 `unsat`。独立 Lean 重放自动证书只得到 `Loop.Preserves`，包含翻译正确性、栈和字节上界。手写模式在固定目标 `Loop.Meets subject` 上验收证明项，得到 `Loop.Certified`，包含合法输入上的终止性和功能契约。手证失败直接拒绝发证。实测自动和手证的两个 ELF 文件逐字节一致。

- [C 调用测试](../tests/certificate_loops.rs)对照 4,099 组请求和额度，另用三槽、嵌套条件、省略 `else` 和共同后继核对 1,280 组输入。
- [拒绝测试](../tests/certificate_state.rs)将真分支的加一改成加二，或让假分支不减少待处理量。自动模式分别给出溢出和度量未下降的反例，两次重用原手证都失败。两臂累计 257 条语句、分支内声明和提前返回也会被拒绝。
- [链接脚本](../scripts/check-certificates.py)把全部手证函数链接到[同一个 C 调用者](../proof/examples/linked.c)，按符号逐字节对照 Lean、ELF 和链接后的代码。脚本将 `0x228` 的目标改成 `0x28a`，让额度已满时跳过清零。另一次把 `0x273` 的目标改成 `0x278`，让真分支再执行假分支。脚本用 GNU objdump 检查两种变异前后都跳到当前函数内的合法指令边界，均由 ELF 核验和独立 Lean 重放拒绝。变异代码不会执行。

可信基沿用[单函数证书](certificates.md#支持范围与可信基)。仍假设前端和源码到模型的对应、ELF 构造与提取、Lean 工具链、机器模型和真实 AMD64 的对应可靠。自动契约另依赖验证器和 Z3。C 调用者必须遵守 ABI，提供有效返回地址和足够的物理栈空间。链接器、调用者、装载器与硬件没有得到形式化验证。循环头访问上界不表示实际耗时。
