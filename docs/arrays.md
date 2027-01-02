# 定长数组

`[u8; 4096]` 表示 4,096 个连续的无符号字节。类型确定后大小固定，原生程序可以把数组放在局部栈帧内，也可以把它嵌进 C 可见的结构体。适合报文、寄存器快照或调用者提供的固定容量数据。需要运行时改变长度时使用[向量](standard-library.md)。

```rust
struct Word { tag:u16, bytes:[u8;4] }

fn main()->i64 {
    let raw = [u8(0xff);4];
    let mut word = Word { tag:u16(1), bytes:raw };
    word.bytes[2] = u8(42);
    assert raw[2] == u8(0xff);
    assert word.bytes.len() == 4;
    assert mem::offset_of(Word, bytes) == 2;
    assert mem::size_of(Word) == 6;
    return i64(word.bytes[2]);
}
```

## 读写规则

- `[T; N]` 中 `T` 是[八种整数](integers.md)之一。`N` 是正整数字面量，允许十六进制、二进制和分隔下划线。数组总大小至多为 65,536 字节。例如 `[i64; 8192]` 正好达到上限。数组本身不含填充，作为字段时沿用[结构体](records.md)的自然对齐和整体大小限制。
- `[u16(1), u16(2), u16(3)]` 依次求值，同类型，可有尾逗号。`[read(); 64]` 只调用一次 `read`，把得到的整数复制到所有槽。空表、混合类型和多维数组不受支持。列表受前端每个表达式 128 次解析的预算限制，较大的数组可用重复初始化。
- `a.len()` 得到 `i64` 长度，保留对接收者求值的效果。`a[i]` 要求 `i64` 下标，按从零开始的索引读取。`let mut` 绑定允许整体赋值、字段替换和单项写入。赋值时先对左侧的下标求值一次并检查范围，再求右值，最后写入。无效下标在左方括号处报告错误，右值没有机会读写外部状态。
- 数组、嵌套它的结构体、普通参数和返回值都具有值语义。赋值需要长度、符号和位宽都相同。复制后可以独立修改，更新所用的旧值直到写入完成前都可读取。不能借用数组元素、返回内部地址或跨调用保留指向局部存储的指针。
- 解释器在共享时按需复制。直接 ELF 和优化 C 后端可以原地改写有独立存储的局部。Wasm 在写入时复制整个目标数组，每项使用 `i64` 槽，外层结构体沿路径重建。`mem::size_of` 与 `mem::align_of` 给出 Xeno 规定的原生布局常量，不能用于访问 Wasm GC 的物理内存。大量局部、值传递和深递归仍可能耗尽栈或运行时内存。

## 证明一个报文字段

[八字节报文](../examples/verified/inline_frame.xeno)在任意合法偏移写入大端 `u16`，证明读回值、通道号和其余六个字节。每项都能在前置条件、后置条件、断言、不变式和 `old` 中读取。动态下标在所有后端和证明中先按 64 位检查，负数、长度本身和 `2^32` 都会被拒绝。

```sh
cargo build --release --locked
xeno=target/release/xeno
src=examples/verified/inline_frame.xeno
d=$(mktemp -d)
"$xeno" verify "$src" --total --emit-smt "$d/frame.smt2"
z3 -smt2 "$d/frame.smt2" | sort | uniq -c
"$xeno" run "$src"
"$xeno" run "$src" --jit
"$xeno" build "$src" --total -o "$d/frame"
"$d/frame"
```

三个程序都输出 `42`。独立 Z3 重放得到 98 个回答，2 个 `sat` 分别对应两个函数入口可满足，96 个 `unsat` 排除了各项义务的反例。若在返回前加入 `next.data[0] = u8(0);`，即使写入本身没有越界，仍会得到后置条件反例。

[位向量编码](../src/verification/arrays.rs)按低地址对应低位存放。下标乘以元素位宽得到移位量。合法字面量下标直接复用结构体的位段投影和拼接。动态写入时清除目标位段，再将新值零扩展、移位并合并。读出时取回原位宽，由类型决定有符号性。诊断展开最多 64 个成员，过长时标注省略。证明覆盖受检查的 IR。大型动态移位和长重复初始化可能使求解器耗尽内存或超时。数组尚未进入[手写机器码证明](certificates.md)或[自举编译器](bootstrap.md)支持的子集。

## 原生 C 接口

Xeno 内部能直接传递和返回数组。C 接口要求把它放入公开结构体，导出原生 C 数组成员，例如 `uint8_t payload[16]`。头文件用指向整个成员的指针类型检查元素类型及长度，因此把三项改成四项，即使尾填充掩盖了大小变化也会被发现。预编译 C 函数的声明、实现及调用约定仍需外部保证。

[双向回调](../examples/ffi/arrays.xeno)接收 6 字节地址和 24 字节报文，调用 [C 路由函数](../examples/ffi/arrays.c)，再从 C 调回 Xeno 改写地址。下列组合在 Linux x86-64 上均已通过。对带 C 导入的程序，普通构建显式选择外部信任，静态验证拒绝无条件证明。

```sh
src=examples/ffi/arrays.xeno
"$xeno" build "$src" --emit header -o "$d/arrays.h"
for backend in gcc clang; do
    CC="$backend" "$xeno" build "$src" --allow-ffi --emit obj -o "$d/$backend.o"
    for caller in gcc clang; do
        "$caller" -std=c11 -pedantic-errors -O3 -Wall -Werror -I"$d" \
            examples/ffi/arrays.c "$d/$backend.o" -o "$d/check"
        "$d/check"
    done
done
cargo test --locked --test native filling_a_freestanding_page
```

最后一项测试另行生成无宿主的 4 KiB 页面填充函数，检查 `nm -u` 为空、仅一个公开符号，再由 C 验证每个字节。[设计取舍](adr/0006-inline-arrays.md)记录了布局、值传递与各执行路径的边界。
