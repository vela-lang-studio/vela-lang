# 自举编译器的调用借用切片

[Xeno 编写的前端](../bootstrap/frontend)可把含 `&[T]` 和 `&mut [T]` 的单个源文件编译成 C 或独立的 Linux x86-64 ELF。两种[切片](slices.md)都可以从定长数组、结构体内的数组字段或现有切片取得，元素覆盖八种定宽整数。下面的调用只改写原数组中间的一个字节，结果为 `42`。

```rust
fn put(s: &mut [u8])
    requires s.len() == 1;
    modifies s[0..1];
    ensures s[0] == old(s[0]) + u8(1);
{
    s[0] = s[0] + u8(1);
    return;
}

fn read(s: &[u8]) -> i64 {
    return i64(s[1]);
}

fn main() -> i64 {
    let mut a = [u8(7), u8(41), u8(9)];
    let before = a;
    put(&mut a[1..a.len()-1]);
    assert before[1] == u8(41) && a[0] == u8(7) && a[2] == u8(9);
    return read(&a);
}
```

## 借用与求值

- 共享切片可以重复传递。独占切片要求可变数组或已有的独占形参。可直接转交 `s`，用 `&mut s[1..]` 缩小范围，或用 `&s` 临时只读。切片不能存入局部、字段或返回值，不能查询公开布局。
- 冲突按根变量判定。独占借出 `p.a` 后，同一次调用的后续实参不能读取 `p`、`p.b`、`p.a[i]` 或 `p.a.len()`，也不能借出另一个不相交的窗口。先取得的按值参数和元素读取保持原值。
- 端点和下标使用 `i64`。端点从左到右各求一次，再检查 `0 <= lo <= hi <= len`。省略端点时使用零和当前长度，允许末尾空窗口。求端点期间可以读根变量，不能通过另一次调用修改它。
- 下标相对于当前窗口。写入先检查下标，再求右值，最后按元素宽度写回。求下标和右值时都可读原值。非法窗口和非法下标分别报告 `slice out of bounds` 与 `array index out of bounds`，位置在相应左方括号。
- 契约可读取长度和元素，`old(s[i])` 在前置条件通过后捕获元素。保存切片自身会被拒绝。独占形参支持[写入范围](bootstrap-ranges.md)。`modifies` 与 `decreases` 检查类型、纯度和借用，生成物不执行这两类子句。自动证明仍由种子验证器负责。

## 两种发射器与架构复查

`Operand` 把根绑定和源码位置与延迟加载的局部槽分开。括号和字段投影即使已经生成中间值，也能追溯到原绑定。前端据此区分转交独占切片、短时共享读取和立即取得的副本。向量、切片和隐式读取共用 `access` 与 `release_loans`。嵌套调用只能释放本次调用取得的借用。所有权冲突在函数内完成语法和类型检查后报告，多处错误的首报顺序仍可能与种子不同。

两条路径都按值传递内部的地址与长度。C 路径给共享切片使用指向只读元素的指针，显式把下标和长度转成 `uint64_t`。[直接 ELF 路径](../bootstrap/backends/x86_64)在栈上保留两个机器字，按完整 64 位做无符号比较，通过后才移动地址。写入跨过右值中的调用时，栈上保留描述符和已检查的下标。数组仍受 65,536 字节上限约束。临时值和按值副本仍可能占用较多栈空间。

[切片回归](../tests/bootstrap/slices.rs)通过同一个 [Session](../tests/bootstrap.rs) 编译并运行二代产物，对照种子解释器。复查时补上了隐式读、端点保护、写入右值和括号投影的冲突检查，并将 C 生成物的符号比较警告作为测试错误。引入可存储引用或分离字段借用前需要重新论证作用域和别名规则。

## 重建与升级

编译器源码继续使用[数组版](bootstrap-arrays.md)可以解析的语法。初始打包依赖 Python、GNU binutils 和固定运行时，C 路径还需要宿主 C 编译器及运行时头文件。有旧二代 ELF 和完整新版源码时可直接执行 `./old < new.xeno > upgraded && chmod +x upgraded`。

沿用[从旧二代升级](bootstrap-observations.md#从旧二代升级)的脚本，设 `new=59aff75`，分别用数组版 `old=630ef31` 和只读切片版 `old=f8d1ec0`。每组用 `CC=gcc` 和 `CC=clang` 各跑一次。在脚本的 `cd "$work"` 前加入以下命令，取出该版测试中的独占切片程序。示例循环改为 `for name in inline_frame packet slice; do`。

```sh
git show "$new:tests/bootstrap/slices.rs" | python3 -c '
import sys
body = sys.stdin.read().split("fn slice_ranges(", 1)[1]
print(body.split("let source = \"", 1)[1].split("\";", 1)[0])
' > "$work/examples/verified/slice.vela"
```

移除临时种子后，两个旧版二代都在字节 75 拒绝独占切片样例。升级后，三份程序在两条路径都输出 `42`。四组升级中，过渡代、接着重建的两代与独立构建的新版二代在各自路径上逐字节一致。C 可执行文件仅在同一工具链内比较。以下是 Linux x86-64、Rust 1.99.1 和 GNU binutils 2.46 的实测值。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 107,873 | `e18e77c343879bf549d9e6761a0957bff5ecaabae4fe2b6af51256afef5f9568` |
| C 源码 | 315,797 | `78cd1f110cd286f3311e006cef87b89b2c620259d8f667045326c85e0fa681f8` |
| GCC 15.2.0 编译的 C 发射器 | 105,584 | `59037b6b3b0fd1a71ff7765b227f9709d82499fa31e6afe7d5d04b77962ea076` |
| Clang 21.1.8 编译的 C 发射器 | 121,248 | `a6fe27f0ce2dbbbaf75f13f08c724331dcb2f09024340d4da34db02fa5aaccd7` |

## 复验

```sh
set -eu
cargo build --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-target}/debug/xeno"
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test slices --test mut_slices \
        --test bytes --test arrays --test ownership --test entry_values \
        --test write_ranges --test records
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

两种工具链各通过 93 项测试和交叉重建。324 组动态窗口输入覆盖空区间、逆序、负数、`2^32` 和 `i64` 两端。标记字节区分端点、下标和写入右值，逐一核对输出、退出状态、陷阱原因与字节偏移。回归还覆盖八种整数的嵌套字段读写、按值副本和 65,536 字节数组末尾的循环更新。把证明子句换成等长空白后分别比较两种生成物。

额外本地抽样共 4,835 组类型、窗口、借用、写入和契约组合。直接二代、由它构建的 C 发射器、GCC 和 Clang 构建的 C 发射器均与种子一致，接受 1,533 组，拒绝 3,302 组，首个错误字节偏移一致。Clang 地址和未定义行为消毒器还覆盖了两种发射器的重建、上述动态窗口、八种宽度、容量上限和按值快照。

早期切片版本的测试夹具为[报文样例](../examples/verified/packed_frame.xeno)移除 `bytes::` 前缀并拼入 [bytes 标准库](../std/bytes.xeno)。[装入标准库后](bootstrap-stdlib.md)直接使用原文件，同样输出 `42`。用户包解析、项目构建、对外 C 接口、解释器、Wasm 和证明工具仍依赖种子。差分与固定点不能排除各代共有的缺陷。
