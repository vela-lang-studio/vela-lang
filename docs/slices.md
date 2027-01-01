# 切片与紧凑字节

`&[T]` 让一个函数接收不同长度的连续数据。当前切片与其所有者一样最多包含 65,536 字节，例如 `&[u64]` 最长 8,192 项。`T` 可以是八种定宽整数之一。只读视图可以从定长数组、嵌套的数组字段或其他切片取得。无需分配向量，也不消耗所有者。

```rust
fn word_at(buf: &[u8], i: i64) -> u16
    requires 0 <= i && i <= buf.len() - 2;
    ensures u8(result >> 8) == buf[i];
    ensures u8(result & u16(0xff)) == buf[i + 1];
{
    return bytes::load_u16_be(&buf[i..]);
}

fn main() -> i64 {
    let packet = [u8(1), u8(0), u8(42)];
    return i64(word_at(&packet, 1));
}
```

## 表达式

- `&a` 和 `&a[..]` 借用全部元素。`&h.payload[1..4]` 包含下标 1、2、3。省略起点时取零，省略终点时取当前长度。`&a[n..n]` 允许空区间，`n` 可以等于数组长度。
- 端点为 `i64`，从左到右各求值一次，然后在完整的 64 位上检查 `0 <= lo <= hi <= len`。不满足时报告 `slice out of bounds`，位置在左方括号。被调用函数不会运行。
- `s.len()` 为 `i64`，`s[i]` 复制一个元素。即便底层数组更大，也必须证明或检查 `0 <= i < s.len()`。失败报告 `array index out of bounds`。借用单个元素的写法 `&a[i]` 不可用，单项视图可用 `&a[i..i+1]`。
- 切片只能作为调用借用使用。可转发 `s`、借用 `&s[1..]`，也可在契约中读取或用 `old(s[i])` 保存一个入口值。不能将借用保存在局部、结构体或返回值中，不能在 C 签名中写切片。独占访问需要单独的写权限。

## 原生、Wasm 与验证

[直接 ELF](../src/fast/records.rs)用两个机器字描述一段存储，调用时传入描述符地址。优化后端使用内部 C 结构体。指针只在通过检查后移动，读取按元素宽度和符号进行。对结构体参数的按值复制依旧遵守原生 ABI。解释器共享底层值，Wasm GC 切片保存缓冲区引用、起点和长度。没有将指针或 GC 引用作为用户可见的整数。

[验证器](../src/verify/arrays.rs)为形参声明一个按元素位宽返回值的函数，并检查长度在零和可构造的最大项数之间。借用 `[lo..hi]` 后长度为 `hi - lo`，读 `i` 映射到源的 `lo + i`。端点和索引的证明分别生成，短路与其他契约规则不变。固定数组仍按位向量保存，大数组上动态位移的求解成本可能很高。

## 可重复的 C 调用

[公开接口](../examples/ffi/header.vela)接收九字节的结构体，借用偏移之后的字节，从中读出大端整数。[C 调用者](../examples/ffi/header.c)核对八个合法位置。切片不会出现在生成的头文件里。以下命令从仓库根目录运行。

```sh
set -eu
cargo build --locked
vela="${CARGO_TARGET_DIR:-target}/debug/vela"
d=$(mktemp -d)
source=examples/ffi/header.vela
"$vela" verify "$source" --total --emit-smt "$d/header.smt2"
z3 "$d/header.smt2" | sort | uniq -c
"$vela" build "$source" --emit header -o "$d/header.h"
for backend in gcc clang; do
    CC="$backend" "$vela" build "$source" --total --emit freestanding -o "$d/header.o"
    test -z "$(nm -u "$d/header.o")"
    nm -g --defined-only "$d/header.o"
    for client in gcc clang; do
        "$client" -std=c11 -O3 -Wall -Werror -pedantic-errors -I "$d" \
            examples/ffi/header.c "$d/header.o" -o "$d/client"
        "$d/client"
    done
done
cargo test --locked --test slices
cargo test --locked --test incremental slice_element
cargo test --locked --test native freestanding_byte_loads
```

Linux x86-64 上四种 GCC/Clang 组合都通过。`nm -u` 为空，唯一的公开符号是 `v_header_word`。Z3 独立检查 44 项查询，两个入口可满足，42 项义务未找到反例。将大端读取改成小端后，首字节 128、其余为零、偏移为零就会违反后置条件。这组证明针对受检 IR。目标代码的正确性仍依赖编译器和 C 工具链。[设计决策](adr/0007-borrowed-slices.md)说明权限和布局边界。
