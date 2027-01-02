# 按值结构体与布局

结构体用名字区分类型。两份声明即使拥有完全相同的字段和布局，也不能互相赋值。以下程序把目的端口改为 42，保留原始地址。

```rust
pub struct Address { host: u32, port: u16 }

fn redirect(address: Address, port: u16) -> Address
    ensures result.host == address.host;
    ensures result.port == port;
{
    let mut next = address;
    next.port = port;
    return next;
}

fn main() -> i64 {
    let sender = Address { port: u16(7), host: u32(0x7f000001) };
    let target = redirect(sender, u16(42));
    assert sender.port == u16(7);
    assert mem::size_of(Address) == 8;
    return i64(target.port);
}
```

## 声明和完整初始化

- 字段为[定宽整数](integers.md)、[定长整数数组](arrays.md)或已声明的结构体，至少一个，名称各异。字段间用逗号，可有尾逗号。类型声明放在引用它的字段及函数签名之前。解析函数体时本包全部类型已经可见。
- 类型与函数分属不同的名字空间。`T { x: value }` 构造值，`T(value)` 调用函数。在同名局部绑定可见时，裸名称优先表示该绑定。字段名不能是 Xeno 关键字。
- 每个字段必须初始化一次。初始化器按**书写顺序**从左到右各求值一次，允许顺序与声明不同。`.field` 可以连续使用。函数参数、返回值、绑定和赋值均按值复制。只有 `let mut` 声明的绑定可更新，如 `next.to.port = u16(42);`。右值使用更新前的字段值。禁止比较整个结构体和直接读取填充。
- `pub struct` 将类型和所有字段公开给直接依赖者。跨包写作 `units::Code` 或 `units::Code { n: u16(42) }`。可发布只声明类型的库。公开结构体的嵌套字段和公开函数的签名不能泄漏私有类型。
- 字段不包含借用、所有者、文本、布尔值和裸指针。一次类型嵌套最多 64 层，单个布局最多 65,536 字节。单个初始化表达式仍受前端 128 次解析预算约束。大对象、副本和递归会增加资源需求。

## 查询字节布局

`mem::size_of(T)` 和 `mem::align_of(T)` 接受定宽整数、定长整数数组与结构体。`mem::offset_of(T, member.path)` 从外层首地址计算内部字段的偏移。三者都生成 `i64` 常量，可写在契约和断言中。语言当前固定 Linux x86-64 System V 的自然布局规则。各后端的布局查询结果一致。解释器和 Wasm 内部可采用不同的表示。

1. 整数的大小与对齐值均为位宽除以八。
2. 按声明顺序，将上一字段的结束位置向上对齐到当前字段的对齐值。第一个字段从零开始。
3. 整体按最大字段对齐，最后补齐到该对齐值的整数倍。嵌套类型包含自己的尾部填充。

[报文示例](../examples/verified/packet.xeno)的 `Address` 为 8 字节，`Packet` 的布局如下。

| 字节范围 | 内容 |
| --- | --- |
| 0 | 版本号 `version` |
| 1–3 | 填充 |
| 4–11 | 目的地址 `to`。主机号从 4 开始，端口从 8 开始，末尾两字节为填充 |
| 12–19 | 源地址 `from` |
| 20–23 | 填充 |
| 24–31 | 长度 `length` |

填充的值没有语言语义，不能假设 C 传入的填充为零。持久化与协议传输请按字段指定[字节序](bytes.md)。当前不支持紧凑布局、位域或手动指定对齐。

## 从真实 C 程序调用

[C 调用者](../examples/ffi/records.c)传递 8 字节的 `Pair` 和 24 字节的 `Message`，调用 [Xeno 导出的 `v_send`](../examples/ffi/records.xeno)。它再调用 C 的 `c_adjust`，由后者回调 Xeno 的 `v_swap`。测试检查原值、字段位置、符号、修改结果，成功退出码为零。

```sh
set -eu
cargo build --locked
xeno="${CARGO_TARGET_DIR:-target}/debug/xeno"
d=$(mktemp -d)
"$xeno" build examples/ffi/records.xeno --emit header --allow-ffi -o "$d/records.h"
for backend in gcc clang; do
    CC="$backend" "$xeno" build examples/ffi/records.xeno --emit obj --allow-ffi -o "$d/records.o"
    for host in gcc clang; do
        "$host" -std=c11 -O3 -Wall -Werror -I"$d" examples/ffi/records.c "$d/records.o" -o "$d/client"
        "$d/client"
    done
done
```

C 接口要求公开结构体，递归公开嵌套声明。C 的 `struct` 标签没有 Xeno 包限定名，同一程序不能导出两个同名标签。须遵守 [C 符号限制](native.md)。生成的声明检查字段数量、类型、偏移、整体大小和对齐，重复包含相同头文件合法。独立预编译的 C 对象仍需调用者保证兼容。

[无宿主对象测试](../tests/native.rs)用 GCC 和 Clang 分别检查独立符号及 4 KiB 的嵌套结构体拷贝。在编译器为大值返回生成 `memcpy` 时由目标内的私有实现完成。发布前用 `nm -u` 拒绝带未解析引用的无宿主对象。测试不证明有足够栈空间，也没有覆盖所有 C 编译器版本或平台。

## 执行和证明

```sh
xeno verify examples/verified/packet.xeno --total
xeno verify examples/verified/counter.xeno --total
xeno run examples/verified/packet.xeno --jit
cargo test --locked --test records
```

[嵌套报文](../examples/verified/packet.xeno)和[循环计数器](../examples/verified/counter.xeno)分别产生 22 与 34 条查询，各有两个可满足入口。Z3 独立重放其余 20 与 32 项均未找到反例。两个示例在解释器、JIT、独立 Wasm、直接 ELF 和优化原生路径均输出 `42`。

[验证器](../src/verification/records.rs)将字段按偏移映射到位向量。投影提取对应位段，赋值只替换该段，嵌套更新保留其他字段和旧副本。契约中可写纯构造和字段投影。反例按路径和有符号性展示至多 64 个标量字段，截断时明确提示。该限制仅适用于诊断。逻辑布局与 C 编译器布局另有静态断言对照。现有[机器码证书](certificates.md)不覆盖按值结构体与外部代码。
