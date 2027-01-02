# 切片与紧凑字节

`&[T]` 让一个函数读取不同长度的连续数据，`&mut [T]` 允许就地修改。当前单个切片最多覆盖 65,536 字节，例如 `&[u64]` 最长 8,192 项。`T` 可以是八种定宽整数之一。视图可以从定长数组、嵌套的数组字段、[整数向量](vector-windows.md)或其他切片取得。无需分配向量，也不消耗所有者。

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

- 数组的 `&a` 和 `&a[..]` 借用全部元素。向量用 `&v[..]` 取得切片，`&v` 保留向量借用类型。`&h.payload[1..4]` 包含下标 1、2、3。省略起点时取零，省略终点时取当前长度。`&a[n..n]` 允许空区间，`n` 可以等于数组长度。
- 端点为 `i64`，从左到右各求值一次，然后在完整的 64 位上检查 `0 <= lo <= hi <= len`。不满足时报告 `slice out of bounds`，位置在左方括号。被调用函数不会运行。
- `s.len()` 为 `i64`，`s[i]` 复制一个元素。即便底层数组更大，也必须证明或检查 `0 <= i < s.len()`。失败报告 `array index out of bounds`。借用单个元素的写法 `&a[i]` 不可用，单项视图可用 `&a[i..i+1]`。
- 切片只能作为调用借用使用。可转发 `s`、借用 `&s[1..]`，也可在契约中读取或用 `old(s[i])` 保存一个入口值。不能将借用保存在局部、结构体或返回值中。C ABI 上的每个切片形参都须显式写出 [`#[ptr_len]`](c-buffers.md)。共享切片不能作为独占切片传递。

## 独占读写

`let mut a = [u8(0); 4];` 建立可改写的数组。`bytes::store_u16_be(&mut a[1..], u16(42));` 把 `0` 和 `42` 写入第二、三个字节。借用者使用相对下标写入，例如下面的 `s[0]` 指向借来部分的第一项。

```rust
fn put(s: &mut [u8], x: u8)
    requires s.len() > 0;
    modifies s[0..1];
    ensures s[0] == x;
{
    s[0] = x;
    return;
}
```

- 从数组取得独占借用需要可变绑定。已有独占形参 `s` 可以直接转交，也可写 `&mut s[1..]`，或用 `&s` 临时降为只读。调用返回后恢复原权限。
- 冲突按根变量检查。持有独占借用时，后续实参不得读、写或借用同一根。即使两个字段不同或区间不相交，目前也只能依次借出。独立的值副本可以分别借出。
- 求端点时可读取所有者，例如 `&mut s[..s.len()]`，不能在端点内改写它。写入 `s[i] = value;` 时先求下标并检查范围，再求右值，最后写入。下标和右值都可以读取当前内容，不能同时把目标根独占借给其他调用。
- 实参按书写顺序取得值。函数若先按值接收数组，再独占借用同一变量，首个形参保持调用时的快照。此后借用者对数组的修改只反映在原变量上。

## 原生、Wasm 与验证

[直接 ELF](../src/backends/x86_64/records.rs)用两个机器字描述一段存储，调用时传入描述符地址。优化后端使用内部 C 结构体。指针只在通过检查后移动，读取按元素宽度和符号进行。对结构体参数的按值复制依旧遵守原生 ABI。解释器在共享副本存在时分离底层数组，Wasm GC 在独占借出时复制数组并重建所属路径。后续重借共享同一缓冲区，仅调整起点和长度。没有将指针或 GC 引用作为用户可见的整数。

[验证器](../src/verification/arrays.rs)为形参声明一个按元素位宽返回值的函数，并检查长度在零和可构造的最大项数之间。借用 `[lo..hi]` 后长度为 `hi - lo`，读 `i` 映射到源的 `lo + i`。端点和索引的证明分别生成，短路与其他契约规则不变。固定数组仍按位向量保存，大数组上动态位移的求解成本可能很高。

验证独占借用时，按入口值固定[写入范围](write-ranges.md)，转交时将子范围平移到父视图。返回时仅把可能改变的位换成新符号，在这些位上检查调用后的观察值。已知非空常量区间先按字节偏移提取，写回时保留之前和之后的位。动态区间保留全宽边界检查。对 `[u8; 65536]` 参数末两字节执行小端写入和读取、断言第一字节不变并证明返回写入值时，64 项查询在 600,000 KiB 虚拟内存上限内通过。此结果仅适用于该固定窗口。

## 可重复的 C 调用

直接接收调用者的数组见[原生缓冲区](c-buffers.md)。下面的例子展示按值传入带固定数组的结构体。

[公开接口](../examples/ffi/header.xeno)接收九字节的结构体，借用偏移之后的字节，读出大端整数或返回写入指定数值后的新结构体。[C 调用者](../examples/ffi/header.c)对八个合法位置分别枚举全部 65,536 个值，核对读回结果与九个字节。切片不会出现在生成的头文件里。以下命令从仓库根目录运行。

```sh
set -eu
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
d=$(mktemp -d)
source=examples/ffi/header.xeno
"$xeno" verify "$source" --total --emit-smt "$d/header.smt2"
z3 "$d/header.smt2" | sort | uniq -c
"$xeno" build "$source" --emit header -o "$d/header.h"
for backend in gcc clang; do
    CC="$backend" "$xeno" build "$source" --total --emit freestanding -o "$d/header.o"
    test -z "$(nm -u "$d/header.o")"
    nm -g --defined-only "$d/header.o"
    for client in gcc clang; do
        "$client" -std=c11 -O3 -Wall -Werror -pedantic-errors -I "$d" \
            examples/ffi/header.c "$d/header.o" -o "$d/client"
        "$d/client"
    done
done
cargo test --locked --test slices --test mut_slices
cargo test --locked --test incremental
cargo test --locked --test native freestanding_byte_operations
```

Linux x86-64 上四种 GCC/Clang 组合都通过。`nm -u` 为空，公开符号是 `v_header_word` 和 `v_header_with_word`。Z3 独立检查 115 项查询，四个入口可满足，111 项义务未找到反例。将读取或写入单独改成小端会违反后置条件。这组证明针对受检 IR。目标代码的正确性仍依赖编译器和 C 工具链。[设计决策](adr/0007-borrowed-slices.md)说明权限和布局边界。
