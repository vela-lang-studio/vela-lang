# 自举编译器的定宽整数

[单文件 C11 自举](bootstrap.md)和 [Linux x86-64 直接 ELF 自举](bootstrap-native.md)都支持 `i8`、`u8`、`i16`、`u16`、`i32`、`u32`、`i64`、`u64`。两条路径共用 [Vela 前端](../bootstrap/velac.vela)，检查参数、返回值、局部绑定、赋值、表达式和契约。各代编译器独立完成类型检查和代码生成。

## 类型与边界

- 整数字面量默认是 `i64`。直接用 `u64(...)` 包住单个数字时，十进制、二进制和十六进制都可写到 2⁶⁴−1。词法和语法检查会拒绝超过目标范围的字面量。`u64(9223372036854775808 + 0)` 中的加法仍然要求两个普通字面量都能表示为 `i64`。
- 类型之间必须显式转换。转换检查源数值能否由目标类型精确表示。例如 `u8(-1)` 运行时在转换处陷阱。两个算术、比较或按位操作数必须同类型。移位的右操作数固定为 `i64`。
- 加减乘和取负按声明宽度检查。无符号整数只有零可取负。除法和取余检查零除数，有符号最小值除以负一或对负一取余都会陷阱。外层转换不能抹掉内层的溢出。
- 按位取反和左移保留声明宽度的低位。带符号右移补符号位，无符号右移补零。移位前检查完整的计数，必须非负且小于左操作数位宽。
- 入口仍返回 `i64` 或无值。字节流、文本索引、`Vec<i64>` 和 `decreases` 中的整数仍使用 `i64`，例如 `io::write(i64(byte_value));`。自举编译器不支持 C ABI、包、静态验证或机器码证明。

## 实现

前端用两个 32 位数保存解析中的字面量。每读入一位，低半部的进位进入高半部。乘数最大为 16，因此两半都可以在受检 `i64` 算术中完成计算并检测越界。临时编号的低四位记录类型，整数使用 8 到 15，按位宽从小到大排列，同一宽度先有符号再无符号。借用只识别指定的两个引用类型，不能把整数当作向量地址。

C 发射器生成 `stdint.h` 的对应类型。转换利用加零的溢出检查，普通算术使用目标类型的受检内建运算。无符号左移先将左操作数转成 `uint64_t`，避免窄整数提升后发生有符号溢出。有符号移位使用[运行时](../src/native/runtime.h)的按宽度左移和算术右移。

[原生发射器](../bootstrap/x86_64.vela)对窄值按符号扩展或零扩展到 64 位栈槽。转换和算术检查扩展前后的数值是否相同。跨越 `u64` 与有符号类型时另查符号位。机器算术先检查有符号溢出标志或无符号进位标志，比较、乘法、除法与右移按符号选择指令。左移和取反后重新扩展低位。栈槽仍占八字节，这些规则只定义数值语义。

## 复验

[集成测试](../tests/bootstrap.rs)在两套第二代编译器上运行相同用例，包括 [integers.vela](../examples/integers.vela)。手算结果与种子解释器共同核对输出，陷阱逐项核对退出状态、原因和源字节位置。可用以下命令检查固定点及整型行为。

```sh
cargo test --locked --test bootstrap
CC=clang cargo test --locked --test bootstrap
```

### 从旧编译器升级

新版编译器的源码仍使用旧编译器可读的子集。已保留上一版的第二代可执行文件和新版完整源码时，只需执行 `./old < new.vela > upgraded` 并在成功后设置执行权限。下面的复验从本地 Git 历史还原两个版本，同时用 Rust 种子建立一条独立对照。环境要求与[原生自举](bootstrap-native.md)相同，另需 Git 和 tar。

```sh
set -e
work=$(mktemp -d)
for rev in 0394f20 dbe62cb; do
    mkdir "$work/$rev"
    git archive "$rev" bootstrap scripts/bootstrap-native-source.py src/fast/runtime.S |
        tar -x -C "$work/$rev"
    "$work/$rev/scripts/bootstrap-native-source.py" > "$work/$rev.vela"
done
git show dbe62cb:examples/integers.vela > "$work/integers.vela"
cargo build --locked --bin vela --target-dir "$work/seed"
cd "$work"
./seed/debug/vela build 0394f20.vela -o old-stage1
./seed/debug/vela build dbe62cb.vela -o fresh-stage1
rm -r -- ./seed
PATH=/nonexistent ./old-stage1 < 0394f20.vela > old
PATH=/nonexistent ./fresh-stage1 < dbe62cb.vela > reference
chmod +x old
PATH=/nonexistent ./old < dbe62cb.vela > upgraded
chmod +x upgraded
PATH=/nonexistent ./upgraded < dbe62cb.vela > rebuilt
cmp upgraded rebuilt
cmp reference rebuilt
sha256sum old upgraded rebuilt reference
chmod +x rebuilt
PATH=/nonexistent ./rebuilt < integers.vela > integers
chmod +x integers
./integers
```

在 Linux x86-64、Rust 1.99.1 和 GNU binutils 2.46 上，旧版第二代为 58,937 字节。升级产物、升级版重编的结果和独立对照均为 60,948 字节，SHA-256 为 `c6e4954043a0e1734886319ea7e70ee1d4cf8f0540e05bc525a08ebd7b3e39a2`。示例输出 `42` 和换行。通过 C 自举编译器和开启 ASan、UBSan 的 Clang 21.1.8 交叉重建，也得到相同的 ELF。工具版本变化可能改变散列，验收以本次比较为准。

另在 `dbe62cb` 上做了独立差分实验。取各类型的边界值组合和每种类型 12 对伪随机数，用 Python 任意精度整数计算预期结果，将标准输入的值引入运算，核对 7,087 条断言和 885 个不同的陷阱用例。直接 ELF、GCC 15.2 的 `-O3` 产物和启用 UBSan 的 Clang 21.1.8 的 `-O2` 产物均通过。这是额外抽样，固定点和运行对照均无法证明任意程序的语义保持。
