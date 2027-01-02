# 整数向量

[完整示例](../examples/verified/owned_bytes.xeno)把一个 `u16` 拆成高低两个字节，原地交换第一个字节，移动整个向量，最后弹出第二个字节。对返回值的证明同时需要知道原有顺序、写入范围和所有权移动的效果。

```xeno
fn word_bytes(word: u16) -> Vec<u8>
    ensures vec::len(&result) == 2;
    ensures vec::get(&result, 0) == u8(word >> 8);
    ensures vec::get(&result, 1) == u8(word & u16(0xff));
{
    let mut data = vec::new(u8);
    vec::push(&mut data, u8(word >> 8));
    vec::push(&mut data, u8(word & u16(0xff)));
    return data;
}
```

[标准库](standard-library.md)定义构造、长度、读写和追加弹出操作。[设计决定](adr/0009-typed-vectors.md)说明元素类型、逻辑大小和物理大小。`Vec<u8>` 可以直接存储任意字节。`Vec<i8>` 和它的原生宽度相同，但读取后负值的行为不同，不能在函数参数、返回值或赋值中互换。`Vec<T>`、`&Vec<T>` 和 `&mut Vec<T>` 分别表示所有者、共享借用和独占借用，不能通过索引或转换取得裸指针。跨 C 接口使用[带元素数量的借用](c-buffers.md)，不传递向量本身。向量操作依赖分配器，不能用于无宿主目标。

单次调用需要连续元素时，可从向量取得[切片](vector-windows.md)。[自举编译器](bootstrap-vectors.md)也能构造和移动八种整数向量。

## 复现语义和证明

在 Linux x86-64 上使用仓库[测试工具](../README.md)和 util-linux 的 `prlimit`。设置 `CC=clang` 可复查另一条 C 编译路径。

```sh
set -eu
cargo test --offline --locked --test typed_vectors --test fast_loop_cost --test incremental
cargo build --release --offline --locked
v=target/release/xeno
d=$(mktemp -d)
src=examples/verified/owned_bytes.xeno
"$v" verify --total --emit-smt "$d/bytes.smt2" "$src"
z3 "$d/bytes.smt2" | sort | uniq -c
"$v" run "$src"
"$v" run --jit "$src"
"$v" build "$src" --total -o "$d/direct"
"$d/direct"
"$v" build "$src" --release --total -o "$d/optimized"
"$d/optimized"
"$v" build "$src" --emit wasm --total -o "$d/main.wasm"
node scripts/wasm.cjs "$d/main.wasm"
lean proof/Mask.lean
```

各执行路径都输出 `42`。种子验证器为三个函数生成 52 项查询。独立 Z3 重放得到 3 项可满足、49 项不可满足。[序列模型](heap-proof.md)用 64 位下标和长度，字节元素的读函数返回 8 位位向量。`old` 读取入口快照。`modifies data[at..at + 1];` 限制实际写入范围，调用者可继续使用未触及的低字节。对独占参数的下标后置条件，先写明足以保证读取安全的长度条件。总正确性覆盖受检 IR，假定资源足够。分配、释放、地址计算和完整的目标代码还没有机器码证书。

## 存储与增长

| 路径 | 已初始化元素的位置 | 增长与检查 |
| --- | --- | --- |
| Linux x86-64 [直接 ELF](../src/backends/x86_64/vector.rs) | 16 字节头部之后，步长为 1、2、4、8 字节 | 首次映射 4096 字节，容量不足时按映射字节数翻倍。先检查下标和长度，再寻址。读取时按符号扩展 |
| [C 后端](../src/backends/c/runtime.h) | `T` 的连续存储 | 首次分配四个元素。增长前检查整数上界，按元素字节数申请空间。扩容后更新所有者 |
| [解释器](../src/backends/interpreter/mod.rs)和 [Wasm GC](wasm.md) | 统一的 64 位槽 | 按静态类型检查运算、转换和调用。Wasm 物理长度仍受 32 位索引及引擎限制 |

[运行时](../src/backends/x86_64/runtime.S)负责改变映射、更新所有者和保留正要写入的值。字节向量首个映射可放 4080 个元素，64 位向量为 510 个。已有自举编译器继续使用 64 位入口。以 `2eba4c5` 的原生二代编译 `096486c` 的打包源码，过渡代为 107967 字节。再重建两次得到相同的 107983 字节 ELF，与新版种子独立构建的二代一致，SHA-256 为 `1f2627b6b7d31c75304be0182f73354efb9ddab971d5cd057c8be5f3d4973e2c`。此版本的自举子集只支持 `Vec<i64>`。

[回归](../tests/typed_vectors.rs)用不同位置的元素检查跨页增长、替换已有所有者和逆序弹出。C 测试在旧分配仍然有效时申请新存储，复制后才释放，保证每次增长都要更新地址。追加 1025 个字节后的最大一次分配为 2048 字节。直接 ELF 在 4 MiB 地址空间上限中追加一百万个字节并逆序读取，校验和 127493856。该上限用于确认紧凑存储，不能推导出其他系统的内存需求。

## 运行耗时

[测量程序](../benchmarks/packed_vectors.py)每次从标准输入读一个字节 `x`，逐项追加 `(i + x) & 255`，逆序弹出并按 `i64` 累加。四种宽度各 4000013 项。输入 17 和 59 分别应输出 510000299 和 510000845。使用直接 ELF、优化 Xeno 和启用溢出检查的优化 Rust 的全部六种顺序，每种顺序两个输入，重复四轮，每组 48 次。每次包含进程启动、分配和释放。全部校验输出。

在 i5-14490F 逻辑 CPU 4 上测量，Linux x86-64、rustc 1.99.1、GCC 15.2、Clang 21.1。表中为毫秒中位数，最后两列用各组未取整的中位数除以该组 Rust 中位数。C 编译器仅影响优化 Xeno。执行时有并发构建，尤其 Clang 组的 `u8` 三者都变慢。应在组内比较。原始数据含编译器摘要和全部运行样本。

| 组 | 类型 | 直接 ELF | 优化 Xeno | 优化 Rust | 直接 / Rust | 优化 / Rust |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| [GCC](../benchmarks/packed_vectors/gcc.json) | u8 | 4.806 | 3.791 | 4.869 | 0.987 | 0.779 |
| GCC | u16 | 6.056 | 5.158 | 6.193 | 0.978 | 0.833 |
| GCC | u32 | 8.478 | 7.651 | 8.673 | 0.977 | 0.882 |
| GCC | u64 | 13.722 | 12.769 | 13.787 | 0.995 | 0.926 |
| [Clang](../benchmarks/packed_vectors/clang.json) | u8 | 8.634 | 6.865 | 8.233 | 1.049 | 0.834 |
| Clang | u16 | 6.126 | 5.980 | 6.292 | 0.974 | 0.950 |
| Clang | u32 | 8.512 | 8.279 | 8.745 | 0.973 | 0.947 |
| Clang | u64 | 14.751 | 14.382 | 14.583 | 1.012 | 0.986 |

此前 `c629ded` 的[首轮 GCC](../benchmarks/packed_vectors/before-gcc.json)与[首轮 Clang](../benchmarks/packed_vectors/before-clang.json)对照中，直接 ELF 为 Rust 的 1.035 至 1.252 倍。热循环里 `i64` 值与非负常量按位与之后，若整个区间都落在目标类型范围内，`8e5a50e` 会省去重复的转换检查。保留原操作数求值、内层溢出和可能失败的转换。对低 32 位以内的掩码可用一条零扩展或按位与指令。

[八条 Lean 定理](../proof/Mask.lean)证明非负掩码上界、32 位按位与后零扩展、三种低位掩码和三种窄化的值恒等式。将 `0xff` 改成 `0xfe` 时，Lean 4.19 给出反例 `2^64 - 1`。[实际 ELF 测试](../tests/fast_loop_cost.rs)另外检查指令长度、负数、写入后失效的区间、提前失败和输入次数。定理没有证明区间传播或指令解码正确。此负载的结果不能推出任意程序的性能上界。

```sh
cargo build --release --offline --locked
export XENO="$PWD/target/release/xeno"
python3 -B benchmarks/test_bench.py
python3 -B benchmarks/loop_cost_check.py "$XENO"
for cc in gcc clang; do
    CC="$cc" taskset -c 4 python3 -B benchmarks/packed_vectors.py > "$cc-vectors.json"
done
```
