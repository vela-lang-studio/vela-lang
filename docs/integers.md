# 定宽整数

[大端字节示例](../examples/integers.xeno)把 `0x81` 和 `0xea` 两个字节拼成 `0x81ea`，再取最低六位，得到 `42`。它用显式转换区分两种意图。拼接前用 `u16(high)` 扩大左移的位宽，掩码之后再用 `u8(...)` 检查结果能否装进一个字节。

```rust
fn be16(high: u8, low: u8) -> u16 {
    return (u16(high) << 8) | u16(low);
}

fn main() -> i64 {
    let word = be16(u8(0x81), u8(0xea));
    let payload = u8(word & u16(0x3f));
    return i64(payload);
}
```

## 值域与 C ABI

整数可用于参数、返回值、局部绑定和契约表达式。以下大小和对齐按字节计，针对已测的 Linux x86-64 System V C ABI。各整数按值传递，头文件引用 `<stdint.h>`。[结构体](records.md)按这些大小和对齐值排列整数成员。

| Xeno 类型 | 最小值 | 最大值 | C 类型 | 大小 / 对齐 |
| --- | ---: | ---: | --- | --- |
| `i8` | −128 | 127 | `int8_t` | 1 / 1 |
| `u8` | 0 | 255 | `uint8_t` | 1 / 1 |
| `i16` | −32,768 | 32,767 | `int16_t` | 2 / 2 |
| `u16` | 0 | 65,535 | `uint16_t` | 2 / 2 |
| `i32` | −2,147,483,648 | 2,147,483,647 | `int32_t` | 4 / 4 |
| `u32` | 0 | 4,294,967,295 | `uint32_t` | 4 / 4 |
| `i64` | −9,223,372,036,854,775,808 | 9,223,372,036,854,775,807 | `int64_t` | 8 / 8 |
| `u64` | 0 | 18,446,744,073,709,551,615 | `uint64_t` | 8 / 8 |

`extern "C" fn` 声明导入，`pub extern "C" fn` 定义导出。无返回值映射为 `void`。外部实现、预编译签名和调用方须遵守同一 ABI。无宿主对象允许导出，禁止 C 导入，越界时使用机器陷阱。构建和链接方法见[原生后端](native.md)。

## 字面量与转换

- 十进制、二进制和十六进制字面量默认为 `i64`。可用单个下划线分隔相邻数字，允许直接书写 `-9223372036854775808`。
- `u64(18446744073709551615)` 与 `u64(0xffff_ffff_ffff_ffff)` 表示最大无符号值。只有 `u64(...)` 内直接写单个非负字面量时使用完整无符号范围。复合表达式 `u64(9223372036854775808 + 0)` 中的首个字面量超出默认范围，编译时拒绝。
- `u8(x)`、`i64(y)` 等转换保留数值。执行到 `u8(256)`、`u64(-1)` 或 `i64(~u64(0))` 时报告 `integer overflow`。要截取低位，先在源类型上取掩码，如 `u8(x & u32(0xff))`。
- 同类型要求适用于赋值、传参、返回、比较、算术和按位与或异或。若 `x` 为 `u8`，加一写作 `x + u8(1)`。写成 `x + 1` 或 `let n: u8 = 1;` 会得到类型错误。布尔值不能转成整数。
- 入口仍为 `fn main()` 或 `fn main() -> i64`。[整数向量](typed-vectors.md)的元素保留其类型。长度、下标、字节 I/O 和十进制输出的整数参数使用 `i64`。在这些接口使用其他整数时须显式转换并确保数值在目标范围内。

## 运算与陷阱

`+`、`-`、`*` 和一元取负逐步检查结果是否落在运算类型的值域内。`i64(u8(255) + u8(1))` 在加号处陷阱，外层转换无法改变内层运算的位宽。无符号取负仅对零成功。除法向零截断，余数与被除数同号或为零。除数为零时，除法和取余均失败。有符号最小值除以 `-1` 或对 `-1` 取余也都失败。

`~`、`&`、`|` 和 `^` 操作指定宽度的比特，有符号数按补码解释。移位量固定为 `i64`，先检查完整数值满足 `0 <= n < 位宽`。左移丢弃移出高位的比特，低位补零。有符号右移复制符号位，无符号右移补零。

| 表达式 | 结果 |
| --- | --- |
| `~u8(0)` | `u8(255)` |
| `i8(1) << 7` | `i8(-128)` |
| `u8(255) << 1` | `u8(254)` |
| `i8(-3) >> 1` | `i8(-2)` |
| `u64(0xffff_ffff_ffff_ffff) >> 63` | `u64(1)` |
| `u8(1) << 8` | `shift count out of range` |

## 执行与验证边界

[共享 IR](../src/ir/mod.rs)记录每个表达式的类型。解释器、开发 ELF 和 Wasm 用 64 位槽存整数，窄整数按类型做符号扩展或零扩展。Wasm 标量导出用 `i64` 传递所有整数，函数入口检查窄参数是否在对应值域内。JavaScript 调用者以 `BigInt` 传入位模式，用 `BigInt.asUintN(64, value)` 解释 `u64` 返回值。

[静态验证器](verification.md)按每种整数的实际位宽证明算术安全、转换和契约。`verify --total` 同时检查终止性，`decreases` 仍须写成 `i64`。[AMD64 标量证书](certificate-widths.md)允许零至六个整数参数和一个整数返回值，覆盖表中八种类型、[无符号运算](certificate-unsigned.md)与受检整数转换。即使入口只接收 `i64`，函数体和契约也可显式使用其他整数类型。证书仍拒绝函数级度量、聚合值与外部导入。种子编译器与 [C 和直接 ELF 自举编译器](bootstrap-widths.md)均支持全部八种整数类型。

## 复验

在仓库根目录运行以下命令，五条执行路径都应打印 `42`。

```sh
cargo build
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
d=$(mktemp -d)
"$xeno" run examples/integers.xeno
"$xeno" run examples/integers.xeno --jit
"$xeno" build examples/integers.xeno -o "$d/dev"
"$d/dev"
"$xeno" build examples/integers.xeno --release -o "$d/release"
"$d/release"
"$xeno" build examples/integers.xeno --emit wasm -o "$d/example.wasm"
node scripts/wasm.cjs "$d/example.wasm"
```

[整数测试](../tests/integers.rs)覆盖值域、类型拒绝和陷阱位置。[开发 ELF](../tests/fast.rs)实际执行机器码。[原生测试](../tests/native.rs)检查混合宽度的八参数 C 回调、无宿主符号表和越界陷阱。[Wasm 测试](../tests/wasm.rs)使用独立引擎和 `BigInt` 对照高位、溢出和除余结果。[证书测试](../tests/certificate.rs)检查未使用参数的类型变化和条件中无符号常量的顺序。[定宽证书测试](../tests/certificate_widths.rs)用 C 核对八种签名、嵌套转换、窄除余、局部调用和计数循环，重放手写证明和反证。

```sh
"$xeno" verify examples/integers.xeno --total
cargo test --test integers --test integer_proofs --test fast --test native --test wasm
CC=clang cargo test --test native
cargo test --test certificate -- an_unused_parameter_still_binds a_signed_result_preserves
cargo test --test certificate_widths --test certificate_unsigned
```
