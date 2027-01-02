# 从 C 借用连续缓冲区

[替换网络字](../examples/ffi/wire.vela)在调用方的内存中按大端序写入两个字节，返回原来的无符号 16 位数。函数不需要分配器，结构体布局也不参与传参。

```rust
pub extern "C" fn v_exchange_be(#[ptr_len] packet: &mut [u8], at: i64, value: u16) -> u16
    requires 0 <= at && at <= packet.len() - 2;
    modifies packet[at..at + 2];
    ensures u8(result >> 8) == old(packet[at]);
    ensures u8(result & u16(0xff)) == old(packet[at + 1]);
    ensures packet[at] == u8(value >> 8);
    ensures packet[at + 1] == u8(value & u16(0xff));
{
    let previous = bytes::load_u16_be(&packet[at..]);
    bytes::store_u16_be(&mut packet[at..], value);
    return previous;
}
```

对应的 C 声明省略了编译器生成的形参名。

```c
uint16_t v_exchange_be(uint8_t *, size_t, int64_t, uint16_t);
```

## 参数与调用规则

| Vela 形参 | 在 C 中占据的连续位置 |
| --- | --- |
| `#[ptr_len] data: &[u16]` | `const uint16_t *`、`size_t` |
| `#[ptr_len] out: &mut [i32]` | `int32_t *`、`size_t` |
| `value: u64` | `uint64_t` |

长度始终是**元素数**。`uint16_t a[4]` 应传 `a, 4`，使用 `sizeof a` 会把长度误写为八。八种定宽整数都可作元素。单段最多 65,536 字节，含 `u16` 时最多 32,768 项，含 `i64` 时最多 8,192 项。每个切片形参都需独立标记。Vela 内部按一个参数传递，如 `v_exchange_be(&mut packet[1..], 0, u16(42))`。借用无法存入局部或字段，也无法作为返回值。指针和长度的顺序固定，其他 C 接口可由适配函数转换。

[双向示例](../examples/ffi/buffers.vela)接受可写输出和只读输入，写帧头，再把剩余区间交给 [C 函数](../examples/ffi/buffers.c)复制。C 通过回调 `v_tag` 写入帧尾。共享区间可以互相重叠。若任一方独占，则两个非空区间必须分离。Vela 代码的借用检查更保守，同一根变量的两段仍可能被拒绝。

## 调用方承担的条件

- 非空段来自单个有效的 C 数组或对象，具有足够多且已初始化、类型相符的元素。对齐、生命周期和读写权限覆盖整个调用。允许空段用 `NULL, 0` 表示。
- 独占段只通过当前借用访问。共享段在借用期间不被修改。规则延伸到回调、全局别名和其他线程。被调用的 C 代码不得留存指针、改变分配或越过给定长度。
- 导出入口先检查长度、空指针、对齐、地址回绕和同一次调用的区间冲突。通过这些检查无法判断实际分配大小或全局别名是否合法。[原生错误行为](native.md)是常规对象中报错退出、无宿主对象中触发机器陷阱。无法信任的长度应由宿主按实际分配先行验证。
- 当前目标是 Linux x86-64，依赖 `uintptr_t` 对平坦地址的表示。详见[接口决策](adr/0008-c-buffers.md)。无宿主目标允许导出，禁止导入。普通导入构建需要 `--allow-ffi`，链接可执行文件还需显式 `--link`。含 C ABI 的程序无法生成直接开发 ELF、Wasm 或 JIT 模块。解释器允许从 Vela 主程序调用导出，拒绝导入。

## 复验

从仓库根目录运行，需要 Z3、GCC、Clang 和 `nm`。

```sh
set -eu
cargo build --release --offline --locked
vela="${CARGO_TARGET_DIR:-$PWD/target}/release/vela"
d=$(mktemp -d)
export VELA_CACHE_DIR="$d/cache"
"$vela" verify examples/ffi/wire.vela --total --emit-smt "$d/wire.smt2"
z3 "$d/wire.smt2" >"$d/results"
sort "$d/results" | uniq -c
"$vela" build examples/ffi/wire.vela --emit header -o "$d/wire.h"
"$vela" build examples/ffi/buffers.vela --emit header -o "$d/buffers.h"
if "$vela" build examples/ffi/buffers.vela --emit obj -o "$d/denied.o" 2>"$d/denied"; then exit 2; fi
grep -q -- '--allow-ffi' "$d/denied"
test ! -e "$d/denied.o"
for gen in gcc clang; do
    CC="$gen" "$vela" build examples/ffi/wire.vela --total --emit freestanding -o "$d/wire-$gen.o"
    CC="$gen" "$vela" build examples/ffi/buffers.vela --allow-ffi --emit obj -o "$d/buffers-$gen.o"
    test -z "$(nm -u "$d/wire-$gen.o")"
    for caller in gcc clang; do
        for name in wire buffers; do
            "$caller" -std=c11 -Wall -Wextra -Werror -pedantic-errors -O3 -I"$d" "examples/ffi/$name.c" "$d/$name-$gen.o" -o "$d/$name"
            "$d/$name"
        done
        echo "$gen -> $caller OK"
    done
done
printf '%s\n' "$d"
```

[无宿主调用者](../examples/ffi/wire.c)在 19 字节中遍历 18 个合法偏移和每一个 16 位值，每次核对返回值及全部字节。四种编译器组合各执行 1,179,648 次，未解析外部符号表为空。双向示例也覆盖空输入和相邻哨兵。运行 `cargo test --offline --locked --test c_buffers` 可检查不同宽度的地址重叠、栈上传参、空切片转发、非法长度和静态拒绝。

独立 Z3 重放网络字示例得到 3 个 `sat` 入口、90 个 `unsat` 义务。交换读或写的字节序、把写入范围缩短一字节均会被拒绝。证明对象是具有合法切片的受检 IR，未覆盖指针检查、外部 C 代码或编译后的指令。包含 `c_copy` 导入的程序不能用 `verify` 取得证明。当前 Lean 机器码证书尚不支持缓冲区。

[库项目](project-libraries.md)还可只在根库公开 `v_exchange_be`，把实际交换操作放入路径依赖的普通 `pub fn exchange` 中。根库保留上述契约并调用 `return words::exchange(packet, at, value);`。在同时存在应用入口的项目中，`verify --lib --locked --total` 独立重放为 4 个 `sat` 与 141 个 `unsat`。同一无宿主 C 调用者的四种编译器组合仍通过。切换到默认入口构建 Wasm 应用时，仅可调用应用的 `main`，根库的外部 C 导出未进入模块。
