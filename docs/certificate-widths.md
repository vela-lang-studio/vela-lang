# 定宽整数的 AMD64 机器码证书

[大端字节组合](../proof/examples/be16.xeno)把两个 `uint8_t` 拼成一个 `uint16_t`。这里先把高字节扩成 16 位，左移 8 位才有定义。把移位留在 `u8` 上，即使输入为零，移位量也会越界。

```xeno
pub extern "C" fn be16(hi:u8, lo:u8) -> u16
    ensures result >> 8 == u16(hi);
    ensures (result & u16(255)) == u16(lo);
{
    return (u16(hi) << 8) | u16(lo);
}
```

[手写证明](../proof/examples/be16.lean)分别核对高低两个字节。[附加定理](../proof/examples/be16_scope.lean) `be16Packed` 进一步量化全部原始寄存器位、初始暂存寄存器、返回地址和调用者栈。设 `A` 和 `B` 是入口 `RDI` 和 `RSI` 的自然数解释，最终返回字为 `256 × (A mod 256) + (B mod 256)`。例如两个低字节 `0x81` 和 `0xea` 给出 `0x81ea`。

## 重放

在 Linux x86-64 仓库根目录运行，需要 Rust、Lean 4.19.0 和自带库。自动检查另需 Z3。链接和字节对照需要 C 编译器、GNU binutils 和 Python 3。每次构建使用新证书文件。

```sh
set -e
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
out=$(mktemp -d)
for name in be16 checked_octet field_sum wide_echo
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
cargo test --locked --test certificate_widths
python3 scripts/check-certificates.py "$xeno"
```

[链接脚本](../scripts/check-certificates.py)用 [C 调用者](../proof/examples/linked.c)执行所有示例，核对 Lean 中的 `text`、ELF 对象和链接后可执行文件中的同名符号。四组手写和自动对象分别逐字节一致，没有重定位项。手写路径中的 `object_correct` 是 `Certified` 或 `Calls.Certified`，覆盖契约与字节执行。自动路径先用 Z3 对有类型 IR 做总正确性检查，独立 Lean 文件证明 `Preserves` 或 `Calls.Preserves`。单独运行 Lean 检查文件内的程序与字节。要绑定磁盘上的源码和整个目标文件，仍要执行 `verify --object`。

## 投影和转换

[AMD64 psABI 对整数参数和返回值的说明](https://gitlab.com/x86-psABIs/x86-64-ABI/-/tree/master)明确了超出声明位宽的寄存器高位没有指定值。证书允许零至六个[整数参数](integers.md)和一个整数返回值。每个位置可以独立使用 `i8`、`u8`、`i16`、`u16`、`i32`、`u32`、`i64` 或 `u64`。同样的规则适用于本地辅助函数。签名无需列出函数体和契约内部使用的所有整数类型。

[Lean 模型](../proof/Compiler.lean)用 `BitVec 64` 表示寄存器和栈槽，并分别定义两种行为。

- **按类型读取低位**。读取窄参数、后置条件里的窄 `result` 或绑定辅助函数的窄返回值时，`Narrow.low` 取出低 `w` 位，再按声明的符号扩展。移位成功后的窄结果也按此规则保留低位。`Narrow.extendCorrect` 将数学定义连接到位向量扩展。只有这类操作允许丢弃高位。
- **显式转换保留数值**。`Format.castSpec` 证明转换成功当且仅当 `target.min ≤ source.read(x) < target.limit`，成功时保留整个规范化的字。跨符号转换先用 `TEST`、`JNS` 排除最高位为 1 的字。窄目标还要保存原字、投影并与原字比较，不相等时执行 `UD2`。`Format.castTest` 证明两项机器检查与数学值域等价。`u64(i64(x))` 会在 `x ≥ 2⁶³` 时由内层转换拒绝。

| 声明类型 | 恢复 64 位表示的指令 | 机器字节 |
| --- | --- | --- |
| `i8` | `MOVSX RAX,AL` | `48 0f be c0` |
| `u8` | `MOVZX EAX,AL` | `0f b6 c0` |
| `i16` | `MOVSX RAX,AX` | `48 0f bf c0` |
| `u16` | `MOVZX EAX,AX` | `0f b7 c0` |
| `i32` | `MOVSXD RAX,EAX` | `48 63 c0` |
| `u32` | `MOV EAX,EAX`，写入 EAX 同时清除高 32 位 | `89 c0` |
| `i64`、`u64` | 已占满寄存器 | 无额外字节 |

[反射器](../src/backends/certified_amd64/mod.rs)和[发射器](../src/backends/certified_amd64/amd64.rs)分别从 IR 操作数选择符号和位宽。布尔比较的结果类型和 `i64` 移位量不能用来推断左操作数类型。前端要求同类型的地方仍须显式转换，布尔与整数不能互转。

## 运算怎样检查位宽

- 加减乘和取负按每层表达式检查。先用有符号或[无符号的 64 位运算](certificate-unsigned.md)，再对窄结果应用同符号的受检转换。窄整数的最大位宽为 32，两个有符号数的乘积能放入 `i64`，两个无符号数的乘积能放入 `u64`。无符号减法发生借位时直接陷阱。外层转换不能掩盖内层错误，例如 `i64(u8(255) + u8(1))` 在加法处失败。
- 取反和按位运算保留各自位模式。移位先检查完整的 `i64` 计数满足 `0 ≤ n < w`，再使用 `CL`。左移丢弃高位，有符号右移复制符号位，无符号右移补零。
- 除余保留第三个实参寄存器 `RDX`。除数为零时陷阱。无符号窄整数除法的商和余数都不超过被除数。有符号除法以 `IDIV` 向零取整，并按目标宽度检查商。**求余也检查商**。`i8(-128) % i8(-1)` 的余数为零，商 128 却越界。`narrowRemainder` 证明先检查 `RAX` 中的商、再以 `48 92` 交换 `RAX` 与 `RDX` 取出余数、最后恢复原始 `RDX` 的代码满足数学规格。`minRemainderTraps` 在[测试](../tests/certificate_widths.rs)中单独证明三种有符号窄整数的这一陷阱。

## 契约、上界与反证

[受检缩窄](../proof/examples/checked_octet.xeno)要求 `value ≤ 255`，并保证结果扩大后等于原值。[手证](../proof/examples/checked_octet.lean)保护了函数体中的转换。[附加证明](../proof/examples/checked_octet_scope.lean)量化全部原始输入，证明低 16 位在 256 至 65,535 时，执行这些字节必定陷阱。在这份程序中，失败首先发生在入口检查。

[六个字段求和](../proof/examples/field_sum.xeno)覆盖全部六个参数寄存器、六种窄整数、`u64` 中间值和 `i64` 结果。[手证](../proof/examples/field_sum.lean)分别检查五次加法，再证明最终结果位于闭区间 `[−2147516544, 6442549626]`。

[辅助函数返回字节](../proof/examples/wide_echo.xeno)展示了为什么[调用后绑定](certificate-resume.md)需要显式扩展。输入为 0 时，返回字 256 的低八位也是 0。[手证](../proof/examples/wide_echo.lean)只依据辅助函数规格，证明**任意**满足该规格的返回字都能正确宽化。`Calls.Binding.width` 为 `some .u8`，调用方在保存原始返回字后、压栈前读取低八位。`receiveAnyByte` 直接证明 `Calls.nextValue` 对任意返回字都给出该低字节。旧的 64 位调用使用 `none`，不增加指令。

| 示例 | 实际代码 | Lean 代码上界 | Lean 额外栈上界 | 下方 GDB 实测峰值 |
| --- | ---: | ---: | ---: | ---: |
| `be16` | 279 字节 | 875 字节 | 64 字节 | 8 字节 |
| `checked_octet` | 157 字节 | 483 字节 | 16 字节 | 8 字节 |
| `field_sum` | 238 字节 | 959 字节 | 56 字节 | 8 字节 |
| `wide_echo` | 190 字节 | 659 字节 | 72 字节 | 72 字节 |

上界从入口的栈指针算起，按机器字计数时每字为 8 字节。单函数沿用每个反射节点 28 字节的代码预算。窄求余指令序列至多 23 字节，短于或等于二元运算的原预算。调用路径的代码上界另计接收指令，`wide_echo` 的 `objectStackWords` 包含完整调用和恢复段。

下表偏移为从符号首字节算起的十进制数。每处替换都能解码成明确指定的错误程序，随后可独立证明其 `Meets` 或 `Calls.Meets` 不成立。

| 示例 | 指令改动 | 反例 |
| --- | --- | --- |
| [`be16`](../proof/examples/be16_scope.lean) | 偏移 58 将低字节读取改为低十六位 | 第二个寄存器为 256，读入额外的第 8 位，输出多出 256 |
| `be16` | 偏移 37 将移位上限改成 8 | 输入全零也会拒绝合法的左移 8 位 |
| [`checked_octet`](../proof/examples/checked_octet_scope.lean) | 偏移 4 将前置检查的低十六位改为低八位 | 256 错过前置检查，随后在函数体内转换失败 |
| [`field_sum`](../proof/examples/field_sum_scope.lean) | 偏移 5 对 `AX` 做符号扩展 | `RDI = 32767`，其余参数取最大值，错误结果 6442582266 超过上界 |
| [`wide_echo`](../proof/examples/wide_echo_scope.lean) | 偏移 52 将接收宽度改为十六位 | 输入 0 时，辅助契约允许原始返回字 256，调用方无法保证结果为 0 |

`wide_echo` 还独立排除了完全省略接收扩展的情形。这个反例考察任意满足契约的辅助实现。当前辅助函数的具体机器码对输入零确实返回零。

[公开测试](../tests/certificate_widths.rs)用同一份手证检查八种整数恒等签名，并对每种签名另外生成自动证书。两种模式都逐一拒绝其他七种签名的目标文件。真实 C 调用遍历大端拼接的 65,536 对输入和全部 65,279 对合法的有符号单字节除余输入。混合字段、局部调用和有符号移位另有全高位为零、全高位为一或指定干扰位的用例。静态负例核对越界位置、完整移位量和反例值。

## 可信边界

沿用[机器码证书](certificates.md)的可信基。Lean 检查反射程序和机器码之间的对应。Xeno 前端、IR 类型和反射、ELF 封装与提取、工具链、机器模型与真实硬件的一致性仍须信任。自动模式还信任 IR 验证器和 Z3。调用方须遵守声明的 ABI、提供有效的返回地址和足够的栈空间。模型把失败统一观察为陷阱。操作系统信号和下面的调试记录是实测。

布尔值可用于条件和普通局部，跨 ABI 的参数与返回值只允许整数。循环仍须显式给出不变式和 `i64` 终止度量，循环局部只允许整数。未建模的函数级度量、`old`、`modifies`、外部导入、堆、数组、结构体、递归及循环与调用混用均拒绝。签名类型不相容、未建模构造、求解未知、超时和证明失败都不能得到已核验的目标文件。

<details>
<summary>用 GDB 检查寄存器、栈深、辅助返回值和前置条件陷阱</summary>

沿用上面的 `out`，需要支持 Python 的 GDB。调试器在 `wide_echo` 的恢复地址 `0x26` 先断言真实返回字为 0，再临时把它设为仍符合辅助契约的 256。偏移 `0x33` 和 `0x36` 的读数分别为 256 和 0。其他样例没有改动返回寄存器。步数限制仅用于防止单次调试失控。

```sh
cat > "$out/probe.c" <<'C'
#include <stdint.h>
uint64_t raw_echo(uint64_t);
uint64_t raw_be16(uint64_t,uint64_t);
uint64_t raw_octet(uint64_t);
uint64_t raw_sum(uint64_t,uint64_t,uint64_t,uint64_t,uint64_t,uint64_t);
__asm__(".text\n raw_echo: jmp wide_echo\n raw_be16: jmp be16\n raw_octet: jmp checked_octet\n raw_sum: jmp field_sum\n");
int main(int argc, char **argv) {
    (void)argv;
    uint64_t top = UINT64_C(0xff00440800000000);
    if (argc > 1) return (int)raw_octet(top | 256);
    if (raw_be16(top | 0xff81, top | 0xffea) != 0x81ea) return 1;
    if (raw_octet(top | 0xff) != 255) return 2;
    if (raw_sum(top|0x80, top, top|0x8000, top, top|0x80000000, top)
        != (uint64_t)INT64_C(-2147516544)) return 3;
    if (raw_sum(top|0x7f7f, top|0xffff, top|0x7fff, top|0xffff, top|0x7fffffff, top|0xffffffff)
        != INT64_C(6442549626)) return 4;
    if (raw_echo(top | 0xff00) != 0) return 5;
    return 0;
}
C
cc -O2 -std=c11 -Wall -Wextra -Werror "$out/probe.c" "$out/be16.o" "$out/checked_octet.o" "$out/field_sum.o" "$out/wide_echo.o" -o "$out/probe"
cat > "$out/probe.gdb" <<'GDB'
set pagination off
set confirm off
set disable-randomization off
break be16
break checked_octet
break field_sum
break wide_echo
run
python
import gdb
def val(code):
    return int(gdb.parse_and_eval('(unsigned long long)(' + code + ')'))
def reg(name):
    return val('$' + name)
def top():
    return val('*(unsigned long long*)$rsp')
high = 0xff00440800000000
mask = (1<<64)-1
registers = ['rdi','rsi','rdx','rcx','r8','r9']
for name, args, want, length, words, ext in [
    ('be16', [0xff81,0xffea], 0x81ea, 279, 8, {6:0x81,0x3c:0xea}),
    ('checked_octet', [255], 255, 157, 2, {6:255,0x53:255}),
    ('field_sum', [128,0,32768,0,1<<31,0], -2147516544, 238, 7,
        {7:-128,14:0,0x28:-32768,0x3a:0,0x53:-(1<<31),0x64:0}),
    ('field_sum', [32639,65535,32767,65535,0x7fffffff,0xffffffff], 6442549626, 238, 7,
        {7:127,14:255,0x28:32767,0x3a:65535,0x53:0x7fffffff,0x64:0xffffffff}),
    ('wide_echo', [0xff00], 0, 190, 9, {0x33:256,0x36:0})]:
    start, sp, ret, peak = reg('rip'), reg('rsp'), top(), 0
    assert start == val('&' + name) and sp % 16 == 8
    assert all(reg(r) == (high|a) for r,a in zip(registers,args))
    seen = {}
    last = 0x81 if name == 'wide_echo' else length-1
    for step in range(length):
        offset, depth = reg('rip') - start, sp - reg('rsp')
        assert 0 <= depth <= 8*words and depth % 8 == 0
        peak = max(peak, depth)
        if name == 'wide_echo' and offset == 0x26:
            assert reg('rax') == 0
            gdb.execute('set $rax = 256',to_string=True)
        if offset in ext:
            assert reg('rax') == ext[offset]&mask
            seen[offset] = ext[offset]
        if offset == last:
            assert depth == 0 and top() == ret and reg('rax') == want&mask
        gdb.execute('stepi',to_string=True)
        if offset == last:
            assert reg('rip') == ret and reg('rsp') == sp+8
            break
    assert seen == ext and offset == last
    print('verified',name,want,'peak bytes',peak,'steps',step+1,'fields',list(seen.values()))
    gdb.execute('continue',to_string=True)
assert int(gdb.parse_and_eval('$_exitcode')) == 0
gdb.execute('delete breakpoints',to_string=True)
gdb.execute('run invalid',to_string=True)
assert reg('rip') - val('&checked_octet') == 0x45
assert int(gdb.parse_and_eval('$_siginfo.si_signo')) == 4
assert bytes(gdb.selected_inferior().read_memory(reg('rip'),2)) == b'\x0f\x0b'
print('verified checked_octet(256) SIGILL at +0x45')
end
quit
GDB
gdb -q --nx -batch -x "$out/probe.gdb" "$out/probe" > "$out/probe.log" 2>&1 || { tail -18 "$out/probe.log"; exit 1; }
grep '^verified' "$out/probe.log"
```

</details>
