# 多个局部变量的循环证书

[advance_by.vela](../proof/examples/advance_by.vela) 接收有符号 64 位起点 `start` 与非负步数 `count`。当 `start ≤ INT64_MAX - count` 时，[手写 Lean 证明](../proof/examples/advance_by.lean)保证 Linux AMD64 System V 目标函数返回精确的 `start + count`，恢复调用者栈，并在最多 `count + 1` 次循环头访问内返回。这个上界包括最后一次退出检查。证明覆盖所有满足前置的输入，没有展开次数限制。

```vela
pub extern "C" fn advance_by(start: i64, count: i64) -> i64
    requires count >= 0;
    requires start <= 9223372036854775807 - count;
    ensures result == start + count;
{
    let mut consumed = 0;
    let mut remaining = count - consumed;
    while remaining > 0
        invariant 0 <= consumed && consumed <= count;
        invariant remaining == count - consumed;
        decreases remaining;
    {
        consumed = consumed + 1;
        remaining = count - consumed;
    }
    return start + consumed;
}
```

每轮先增加 `consumed`，再用新值计算 `remaining`。守卫为真时，两个不变式推出 `consumed < count`。于是加一不会溢出，减法产生非负结果，剩余量严格减少。退出时 `remaining = 0`，故 `consumed = count`。交换两条赋值会破坏第二个不变式，自动验证和原手证都会拒绝。

## 重放与对照

在仓库根目录运行。需要 Lean 4.19.0、Z3、GNU `objdump`、C 编译器与 Python 3。以下路径适用于默认 Cargo 目标目录。

```sh
cargo build --locked
vela=target/debug/vela
src=proof/examples/advance_by.vela
proof=proof/examples/advance_by.lean
out=$(mktemp -d)
"$vela" verify "$src" --total --emit-smt "$out/total.smt2"
z3 "$out/total.smt2"
"$vela" build "$src" --emit certified-obj -o "$out/advance_by.o" \
  --proof "$proof" --emit-lean "$out/Replay.lean"
"$vela" verify "$src" --object "$out/advance_by.o" --proof "$proof"
lean -DwarningAsError=true "$out/Replay.lean"
objdump --disassemble=advance_by --insn-width=16 "$out/advance_by.o"
cargo test --locked --test certificate_loops --test certificate_state -- --test-threads=2
python3 scripts/check-certificates.py "$vela"
```

| 路径 | 契约与终止性 | Lean 对实际指令的结论 |
| --- | --- | --- |
| 自动发证，构建和复核时都省略 `--proof` | [总正确性验证器](termination.md)调用 Z3。本例 18 条查询中，前置可满足性返回一次 `sat`，其余返回 17 次 `unsat` | `Loop.Preserves` 对任意观察次数给出执行等价性，并给出代码和栈上界 |
| 手写发证 | 在固定目标 `Loop.Meets subject` 上检查证明项，独立证明前置可满足、安全、功能正确性和终止性 | `Loop.Certified` 还给出合法输入上有限步返回、返回地址和调用者栈恢复、后置成立 |

手写路径无需调用 Z3，手证失败直接拒绝。两种路径都要求独立解码实际字节后与 Lean 编译结果完全一致。单独重放自动证书时，Lean 不会重做 Z3 的契约证明。

## 从源码顺序到实际栈槽

[循环模型](../proof/Loop.lean)用 `Locals.Values` 按声明顺序构造状态。一个局部仍是 `Word`，两个是 `Word × Word`，三个是 `(Word × Word) × Word`，依此类推。旧的[单槽余数手证](../proof/examples/batch_remainder.lean)可原样重放。`Locals.initial` 依次求值，每个初始化式都能读取之前的局部。`Locals.change` 在这里按顺序执行整组赋值，每个右侧读取刚更新的状态。

| Lean 定理 | 可复核的保证 |
| --- | --- |
| `Locals.distinct`、`Locals.writeView` | 不同局部名不共享槽位，单次赋值只改变目标名 |
| `Locals.writeAt`、`Locals.storesCorrect` | 所写槽位在局部帧内，实际写回与源状态一致，顺序更新中的求值失败对应机器陷阱 |
| `Locals.loadCorrect`、`Locals.releaseCorrect` | 初始化按序入栈，正常退出时释放整段局部帧 |
| `Loop.actualHeaderRegisters` | 对解码后的每个可达循环头，参数寄存器与 R10 保持原值，待跳过的字节数为零，局部帧下面仍是原返回地址和调用者栈 |
| `Loop.actualHeaderVisit` | 在手证和合法入口下，每个可达循环头的实际栈槽值满足源码不变式，度量可求值且非负 |
| `Loop.finishWithin`、`Loop.returnWithin` | 按自然数度量归纳，得到解码后的目标函数最多访问循环头 `初始度量 + 1` 次就正常返回 |

[独立重放测试](../tests/certificate_state.rs)提取本例的栈布局与度量。在循环头，栈顶依次是 `remaining`、`consumed`、返回地址和调用者栈。初始度量就是 RSI 中的 `count`，每次循环头访问的度量等于当时的 `remaining`。可通过下列命令单独审计通用定理的公理依赖。

```sh
{
  cat proof/Compiler.lean proof/Loop.lean
  printf '\nend Vela\n'
  for name in Locals.distinct Locals.writeView Locals.writeAt Locals.loadCorrect \
    Locals.storesCorrect Locals.releaseCorrect headerFrame actualHeaderRegisters \
    stackBound byteBound translation finishWithin returnWithin link actualHeaderVisit
  do
    echo "#print axioms Vela.Loop.$name"
  done
} | lean -DwarningAsError=true --stdin
```

上述 15 条定理的依赖均为 `propext`、`Classical.choice`、`Quot.sound` 的子集。

## 实测指令与资源

[链接脚本](../scripts/check-certificates.py)把全部手证例子和[同一个 C 调用者](../proof/examples/linked.c)链接。实测 `advance_by` 的 547 个字节在 Lean、ELF 目标文件和链接后可执行文件中逐字节一致。以下偏移从函数开头计。

| 偏移 | 动作 |
| --- | --- |
| `0x92` | 循环头，开始检查两条不变式 |
| `0x179` | 条件为假时跳到 `0x1c9` 的退出段 |
| `0x19d` | 把更新后的 `consumed` 写入 `[rsp+8]` |
| `0x1a8`、`0x1a9` | 暂存减法左操作数后，从 `[rsp+16]` 读取刚更新的 `consumed` |
| `0x1bc` | 将新的 `remaining` 写入 `[rsp]` |
| `0x1c4` | `E9 C9 FE FF FF` 从下一条指令的地址回退 311 字节至 `0x92` |
| `0x1e0`、`0x1e2`、`0x222` | 弹出两个局部，完成后置检查后返回 |

脚本把两条写指令分别改到另一个活动槽，再独立把读取偏移从 16 改成 8。三种改动都在目标文件核验与 Lean 重放中被拒绝，变异代码不会执行。[C 对照测试](../tests/certificate_loops.rs)还覆盖零轮、100,003 轮、精确到达 `INT64_MAX` 的情形，以及四个局部中含只读槽和重复写回的 400 组输入。

对 `d` 个局部和 `k` 条无分支循环体赋值，`Loop.byteBound` 证明函数长度至多是 `21 + 3 × d + 8 × k + 28 × N` 字节。`N` 统计初始值、守卫、赋值右侧和返回式的表达式节点，也统计前置、不变式和后置的条款及其表达式节点。只供证明的度量不生成指令。本例 `d = 2`、`k = 2`、`N = 47`，保守上界为 1,359 字节。

`Loop.stackBound` 证明额外栈空间至多为 `8 × subject.stackWords` 字节。该上界把入口、循环和退出段中的压栈指令各计一次，与迭代次数无关。本例保守上界为 16 个字，即 128 字节，循环头的常驻局部仅占 16 字节。

## 支持范围与可信基

- 每个目标文件只处理一个 `pub extern "C"` 函数，至多六个整数参数，返回整数，遵循[证书的类型限制](certificates.md)。循环路径支持一个或多个整数局部声明、一个带显式 `invariant` 和 `decreases` 的顶层 `while`，随后直接 `return`。局部可以只读，循环体接受对可变局部的顺序赋值，可重复写同一变量，也支持[按条件执行更新](certificate-branches.md)。
- 声明、`while`、循环体赋值、条件分支及 `return` 合计最多 256 条。该上限只约束源码规模。超出容量、超时、求解未知、证明不完整或工具缺失时拒绝发证。循环内声明、嵌套循环、多个循环、提前返回、函数级度量、调用和堆操作仍未建模。
- 沿用[单函数证书的可信基](certificates.md#支持范围与可信基)。仍需信任前端、IR 到 Lean 表达式的对应、ELF 构造和提取、Lean 工具链及机器模型与 AMD64 的对应。自动路径另信任总正确性验证器和 Z3。重放应使用可信的本地输入和工具链。
- 假设外部 C 调用遵守 ABI，返回地址有效，有足够的物理栈空间，执行期间代码和栈不受异步干扰。链接字节对照与 C 执行属于实测。定理不覆盖链接器、装载器、调用者、硬件、运行耗时或其他后端。
