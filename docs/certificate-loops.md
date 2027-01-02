# 从循环不变式到真实回跳指令

[机器码证书](certificates.md)支持单个顶层循环。自动模式用总正确性验证器检查契约、算术和终止性，Lean 复核真实字节的语义。手写模式把这两部分一起交给 Lean。两种模式都不会在运行时限制迭代次数。

## 按批扣减的例子

[batch_remainder.xeno](../proof/examples/batch_remainder.xeno)从非负整数 `n` 开始反复扣去正整数 `size`，返回剩下的数量。

```xeno
pub extern "C" fn batch_remainder(n: i64, size: i64) -> i64
    requires n >= 0;
    requires size > 0;
    ensures result >= 0;
    ensures result < size;
    ensures result == n % size;
{
    let mut left = n;
    while left >= size
        invariant left >= 0;
        invariant left % size == n % size;
        decreases left;
    {
        left = left - size;
    }
    return left;
}
```

[手写证明](../proof/examples/batch_remainder.lean)先给出合法输入 `n = size = 1`。在所有合法输入下，减法只发生在 `left >= size` 时，结果非负且严格小于原值。利用非负整数的向零取余等于欧几里得余数，以及 `Int.emod_sub_cancel`，证明扣去一个整批后余数保持不变。退出时 `0 <= left < size`，此时 `left % size` 等于 `left`，结合第二条不变式得到精确后置条件。

用 Lean 4.19.0 在 Linux x86-64 上从仓库根目录构建、复核并独立重放手证。以下命令使用默认 Cargo 输出目录。

```sh
cargo build
out=$(mktemp -d)
src=proof/examples/batch_remainder.xeno
term=proof/examples/batch_remainder.lean
target/debug/xeno build "$src" --emit certified-obj --proof "$term" \
  --emit-lean "$out/Replay.lean" -o "$out/batch.o"
target/debug/xeno verify "$src" --object "$out/batch.o" --proof "$term"
lean -DwarningAsError=true "$out/Replay.lean"
objdump --disassemble=batch_remainder "$out/batch.o"
```

## 哪些循环可以发证

- 源文件只导出一个 Linux AMD64 System V 函数，至多六个整数参数并返回整数，形参及结果遵循[证书的类型限制](certificates.md)。循环度量仍为 `i64`。函数体依次是一个或多个整数局部声明、一个 `while` 和一个显式 `return`。后面的声明可以读取较早的局部。
- 循环有一条或多条 `invariant`，并有一条 `decreases`。循环体可以依次给可变局部赋值，允许多次写回同一位置。还可按条件选择更新。详见[多个局部的顺序更新](certificate-state.md)和[循环内分支](certificate-branches.md)。初始化、条件、更新、返回和规格都可使用[现有证书模型](certificates.md#支持范围与可信基)中的整数与布尔表达式。例如递增循环可写 `decreases high - cursor;`。
- 每次都先按顺序检查不变式，再检查条件。最后一次条件为假时仍检查不变式。度量只参与静态证明。改写这个条款也会使原目标文件的源码摘要过期。
- 多个循环、嵌套循环、循环内提前返回、函数级 `decreases`、外部调用和堆操作等都不在该循环证书的范围内。遇到不支持的形式会拒绝发证。

## 机器怎样执行循环

[AMD64 编码器](../src/backends/certified_amd64/amd64.rs)生成入口、循环、负位移回跳、出口。[Lean 循环模型](../proof/Loop.lean)从高层表达式独立计算候选边界。`Loop.decodeAt` 使用[指令解码器](../proof/Compiler.lean)消费三段指令，检查回跳的五个字节并拒绝未被覆盖的尾部或跨越边界的指令。各段内部仅允许向前跳转。设 `L` 为从循环头到回跳前的字节数，`D` 为 `E9` 后四个字节按小端读出的无符号整数。检查高位为一、每项都在字节范围内，且 `D + L + 5 = 2^32`。因此从回跳指令之后按有符号位移计算的目标正是循环头。

本例的实际偏移相对函数首字节。表中范围左闭右开。

| 区间 | 正常执行时的作用 |
| --- | --- |
| `[0x00, 0x64)` | 检查前置条件，计算初值并压入唯一局部槽 |
| `[0x64, 0x13a)` | 检查不变式与循环条件。`0x115` 的 `JZ` 在条件为假时跨过 36 字节到 `0x13f`，否则计算新值并写回原槽 |
| `[0x13a, 0x13f)` | `E9 25 FF FF FF` 从 `0x13f` 回退 219 字节到 `0x64` |
| `[0x13f, 0x1e4)` | 计算返回表达式，弹出局部槽，检查后置并返回 |

`Loop.turnCorrect` 证明一次循环头访问保持语义。守卫为真时，`Loop.changeCorrect` 保证下一轮的槽值、参数寄存器、返回地址和调用者栈与预期一致。守卫为假时，跳转跳过更新和回跳本身。若算术或检查失败，两层都观察到陷阱。

## 全称精化与有限步返回

`Loop.translation` 证明对任意输入、初始寄存器、返回地址、调用者栈和任意自然数 `n`，观察至多 `n` 次循环头后，高层和目标指令的结果一致。观察结果明确区分尚未完成、陷阱和正常返回。`n` 由定理全称量化，不写进机器码。

| 路径 | 如何检查终止性 | 独立 Lean 重放的结论 |
| --- | --- | --- |
| 自动 | [验证器](../src/backends/certified_amd64/mod.rs)调用 `Program::verify_total()`，由 Z3 检查初始度量和所有回边 | `Loop.Preserves` 包含实际解码等式、大小和栈上界、任意轮次的语义保持 |
| 手写 | 用户证明 `Loop.Meets`，由 `Loop.finishWithin` 归纳得到终止性 | `Loop.Certified` 还证明对任意满足前置的输入，机器有限步返回到原地址，恢复调用者栈并满足后置 |

手写目标要求前置可满足且可安全求值，合法入口下任意候选返回值的后置检查都安全。初始值必须建立 `Loop.Visit`，即不变式全部成立，度量安全求值且其有符号值等于某个自然数。`Loop.Progress` 对任意满足这些条件的循环头要求守卫有定义，退出时产生满足契约的结果，回跳时重新建立 `Loop.Visit` 且自然数严格变小。对任意大于当前度量的观察次数归纳，得到初始度量为 `r` 时最多访问 `r + 1` 次循环头。最后一次计入退出检查。`Loop.link` 把这个保证与机器精化组合。

在早期 Z3 5.5.0 实测中，自动模式可以证明本例的两个范围后置。加入精确余数条件与相应不变式后，一次自动验证在证明回边保持时超时并拒绝发证。手写路径无需调用 Z3。超时结果取决于环境，未用超时作为测试通过的条件。现在用 [Lean 证明过的余数等式](remainder-proof.md)重写符合条件的不变式，原有 24 个查询在相同预算内通过，自动与手证对象逐字节一致。

## 资源上界与复核

`Loop.headerFrame` 按可达循环头归纳。第一次访问和每次回跳后每个局部恰占一个 64 位字，调用者栈和返回地址保持原值。`Loop.StackBound` 对入口、每轮和退出段中的任意成功指令前缀，证明额外栈空间至多为 `8 × subject.stackWords` 字节。这个保守计数把三段的全部压栈指令各算一次，可能高于实际峰值。本例为 16 个字，即 128 字节，与迭代次数无关。

`Loop.byteBound` 证明循环体不含分支且有 `d` 个局部变量、`k` 次赋值时，函数字节数至多为 `21 + 3 × d + 8 × k + 28 × N`。本例化简为 `32 + 28 × N`。`N` 计入初始化、循环条件、更新和返回的表达式节点，另计每条前置、不变式和后置的表达式节点及条款本身。只供证明的度量不占指令。常数 32 包含局部值压栈、守卫测试和跳转、写回、回跳、释放栈槽、保存和恢复返回值及返回指令。

[公开接口测试](../tests/certificate_loops.rs)用两种方向的循环对照 C 调用。包括从 `INT64_MAX - 2` 递增到 `INT64_MAX` 和扣减 500,001 轮的情形。[复核脚本](../scripts/check-certificates.py)把全部手证的目标文件链接给[同一个 C 调用方](../proof/examples/linked.c)。实测精确余数例的 484 个字节在 Lean、ELF 目标文件和链接后的可执行文件中完全相同。将回跳位移改偏一个字节，目标文件核验和独立重放都拒绝。变异后的代码不会执行。

```sh
cargo test --locked --test certificate_loops
python3 scripts/check-certificates.py target/debug/xeno
```

通用定理可以脱离具体例子一起复核。三个定理实测都只依赖 `propext`、`Classical.choice` 和 `Quot.sound`。

```sh
{
  cat proof/Compiler.lean proof/Loop.lean
  printf '\nend Xeno\n'
  echo '#print axioms Xeno.Loop.translation'
  echo '#print axioms Xeno.Loop.finishWithin'
  echo '#print axioms Xeno.Loop.link'
} | lean -DwarningAsError=true --stdin
```

可信基沿用[单函数证书的边界](certificates.md#支持范围与可信基)。前端与源码到 Lean 模型的对应、ELF 构造和提取、Lean 工具链、模型与真实 AMD64 的对应、有效的返回地址和足够的物理栈空间仍是前提。自动模式另信任总正确性验证器和 Z3。链接字节对照是实测。没有证明链接器、装载器、硬件、实际耗时或其他执行后端的正确性。
