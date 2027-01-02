# 用机器码证书核对无符号整数

[cap_size](../proof/examples/cap_size.xeno) 返回请求量和容量中较小的值。它接受任意两个 `uint64_t`，包括高位为 1 的输入。[手写证明](../proof/examples/cap_size.lean)把三条后置条件合成 `result = min(request, capacity)`。当 `request = 2⁶³`、`capacity = 1` 时，结果必须为 1。

[window_end](../proof/examples/window_end.xeno) 计算从 `offset` 开始、包含 `pairs` 个双字节单元的区间末端，再减去 `trim`。它把乘法留在函数体，把等价的移位写在规格中。

```xeno
pub extern "C" fn window_end(offset:u64, pairs:u64, trim:u64) -> u64
    requires pairs <= u64(0x7fff_ffff_ffff_ffff);
    requires offset <= u64(0xffff_ffff_ffff_ffff) - pairs * u64(2);
    requires trim <= offset;
    ensures result == (offset - trim) + (pairs << 1);
{
    return offset + pairs * u64(2) - trim;
}
```

[手写证明](../proof/examples/window_end.lean)先给出满足约束的全零输入。对任意输入，第一条前置条件保护第二条中的乘法，第二条保护函数体的加法，第三条保护函数体和规格的减法。在这些条件下，左移一位不会丢失高位，两个求值顺序给出相同的数学值。前置条件按顺序短路，后置条件自身的安全性对所有候选结果成立。

## 独立重放

在 Linux x86-64 仓库根目录运行。手写模式使用 Lean 4.19.0 及其自带库。下列脚本中的自动构建和集成测试还需要 Z3。反汇编和链接检查使用 GNU binutils、C 编译器和 Python 3。

```sh
set -e
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
out=$(mktemp -d)
for name in cap_size window_end
do
  src="proof/examples/$name.xeno"
  proof="proof/examples/$name.lean"
  "$xeno" build "$src" --emit certified-obj -o "$out/$name.o" \
    --proof "$proof" --emit-lean "$out/$name.lean"
  "$xeno" verify "$src" --object "$out/$name.o" --proof "$proof"
  cat "$out/$name.lean" "proof/examples/${name}_scope.lean" > "$out/Scope.lean"
  lean -DwarningAsError=true "$out/Scope.lean"
  objdump -d -Mintel "$out/$name.o"
  readelf -r "$out/$name.o"
  "$xeno" build "$src" --emit certified-obj -o "$out/$name-auto.o"
  cmp "$out/$name.o" "$out/$name-auto.o"
done
cargo test --locked --test certificate_unsigned
python3 scripts/check-certificates.py "$xeno"
```

两份手证在 `PATH` 只含 Lean 的条件下均可构建和复核。手写模式的 `object_correct` 证明 `Certified subject text`，把契约、终止返回和字节执行联系起来。自动模式另用 `verify_total()` 和 Z3 检查契约，Lean 中保留 `Preserves subject text`，覆盖正常返回、陷阱、代码长度和执行中的额外栈上界。两种模式生成的对应 ELF 完全一致，均无重定位项。`verify --object` 重新核对当前源文件和整个 ELF，独立 Lean 重放只检查重放文件中的程序和指令字节。

## 有符号和无符号如何共存

[反射器](../src/backends/certified_amd64/mod.rs)和[编码器](../src/backends/certified_amd64/amd64.rs)分别读取已定型的左操作数。比较表达式返回 `bool`，移位量是 `i64`，两者都不能决定数据的符号解释。`u64` 字面量把 IR 中存放的 64 位原样转成自然数，反射为 `BitVec.ofNat 64`。机器按小端序读取同一组位。[Lean 模型](../proof/Compiler.lean)用 `Word = BitVec 64` 表示寄存器，分别用 `toNat` 和 `toInt` 给出无符号和有符号规格。

| 操作 | `u64` 规格 | AMD64 路径与证明 |
| --- | --- | --- |
| `==`、`!=` | 位模式相等或不同 | `sameBits` 证明两种解释的相等关系一致，共用零标志 ZF |
| `<`、`<=`、`>`、`>=` | 自然数顺序 | `CMP` 产生借位 CF 和 ZF，`CMOVB/BE/A/AE` 按这两个标志选值。`unsignedComparison` 证明四种条件 |
| `+`、`-`、一元 `-` | 和必须小于 2⁶⁴，减数不得大于被减数，取负只有零安全 | `ADD/SUB` 同时写 CF 和 OF。无符号使用 `JAE` 在 CF 清零时跳过 `UD2`，有符号使用 `JNO` 检查 OF |
| `*` | 积必须小于 2⁶⁴ | `MUL R11` 写 `RDX:RAX`，高字非零时置 CF。`productFits` 证明高字判据，`unsignedArithmetic` 证明三种运算的正常值与陷阱 |
| `/`、`%` | 除数必须非零，按自然数求商或余数 | `XOR EDX,EDX` 后执行 `DIV R11`。模型按完整 128 位被除数检查商溢出。高字为零时证明商一定装入 64 位 |
| `<<`、`>>` | 计数在 0 到 63 之间，左移截断，右移补零 | 检查完整计数后使用 `SHL/SHR`，保存和恢复 `RCX`。有符号右移使用 `SAR` |
| `&`、`\|`、`^`、`~` | 按位计算 | 沿用位运算证明，取反与全 1 字做异或 |

乘法和除余都先保存 `RDX`，再恢复第三个参数。求余时先把余数从 `RDX` 送到 `RAX`。`POP RDX` 保留乘法结果的标志。模型只依赖对应检查实际读取的标志，`MUL` 未定义的零和符号标志、`DIV` 未定义的标志不作为分支依据。

## 独立反证与机器对照

[比较反证](../proof/examples/cap_size_scope.lean)和[算术反证](../proof/examples/window_end_scope.lean)不引用手写的 `user_contract`。前四项先用 `rfl` 证明替换后的字节仍能解码成指定函数，再证明该函数不满足 `Meets`。偏移从函数首字节开始，按十进制计。令 `H = 2⁶³`、`M = 2⁶⁴ − 1`。

| 改动 | 反例参数 | 后果 |
| --- | --- | --- |
| `cap_size` 偏移 32，`CMOVA` 改 `CMOVG` | `(H, 1)` | 函数体算出 `H`，超过容量，后置检查失败 |
| `cap_size` 偏移 89，`CMOVBE` 改 `CMOVLE` | `(1, H)` | 把正确结果判成违反后置条件 |
| `window_end` 偏移 214，加法改用 `JNO` | `(H−1, 1, 0)` | 拒绝跨过符号位的合法加法 |
| `window_end` 偏移 229，减法改用 `JNO` | `(H, 0, 1)` | 拒绝跨过符号位的合法减法 |
| 删除第一条前置条件 | `(0, H, 0)` | 第二条前置条件中的乘法溢出 |
| 删除第二条前置条件 | `(M, 1, 0)` | 函数体的加法溢出 |
| 删除第三条前置条件 | `(0, 0, 1)` | 函数体的减法下溢 |

[链接检查](../scripts/check-certificates.py)对照 Lean 字节、ELF 对象和最终 C 程序中的符号。它分别修改上述四处指令、`window_end` 的乘积上限常量和 `RDX` 恢复指令，同时要求 `verify --object` 和独立重放拒绝改动。[C 调用者](../proof/examples/linked.c)在零附近、跨过 `H`、接近 `M` 的三段各取 256 个数，两两比较 589,824 次。对每个起始偏移另取 256 组长度和裁剪量，分别检查小长度和接近最大长度的计算，共 393,216 次。

| 例子 | 三处一致的指令字节 | Lean 代码上界 | Lean 额外栈上界 | 六次合法调用中的实测栈峰值 |
| --- | ---: | ---: | ---: | ---: |
| `cap_size` | 300 | 847 字节 | 6 个字，共 48 字节 | 8 字节 |
| `window_end` | 342 | 959 字节 | 15 个字，共 120 字节 | 24 字节 |

Lean 保守计入所有压栈，对任意成功执行的指令前缀给出上界。GDB 实测从函数入口的 `RSP` 算起。`cap_size(H, 1)` 和 `cap_size(1, H)` 的 OF 都是 1，CF 分别为 0 和 1，两次都返回 1。`window_end(H−1, 1, 1)` 的加法和 `window_end(H, 0, 1)` 的减法都产生 `CF = 0, OF = 1`，分别返回 `H` 和 `H−1`。另把后三组反例输入送入保留原契约的函数，分别在偏移 `0x2e`、`0x85` 和 `0xae` 命中 `UD2`。

<details>
<summary>用 GDB 复核六次返回和三次前置条件陷阱</summary>

沿用前面的 `out`。需要支持 Python 的 GDB，运行环境须允许本地调试。脚本逐条检查栈深、返回地址、部分寄存器和标志。300 步仅用作本次调试的防超时限制。实测步数不构成一般运行时间结论。

```sh
cat > "$out/probe.c" <<'C'
#include <stdint.h>
extern uint64_t cap_size(uint64_t, uint64_t);
extern uint64_t window_end(uint64_t, uint64_t, uint64_t);
int main(int argc, char **argv) {
    uint64_t hi = UINT64_C(1)<<63;
    if (argc == 2) {
        switch (argv[1][0]) {
            case 'a': window_end(0,hi,0); break;
            case 'b': window_end(UINT64_MAX,1,0); break;
            case 'c': window_end(0,0,1); break;
        }
        return 7;
    }
    if (cap_size(hi,1)!=1) return 1;
    if (cap_size(1,hi)!=1) return 2;
    if (cap_size(UINT64_MAX,UINT64_MAX)!=UINT64_MAX) return 3;
    if (window_end(INT64_MAX,1,1)!=hi) return 4;
    if (window_end(hi,0,1)!=INT64_MAX) return 5;
    if (window_end(1,INT64_MAX,1)!=UINT64_MAX-1) return 6;
    return 0;
}
C
cc -std=c11 -Wall -Wextra -Werror -O2 -fPIE -pie "$out/probe.c" "$out/cap_size.o" "$out/window_end.o" -o "$out/probe"
cat > "$out/probe.gdb" <<'GDB'
set pagination off
set confirm off
set disable-randomization off
break cap_size
break window_end
run
python
import gdb
def reg(name):
    return int(gdb.parse_and_eval("(unsigned long long)$" + name))
def stack(d=0):
    return int(gdb.parse_and_eval(f"*(unsigned long long*)($rsp+{d})"))
def flags():
    f=int(gdb.parse_and_eval("$eflags"))
    return f&1, (f >> 6)&1, (f >> 11)&1
hi = 1<<63
for x,y in [(hi,1),(1,hi),(2*hi-1,2*hi-1)]:
    base, start = reg('rip'), reg('rsp')
    ret, peak, cmov = stack(), 0, None
    assert start % 16 == 8 and reg('rdi') == x and reg('rsi') == y
    for step in range(300):
        pos, depth = reg('rip') - base, start - reg('rsp')
        assert 0 <= depth <= 6*8
        peak = max(peak,depth)
        if pos == 0x1e:
            cmov = flags()
            assert cmov[:2] == (int(x<y), int(x==y))
        if pos == 0x12b:
            assert depth == 0 and stack()==ret and reg('rax')==min(x,y)
        gdb.execute('stepi',to_string=True)
        if pos == 0x12b:
            assert reg('rip') == ret and reg('rsp')==start+8
            break
    assert cmov is not None and pos == 0x12b
    print('cap',x,y,'CF,ZF,OF',cmov,'peak bytes',peak,'instructions',step+1,'return',reg('rax'))
    gdb.execute('continue',to_string=True)
for x,y,z in [(hi-1,1,1),(hi,0,1),(1,hi-1,1)]:
    base, start = reg('rip'), reg('rsp')
    ret, peak, seen = stack(), 0, []
    assert start%16 == 8 and reg('rdi') == x and reg('rsi') == y and reg('rdx') == z
    for step in range(300):
        pos, depth = reg('rip') - base, start - reg('rsp')
        assert 0 <= depth <= 15*8
        peak = max(peak,depth)
        if pos == 0xca:
            assert reg('rdx') == 0 and reg('rax') == 2*y and stack()==z
        if pos in [0xcb,0xd6,0xe5]:
            assert reg('rdx') == z and flags()[0] == 0
            seen.append((hex(pos),flags()[0],flags()[2]))
        if pos == 0x155:
            assert depth == 0 and stack()==ret and reg('rax')==x+2*y-z
        gdb.execute('stepi',to_string=True)
        if pos == 0x155:
            assert reg('rip') == ret and reg('rsp')==start+8
            break
    assert len(seen)==3 and pos==0x155
    assert [f[2] for f in seen] == [0, int(x==hi-1), int(x==hi)]
    print('window',x,y,z,'pc,CF,OF',seen,'peak bytes',peak,'instructions',step+1,'return',reg('rax'))
    gdb.execute('continue',to_string=True)
gdb.execute('delete breakpoints', to_string=True)
for arg, pc in [('a', 0x2e),('b', 0x85),('c', 0xae)]:
    gdb.execute('run ' + arg, to_string=True)
    start = int(gdb.parse_and_eval('(unsigned long long)&window_end'))
    assert reg('rip')-start == pc and int(gdb.parse_and_eval('$_siginfo.si_signo')) == 4
    assert bytes(gdb.selected_inferior().read_memory(reg('rip'),2)) == b'\x0f\x0b'
    print('trap', arg, hex(pc))
end
quit
GDB
gdb -q --nx -batch -x "$out/probe.gdb" "$out/probe" > "$out/probe.log" 2>&1 || { tail -16 "$out/probe.log"; exit 1; }
grep -E '^(window |cap |trap |.*exited)' "$out/probe.log"
```

</details>

## 适用范围与可信基

- Linux AMD64 System V 的 `pub extern "C" fn` 入口与本地辅助函数各自接收零至六个整数，返回一个整数。参数、结果、局部和契约都可使用[八种定宽整数](integers.md)。函数签名不限制内部整数类型。操作数须按语言规则匹配，跨类型计算要做[显式受检转换](certificate-widths.md)。即使两个签名产生相同的指令，源码变化仍会使旧对象失效。
- 普通分支和[调用前缀](certificate-prefix.md)可读写布尔和整数局部变量。支持一次[同文件辅助调用](certificate-calls.md)，可在[调用返回后继续计算](certificate-resume.md)。另一种形态是带不变式的单个顶层循环。循环局部可以混合不同宽度和符号的整数，`decreases` 度量仍须为 `i64`。[公开测试](../tests/certificate_unsigned.rs)用有符号计数器控制无符号右移，核对[循环计数](certificate-steps.md)四项定理的公理清单并实际调用 128 次。自动模式的终止证明依赖 Z3。
- `u64(0xff)` 是完整的无符号字面量。若 `x` 是 `u64`，`u64(i64(x))` 在 `x ≥ 2⁶³` 时由内层转换触发溢出，外层类型相同也不能免去这条证明义务。布尔跨 ABI、堆和聚合值、外部导入、递归、循环与调用混用、函数级 `decreases`、`old` 和 `modifies` 仍然拒绝。
- `check_signature` 检查整数参数与结果，`supports_scalar` 接受整数或布尔表达式。机器码生成和 Lean 解码分别实现。`Bin.flags` 统一建模加减与比较产生的标志，源级无符号运算在自然数上定义。两份 `u64` 示例的指令保持不变。
- 沿用[机器码证书的可信基](certificates.md)。信任前端、类型和反射、ELF 构造与提取、Lean 工具链、机器模型与真实指令的对应。两份 `object_correct` 实测依赖 `propext`、`Classical.choice` 和 `Quot.sound`，七份反证只依赖 `propext`。假设调用方遵守 ABI，有有效返回地址、足够栈空间和稳定的代码。链接器、装载器、硬件与 C 调用方均未得到形式化证明。模型观察陷阱，不承诺具体操作系统信号。

## 相同指令下的不同签名

独立复验把 `pub extern "C" fn same(x:i64)->i64 {return x;}` 的形参和返回值同时改成 `u64`。两者在本版生成相同的四个字节 `48 89 f8 c3` 与相同的 Lean 文件。恒等操作仅返回一整个机器字，无需决定符号解释。目标文件中的源码摘要不同。交叉提供旧对象时，`verify --object` 双向均拒绝。[回归测试](../tests/certificate_unsigned.rs)保留了交叉拒绝的要求，允许后续编码变化。单独重放 Lean 不能代替 C 声明检查，源类型和 `subject` 的对应仍依赖前端与反射器。
