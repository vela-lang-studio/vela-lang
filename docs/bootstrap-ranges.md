# 自举编译器的写入范围

[生成 C 的编译器](bootstrap.md)和[直接 ELF 编译器](bootstrap-native.md)在普通编译时检查[写入范围](write-ranges.md)声明。两个发射器共用[前端](../bootstrap/xenoc.xeno)。

```xeno
fn replace(xs: &mut Vec<i64>, at: i64, v: i64)
    requires 0 <= at && at < vec::len(xs);
    modifies xs[at..at + 1];
    ensures vec::len(xs) == old(vec::len(xs));
    ensures vec::get(xs, at) == v;
{
    vec::set(xs, at, v);
    return;
}
```

`modifies` 只在 `requires` 之后、`ensures` 和 `decreases` 之前引入条款。其他位置可用作函数名、形参名或局部名称。每个独占借用形参至多声明一个半开区间。两个端点各自按入口的纯 `i64` 表达式检查，可使用常量、形参、转换、算术和[只读序列操作](bootstrap-observations.md)。此时不能用 `result`、`&result`、`old(...)`、用户函数调用或有副作用的操作。参数和实参列表允许一个尾逗号。

端点与 [`old` 的入口表达式](bootstrap-old.md)都检查嵌套调用的借用冲突。对按值传入的向量可用 `&xs` 读取，调用结束后允许移动。前端按形参序号去重，不写入局部变量的所有者链。端点在独立的入口模式中解析，每个各有 128 次解析预算。解析期间保留借用所需的临时编号，结束后恢复计数，不生成代码或保存入口快照。

**自举编译器不证明写入范围。** 普通编译不执行端点，不检查区间的大小与顺序，不限制实际写入或长度变化。访问越界、算术陷阱和前后置条件仍按原有规则检查。要证明端点安全、写入及转交受限、范围外元素保持原值，需使用种子的 `xeno verify`、`build --verified` 或 `--total`。新版自举编译器已加入[结构体与布局查询](bootstrap-records.md)和[`bytes` 模块](bootstrap-stdlib.md)。求解器仍在种子验证路径中。

函数和循环的 `decreases` 也仅在编译时检查。两个发射器跳过这部分的字面量、算术和跳转。检查循环度量时保留当前局部作用域和即时借用冲突检查，检查写入范围时使用入口作用域。含 4,096 字节字面量的函数度量和循环度量同时出现时，直接 ELF 由 9,877 字节减至 1,489 字节。把两处度量替换为等长空白，产物逐字节保持不变。

## 复验

```sh
CC=gcc cargo test --locked --test bootstrap --test entry_values --test heap_proof --test ownership --test write_ranges
CC=clang cargo test --locked --test bootstrap
```

[集成测试](../tests/bootstrap.rs)保留[报文示例](../examples/verified/write_range.xeno)的 `clear` 函数和循环契约，改用单文件向量操作构造输入。另一例保留除零、越界和窄化失败的端点，再把所有范围替换为同字节数的空格。后续源码偏移相同，两份 C 源码逐字节相同，两份 ELF 也逐字节相同。负例逐项核对退出码、错误类别和种子的字节偏移。

在 `9b1bc59` 上额外组合了 5,958 份源码，覆盖两个端点、序列读取、嵌套借用、非法调用和分隔符。直接 ELF、由它构建的 C 发射器以及 GCC 和 Clang 构建的 C 发射器均与种子的 844 次接受、5,114 次拒绝及拒绝偏移一致。另用一个含 63 个独占形参、63 个向量所有者、63 条范围和 126 个入口观察的函数，经过循环和分支后两种产物均输出 `42`。重复声明定位到同一个形参。Clang 的 ASan 和 UBSan 检查覆盖了这个程序和交叉重建。抽样不能保证所有多重错误的诊断次序一致。

## 从旧二代升级

复用[旧二代升级命令](bootstrap-observations.md#从旧二代升级)，将 `old` 和 `new` 分别设为 `7cf0bcc` 与 `9b1bc59`。为单文件子集替换报文示例的两处字节序调用，将示例循环的 `for name in drain returned text_bytes; do` 一行换成下列内容，保留循环体和 `done`。

```sh
sed -e 's/bytes::write_u16_be(&mut packet, 0, u16(42))/vec::set(\&mut packet, 1, 42)/' \
    -e 's/i64(bytes::read_u16_be(&packet, 0))/vec::get(\&packet, 1)/' \
    examples/verified/write_range.xeno > examples/verified/standalone.xeno
for name in standalone take; do
```

旧二代在 `modifies` 处报告第 120 字节错误。移除种子副本后，旧二代可直接编译新版编译器。升级后两个示例均输出 `42` 和换行，重建结果与独立构建相同。在 Linux x86-64、Rust 1.99.1、GNU binutils 2.46 上，第二代和第三代的实测固定点如下，工具链变化时以当次比较为准。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 70,018 | `ec6ebdc05bd8fe1bd4403757711d0f78797d09365d740ff35edcd9fdb8ede38a` |
| 生成的 C 源码 | 203,048 | `a9a43aae18ef7da9d063f790405a10dae7b6d9225f117598d048e8c1830abf12` |
| GCC 15.2.0 编译的 C 发射器 | 71,544 | `db257dc3c6aaacf6052773a73ce6487a93ef9615a03c6861bc1ab0a6e8ecff5a` |
| Clang 21.1.8 编译的 C 发射器 | 75,336 | `10794864fb77ad9a3d5bb0d05010b51510313152293e3833b883721290d60d29` |

## 运行时也变化的升级

合入[定长数组](arrays.md)的运行时诊断，修复错误转义定位并删去度量死代码后，又从 `7cf0bcc` 升级到 `eb0689e`。按上节操作，将 `new` 改为 `eb0689e`，把 `cmp upgraded rebuilt` 改为以下三行。随后仍要执行 `cmp rebuilt "$new-stage2"` 并核对 C 输出。

```sh
chmod +x rebuilt
PATH=/nonexistent ./rebuilt < "$new.xeno" > again
cmp rebuilt again
```

旧编译器生成的过渡代为 70,168 字节，偏移 176 处使用旧的 1,119 字节运行时，内部包含供后续编译使用的新版运行时字面量。执行它重新编译时，偏移 176 处变成 1,164 字节的新版运行时，包含新增的数组越界诊断。后两代和从当前种子独立构建的第二代完全相同。新固定点如下。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 70,213 | `7c70aab32ac09c5567670c63df83d1bb4cddfdf860e5cecd09ab20aac2ee6103` |
| 生成的 C 源码 | 202,957 | `b3eb4f713f07d77e914dcf761ef2c19aab7007d5e24d5f47f2491c382205a2b6` |
| GCC 15.2.0 编译的 C 发射器 | 71,544 | `4751c18527648d7740ddd6128bb19e48dc825ff703161d6855b9ef82d96dd6bb` |
| Clang 21.1.8 编译的 C 发射器 | 75,336 | `13c816367fa95a11b6643f23ff3e15fa33317b9e7791672ce26ede82e63b34f6` |
