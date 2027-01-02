# 直接借用整数向量中的一段数据

[完整程序](../examples/verified/vector_window.xeno)将一份报文中的大端字段替换为 `42`，返回旧字段，并证明两侧的字节不变。

```xeno
fn exchange(data: &mut Vec<u8>, at: i64, value: u16) -> u16
    requires 0 <= at && at <= vec::len(data) - 2;
    modifies data[at..at + 2];
    ensures vec::len(data) == old(vec::len(data));
    ensures u8(result >> 8) == old(vec::get(data, at));
    ensures u8(result & u16(0xff)) == old(vec::get(data, at + 1));
    ensures vec::get(data, at) == u8(value >> 8);
    ensures vec::get(data, at + 1) == u8(value & u16(0xff));
{
    let prior = bytes::load_u16_be(&data[at..at + 2]);
    bytes::store_u16_be(&mut data[at..at + 2], value);
    return prior;
}
```

## 调用规则

`&v[..]` 取得共享切片，`&mut v[lo..hi]` 取得独占切片。`v` 可以是向量所有者或向量借用形参。`&v` 仍是普通向量借用。借用按[切片规则](slices.md)只持续一次调用或一次直接读取，例如 `(&v[..]).len()` 或 `(&v[..])[0]`，不能存进局部变量、结构体或返回给调用者。切片不会接管内存。一个独占切片存活期间，同根向量不能被移动、修改、扩容或再次借出。两个共享切片可以共存。

端点从左到右各求值一次，在求值下一个实参之前检查 `0 <= lo <= hi <= vec::len(&v)` 和 `hi - lo <= 65536 / mem::size_of(T)`。省略的端点默认为零和当前长度。允许 `&mut v[1..vec::len(&v)]`，因为计算端点时的共享读取先结束。若某形参本身是独占向量借用，端点中用 `&v` 明确临时只读访问。调用结束后可以移动或继续增长向量。超出上限的大向量可以分段处理。空向量、末尾空区间均合法。

解释器与 Wasm GC 保留原序列，按照逻辑长度取区间。直接 ELF 和优化 C 保存紧凑元素的地址和项数。空向量无需分配，C 路径避免对空指针做算术。对外调用遵从 [C 缓冲区约定](c-buffers.md)，外部程序不得保存地址延后使用。见[设计记录](adr/0010-vector-windows.md)。

## 复验

```sh
set -eu
cargo build --locked --offline --release
xeno="$PWD/target/release/xeno"
d=$(mktemp -d)
"$xeno" run examples/verified/vector_window.xeno
"$xeno" run examples/verified/vector_window.xeno --jit
"$xeno" verify --total examples/verified/vector_window.xeno --emit-smt "$d/field.smt2"
z3 "$d/field.smt2" | sort | uniq -c
cargo test --locked --offline --release --test vector_slices
"$xeno" build examples/ffi/vector_window.xeno --emit header -o "$d/vector_window.h"
sed 's/value += 257/++value/' examples/ffi/vector_window.c > "$d/test.c"
for gen in gcc clang; do
    CC="$gen" "$xeno" build examples/ffi/vector_window.xeno --emit obj --allow-ffi -o "$d/$gen.o"
    for cc in gcc clang; do
        "$cc" -std=c11 -Wall -Wextra -Werror -pedantic -O3 -I"$d" "$d/test.c" "$d/$gen.o" -o "$d/$gen-$cc"
        "$d/$gen-$cc"
    done
done
```

解释器和 JIT 均输出 `42`。Z3 独立重放得到 4 条可满足的前提一致性检查与 140 条不可满足的反例查询。缩小写入范围、扩大视图、错读入口字节或修改哨兵断言均被拒绝。对循环中同一向量的写入，验证器在所有分支和调用上合并效果。仅逐元素写入或经有写入范围的参数转交时保留原长度。有一条路径可能增长、弹出或覆盖整个向量，就不能无条件沿用旧长度。证明适用于受检 IR，分配器、系统内存和本例生成的目标指令仍在可信边界内。

[八组测试](../tests/vector_slices.rs)对照解释器、JIT、开发 ELF 和优化构建，包括八种整数的空区间、扩容后恰好 64 KiB 与多一项、端点副作用顺序和错误位置。外部[调用者](../examples/ffi/vector_window.c)经由 [Xeno](../examples/ffi/vector_window.xeno) 回调 C，再将两个元素转交 Xeno。返回后追加元素并核对哨兵。两种对象编译器和两种调用者编译器的四种组合均通过每组 65,536 个输入。
