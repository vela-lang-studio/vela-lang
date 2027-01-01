# 按字节序读写整数

[bytes](../std/bytes.vela) 用 Vela 编写，在紧凑字节切片或 `Vec<i64>` 中读写[定宽无符号整数](integers.md)。每个向量元素存放一个逻辑字节。偏移从零开始，允许非对齐访问。函数按指定字节序拼接或拆分整数，与执行平台的字节序无关。

[计数器示例](../examples/verified/byte_order.vela)把一字节版本号之后的八字节小端计数器转换成网络字节序。输入的 `2a 00 13 70 ff 00 56 80` 表示 `0x8056_00ff_7013_002a`。写回后，高两字节为 `80 56`，低两字节为 `00 2a`。

```rust
let counter = bytes::read_u64_le(&record, 1);
bytes::write_u64_be(&mut record, 1, counter);
assert bytes::read_u64_be(&record, 1) == counter;
return i64(bytes::read_u16_be(&record, 7));
```

## 紧凑数组和切片

`bytes::load_u16_be(&data[at..])` 直接从 `&[u8]` 的起点读取两个字节，无需转换成向量。另有 `load_u16_le`、`load_u32_be`、`load_u32_le`、`load_u64_be` 和 `load_u64_le`。每个函数要求长度足以容纳该整数，后置条件逐字节说明结果的位段。`u8` 本身限定了字节值，起点可以是任意合法偏移。参见[无宿主的 C 示例与总正确性检查](slices.md)。

将上述六个函数名的 `load` 换成 `store` 即可写入。例如 `bytes::store_u32_le(&mut data[at..], value);` 把一个 `u32` 存到四个连续字节中，要求尾部至少有四个字节。每个写入函数都用 `modifies` 限制可写区间，用后置条件规定每个字节。长度不足时，在第一次写入之前报告前置条件失败。

[报文](../examples/verified/packed_frame.vela)在 16 个字节中写入大端类型、小端标志和大端序列号，保留首尾两个字节。调用者可以从已验证的写入范围推出首尾不变。[回归测试](../tests/mut_slices.rs)分别证明六种读写组合对任意合法偏移和任意输入值可以往返，范围外字节保持原值。

## 向量接口与契约

| 字段 | 读取 | 原地写入 |
| --- | --- | --- |
| 2 字节大端 | `bytes::read_u16_be` | `bytes::write_u16_be` |
| 2 字节小端 | `bytes::read_u16_le` | `bytes::write_u16_le` |
| 4 字节大端 | `bytes::read_u32_be` | `bytes::write_u32_be` |
| 4 字节小端 | `bytes::read_u32_le` | `bytes::write_u32_le` |
| 8 字节大端 | `bytes::read_u64_be` | `bytes::write_u64_be` |
| 8 字节小端 | `bytes::read_u64_le` | `bytes::write_u64_le` |

读取使用共享借用 `buf: &Vec<i64>` 和偏移 `at: i64`，返回函数名中的整数类型。写入使用独占借用 `buf: &mut Vec<i64>`、偏移 `at: i64` 和该类型的 `value`，无返回值。调用借用和所有权规则见[标准库](standard-library.md)。

- 对宽度为 `n` 的字段，调用方须保证 `0 <= at && at <= vec::len(buf) - n`。先从非负长度中减去固定宽度，可安全拒绝极大偏移和短缓冲区。
- 读取只要求字段内各元素在 0 至 255 之间。条件 `byte & ~0xff == 0` 排除负数和高位非零的值。大端从最高有效字节开始，小端从最低有效字节开始。16、32 位后置逐字节指定结果，64 位后置用移位和按位或给出完整的字。后者的实现按位权相加，[等价性和性能复核](endian-performance.md)覆盖两种字节序的逐字节与整字契约。
- 写入逐个替换已有元素，允许被覆盖的旧值超出字节范围。后置条件保证字段仍在范围内，并逐字节给出写入值。公开后置 `vec::len(buf) == old(vec::len(buf))` 保证长度相等。[写入范围](write-ranges.md)限制了所有实际写入，调用方可以依赖其他位置不变。
- 普通执行会检查前置条件，违反条件时不会进入函数体或改写缓冲区。验证时，调用方须证明前置条件，反例定位到调用点。

单文件和项目都可直接使用此模块。种子编译器把 `bytes` 保留为模块名，原来同名的包需要改名并刷新锁文件。[单文件自举编译器](bootstrap-widths.md)已支持这些整数类型，尚未装入该标准库。

## 验证与执行

```sh
set -eu
cargo build --locked
vela="${CARGO_TARGET_DIR:-target}/debug/vela"
d=$(mktemp -d)
for source in std/bytes.vela examples/verified/byte_order.vela; do
    smt="$d/$(basename "$source").smt2"
    "$vela" verify "$source" --total --emit-smt "$smt"
    sed -n 's/^; .*expect //p' "$smt" > "$d/expected"
    z3 "$smt" > "$d/actual"
    diff -u "$d/expected" "$d/actual"
done
"$vela" run examples/verified/byte_order.vela
CC=gcc cargo test --locked --test bytes
CC=clang cargo test --locked --test bytes adjacent_fields
```

Z3 5.5.0 独立重放整份库的 1,338 条查询，24 个函数入口可满足，另外 1,314 条未找到反例。报文示例为 419 条查询，分别有 8 个 `sat` 和 411 个 `unsat`。计数器示例为 614 条查询，分别有 6 个 `sat` 和 608 个 `unsat`。在 Linux x86-64 上，解释器、JIT、独立 Node、直接 ELF、GCC 和 Clang 构建的示例均输出 `42`。

[回归测试](../tests/bytes.rs)在六种组合上分别证明，任意合法偏移写入任意同宽无符号值，按相同端序读回必然得到原值。还检查错误调用、跨端序读取及含相邻哨兵的 35 字节完整输出。

[入口值测试](../tests/entry_values.rs)从六个公开写入契约证明任意合法调用前后等长。[范围测试](../tests/write_ranges.rs)对所有六种写入证明任意合法字段外下标保持原值。[报文示例](../examples/verified/write_range.vela)还检查写入头部后清除载荷时的边界。证明范围限于带类型的 IR，依赖前端、验证器、Z3 和充足的执行资源。向量按 `i64` 元素存储，这里的字节序没有规定紧凑内存布局、分配器行为或通用后端机器码的等价性。
