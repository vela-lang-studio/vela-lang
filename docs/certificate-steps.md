# 循环证书中的动态指令数

[quota_grant](certificate-branches.md) 的手证给出合法输入上的返回上界。[指令计数定理](../proof/Steps.lean)把它换算成一次调用的资源上界。对任意非负 `i64` 请求量和额度，从函数的第一条指令开始，到返回给 C 调用者为止，模型中执行的指令数至多为 **`208 + 125 × requested`**。这个上界允许短路或提前结束带来的余量。

## 计数规则

循环证书的重放文件包含 `Loop.countObject subject text s n`。参数 `s` 是调用时的机器状态，`n` 是最多观察的循环头次数。结果包括与 `Loop.runObject` 相同的观察值和截至此时已执行的指令数。

- 使用同一组入口和循环段边界，从目标文件的实际字节独立解码。解码失败时结果为非法指令序列，计数为零。
- [单步关系](../proof/Compiler.lean)以 `skip` 记录前向跳转还要跨过的字节。只有 `skip = 0` 时才执行当前位置的指令并计一条。返回指令、条件跳转和引发陷阱的指令也各计一条。跳过的指令不计。
- 循环末尾的五字节 `E9` 由[循环解码器](../proof/Loop.lean)单独验证。确实回跳时计一条。守卫为假而跳入退出段时不计这条回跳。
- 当 `n = 0` 时，入口仍然执行。如果尚未停止，观察值为 `none`。正常返回、陷阱或非法状态一旦出现，增加观察次数也不会继续执行。

原有机器语义和目标文件不变。计数通过递归执行已解码的指令得到，没有插入运行时计数器。

## 定理与上界

| 定理 | 结论 |
| --- | --- |
| `Loop.countCorrect` | 对任意函数模型、字节列表、初始机器状态和观察次数，去掉计数后的结果与原 `Loop.runObject` 相同 |
| `Loop.countStable` | 一旦得出停止结果，额外观察任意多次，结果与执行条数都不变 |
| `Loop.countRunBound` | 只有前向跳转的指令段至多执行该段的静态指令条数 |
| `Loop.countTurnBound`、`Loop.countVisitsBound` | 一次循环头访问至多执行一个循环段。只有回跳时计入 `E9`，退出段整次调用中至多执行一次 |
| `Loop.countBound` | 解码成功后，对任意初始状态和观察次数给出指令数上界 |
| `Loop.returnWithCount` | 将手证、初始度量和计数结合，在合法输入上给出正常返回、调用者栈恢复、后置条件成立和指令数上界 |

设入口、循环段和退出段的静态指令条数分别为 `E`、`C`、`X`，其中 `C` 不含单独解码的回跳。对任意 `n`，上界为 `E + n × (C + 1) + X`。当初始自然数度量为 `r` 时，手证保证最多访问 `r + 1` 次循环头，最后一次用于退出检查。

[具体定理](../proof/examples/quota_steps.lean)用 Lean 核对 `quota_grant` 的 `E = 28`、`C = 124`、`X = 55`，再从初始状态和度量等式推出 `r = requested`。于是观察上界为 `83 + 125 × n`，完整调用上界为 `208 + 125 × requested`。所有上界都在 Lean 自然数上运算，不受 64 位计数器溢出的影响。

## 独立复核

需要 Lean 4.19.0 和仓库的 Rust 工具链。下列命令从仓库根目录运行。先按原有契约路径生成证书，再把具体计数定理追加到重放文件的副本。传给 `--proof` 的仍是原契约证明项。

```sh
cargo build --locked
xeno=target/debug/xeno
src=proof/examples/quota_grant.xeno
proof=proof/examples/quota_grant.lean
out=$(mktemp -d)
"$xeno" build "$src" --emit certified-obj -o "$out/quota_grant.o" \
  --proof "$proof" --emit-lean "$out/Replay.lean"
"$xeno" verify "$src" --object "$out/quota_grant.o" --proof "$proof"
cat "$out/Replay.lean" proof/examples/quota_steps.lean > "$out/QuotaBound.lean"
lean -DwarningAsError=true "$out/QuotaBound.lean"
```

发证时依序核对 `Xeno.object_correct` 及 `Xeno.Loop` 下的 `countCorrect`、`countBound`、`returnWithCount`、`countStable` 五份公理清单。漏报、重复报告、额外公理及意外输出都会使检查失败。独立复核测试还检查特定例子的 `quotaBound`。实测这些定理只依赖 `propext`、`Classical.choice`、`Quot.sound`。另外可运行 `cargo test --locked --test certificate_steps` 复核自动与手写两种证书。自动模式的安全和终止性依赖 Z3，其 Lean 重放提供任意观察次数上的计数正确性和上界。完整调用的 Lean 计数定理使用 `Loop.Certified`，需要手证。

## 与链接后的程序对照

[重放测试](../tests/certificate_steps.rs)通过 `by decide` 检查下列具体计数。前两列是输入，观察次数由重放者选择。真实程序无需传入观察次数。另在 Linux x86-64 用 GDB 单步执行四个合法调用，从函数入口计到 `ret`，四组结果都与 Lean 相同。

| 请求量 | 额度 | 观察次数 | 观察结果 | Lean 指令数 | GDB 单步数 |
| ---: | ---: | ---: | --- | ---: | ---: |
| −1 | 0 | 0 | 入口陷阱 | 12 | 未执行 |
| 3 | 1 | 0 | 已完成入口 | 26 | 未单测 |
| 3 | 1 | 1 | 已完成第一次回跳 | 139 | 未单测 |
| 0 | 0 | 1 | 返回 0 | 140 | 140 |
| 1 | 2 | 2 | 返回 1 | 266 | 266 |
| 1 | 0 | 2 | 返回 0 | 232 | 232 |
| 3 | 1 | 4 | 返回 1 | 345 | 345 |

在临时重放文件里分别移除回跳的计数、将所有被跳过的指令也计入，Lean 都判定上述计数等式为假。两种改动都可能保持原返回值，因此还需要针对计数本身的检查。

以下可选实验沿用上文的 `out`，需要 `cc` 和允许本地调试的 GDB。855 是本例经[链接字节对照](certificate-branches.md)确认的函数长度。1,024 是本次调试防止意外超长单步的保护值，不参与上界定理。

```sh
cat > "$out/caller.c" <<'C'
#include <stdint.h>
extern int64_t quota_grant(int64_t, int64_t);
int main(void) {
    const int64_t inputs[][2] = {{0, 0}, {1, 2}, {1, 0}, {3, 1}};
    for (int i = 0; i < 4; ++i) {
        int64_t r = inputs[i][0], c = inputs[i][1];
        if (quota_grant(r, c) != (r < c ? r : c)) return 1;
    }
    return 0;
}
C
cc -std=c11 -O1 "$out/caller.c" "$out/quota_grant.o" -o "$out/caller"
"$out/caller"
cat > "$out/Count.gdb" <<'GDB'
set pagination off
set confirm off
set debuginfod enabled off
set disable-randomization off
break *quota_grant
run
set $cases = 4
while $cases > 0
  set $base = $pc
  set $steps = 0
  set $request = $rdi
  set $capacity = $rsi
  while $pc >= $base && $pc < $base + 855 && $steps < 1024
    stepi
    set $steps = $steps + 1
  end
  printf "observed %ld %ld %d %ld\n", $request, $capacity, $steps, $rax
  set $cases = $cases - 1
  continue
end
GDB
gdb -q -nx -batch -x "$out/Count.gdb" "$out/caller" > "$out/gdb.log" 2>&1
grep '^observed ' "$out/gdb.log"
```

每行依次显示请求量、额度、指令数和返回值。这里计量的是架构指令条数。CPU 周期、实际耗时、缓存、推测执行、调试器开销和外部调用者不在证明范围内。模型仍沿用[单函数证书的可信基](certificates.md#支持范围与可信基)，依赖解码与机器行为的对应、有效返回地址、足够物理栈空间和遵守 ABI 的调用者。GDB 实测仅用于复核这四条具体路径。
