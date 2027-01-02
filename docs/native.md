# 原生后端与 C ABI

优化后端将检查过的结构化 IR 生成为 C11，调用宿主的 GCC 或 Clang 编译、链接。当前实测范围是 Linux x86-64 的 System V ABI，使用 GCC 15.2.0 和 Clang 21.1.8。生成代码依赖这两类编译器的溢出检查与陷阱内建操作。用 `CC` 指定一个可信编译器的可执行文件路径，默认使用 `cc`。编译选项固定为 `-std=c11 -O3`。

[独立链接](linking.md)分别支持可执行文件、共享库与[静态归档](static-libraries.md)。[自举驱动](bootstrap-driver.md)也能直接生成目标文件和头文件。应用可以使用[参数和本地文件](host.md)，库不可依赖进程入口。

## 先运行示例

在仓库根目录执行。以下命令共享一个新建的临时目录，避免覆盖项目文件。

```sh
cargo build --release
xeno="$PWD/target/release/xeno"
d=$(mktemp -d)
```

**从 C 调用 Xeno。** [数学库](../examples/ffi/math.xeno)把 `v_add` 导出为 C 符号。[C 调用者](../examples/ffi/caller.c)引用生成的头文件，用两个有符号整数调用该函数。成功时打印 `42` 并退出。

```sh
"$xeno" build examples/ffi/math.xeno --emit header -o "$d/xeno_math.h"
"$xeno" build examples/ffi/math.xeno --emit obj -o "$d/math.o"
cc -std=c11 -O3 -I"$d" examples/ffi/caller.c "$d/math.o" -o "$d/caller"
"$d/caller"
nm -g --defined-only "$d/math.o"
```

**从 Xeno 调用 C。** [Xeno 入口](../examples/ffi/use_host.xeno)声明 `c_add` 并传入 20 和 22。先检查[外部实现](../examples/ffi/host.c)，再显式允许链接。成功时打印 `42`。

```sh
"$xeno" build examples/ffi/use_host.xeno --release --allow-ffi \
    --link examples/ffi/host.c -o "$d/answer"
"$d/answer"
```

**检查无宿主对象。** `nm -u` 应无输出。下面的[独立入口](../examples/ffi/entry_x86_64_linux.s)调用目标文件的导出函数，用 Linux x86-64 退出系统调用报告答案是否为 42。退出状态 0 表示结果正确。只有测试入口使用该系统调用，目标文件自身不依赖 libc 或操作系统。这里只验收当前机器上的对象与独立链接，不涵盖设备启动、中断或其他架构。

```sh
"$xeno" build examples/ffi/math.xeno --emit freestanding -o "$d/bare.o"
nm -u "$d/bare.o"
cc -nostdlib -static examples/ffi/entry_x86_64_linux.s "$d/bare.o" -o "$d/run-bare"
"$d/run-bare"
```

**检查 C 输出。** 无外部依赖的[循环程序](../examples/count.xeno)可生成单个翻译单元，用系统 C 编译器独立重编译。该命令应输出 `42`。

```sh
"$xeno" build examples/count.xeno --emit c -o "$d/count.c"
cc -std=c11 -O3 "$d/count.c" -o "$d/count"
"$d/count"
```

## 声明与信任边界

```rust
extern "C" fn c_add(x: i64, y: i64) -> i64;

pub extern "C" fn v_add(x: i64, y: i64) -> i64 {
    return x + y;
}
```

- 导入声明以分号结束，无函数体。导出必须有完整函数体，使用 [Xeno 的显式返回和契约规则](language.md)。普通函数在 C 中具有内部链接，使用编译器分配的名称。
- 八种[定宽整数](integers.md)对应 `<stdint.h>` 中同宽同符号的整数，按值传递。无结果函数对应 `void`，空参数列表生成 `(void)`。[公开结构体](records.md)支持按值互调，可以包含嵌套结构体或[定长数组成员](arrays.md)。数组不能直接放在 C 函数的参数或返回类型位置。生成的 C11 声明检查字段和布局。[标注 `#[ptr_len]` 的切片形参](c-buffers.md)展开为元素指针与 `size_t` 元素数。拒绝布尔值、裸指针、借用返回值、其他聚合类型和可变参数。
- 同一程序不能重复声明同一符号。外部名称不可使用 `main`、以下划线或 `xeno_rt_` 开头的名字、C11 关键字、后端保留的标准类型、宏及常用库名。建议使用项目专属前缀。前端不枚举第三方库和目标平台的所有专有符号，集成方仍需检查最终链接。
- 常规对象和无宿主对象都要求至少一个导出。常规对象可保留 C 导入供最终链接解析。无宿主对象不允许 C 导入，额外使用 `-ffreestanding`，关闭栈保护和展开表。发布前要求 `nm -u` 结果为空，编译器可能生成的结构体拷贝由局部符号实现。执行失败时触发机器陷阱，不输出诊断。常规对象与可执行文件的陷阱会向标准错误写入源码字节偏移及原因，并以状态 1 结束整个进程，调用方不能当作普通错误返回值恢复。
- 解释器遇到任何 C 导入都会在执行前拒绝。原生可执行文件需显式提供可信链接输入。每个 `--link` 参数接受一个普通 `.c`、`.o`、`.a` 或 `.so` 文件。源码先编译为对象，再按指定次序交给链接器。直接传入的 `.c` 会强制包含生成的声明，签名不符时编译失败。预编译对象、共享库和静态库需要提供者按同一头文件、ABI 和工具链约定编译，链接器无法替代源级类型检查。
- 允许外部调用意味着信任该实现的类型、内存访问、副作用和返回行为。导入声明、链接成功或运行时契约检查都不能证明外部代码安全。编译器、链接器、构建环境和提供的文件也在信任范围内。

## 向量、文本和字节流

原生路径覆盖[当前标准库](standard-library.md)的 12 项内建操作和用 Xeno 编写的数值、对齐与[字节序函数](bytes.md)。以下示例反转包括零和非 UTF-8 字节的输入，输出应为 `ff 00 61`。

```sh
"$xeno" build examples/bytes.xeno --release -o "$d/reverse"
printf 'a\000\377' | "$d/reverse" | od -An -tx1
```

[C 运行库](../src/backends/c/runtime.h)编入单个翻译单元。文本借用静态字节串并记录字节数，输出使用长度，不把零字节当作结尾。读字节时区分 EOF 和读取错误，写入范围为 0 至 255。无宿主模式可以对静态文本做长度和下标运算，支持从定长数组、已有切片和显式 C 参数借用连续存储。整份程序出现向量、向量借用、动态分配或 I/O 都会被拒绝。

向量槽包含数据指针、元素数和容量。扩容检查字节数，失败时陷阱。按值读取向量会转移该槽，原槽立即清空。重新赋值先求出右值，再释放旧值。共享或独占的借用参数只是调用期间的指针，借用者不释放其目标。块正常退出会释放块内所有者，所有提前返回都经过函数出口释放仍持有的向量。退出进程的陷阱不承诺逐层清理。运行库中的指针和结构体属于内部表示，不能用于公开 C ABI。验证器遇到 C 导入会在调用求解器前拒绝整个程序。

## 实现与复验

[生成器](../src/backends/c/mod.rs)按从左到右的顺序发出独立语句保存中间结果，用条件分支保留短路逻辑。前置条件在函数入口执行，所有返回共用后置检查。循环每次判断前都检查不变量。布尔值仅在内部使用。加、减、乘和取负通过[编译器内建检查](https://gcc.gnu.org/onlinedocs/gcc/Integer-Overflow-Builtins.html)，除法和余数在运算前分别排除零除数与最小负数除以负一，符合[整数语义](adr/0002-integer-semantics.md)。

[构建器](../src/linker/mod.rs)把链接文件解析为绝对路径，直接调用编译器，不经 shell。中间文件位于输出目录下独立的临时目录，成功后才重命名为最终产物。Rust 调用方先用 `compile` 获得程序，再使用 `Program::has_c_imports`、`Program::c_header`、`Program::emit_c` 和 `Program::build_native`。目标由 `NativeTarget::{Executable, Object, Freestanding}` 选择。

[原生集成测试](../tests/native.rs)检查真实进程、字节位置、C 参数和返回值、符号表、调用顺序及错误路径。下面的命令分别选择默认编译器和 Clang。运行时的栈和资源限制由宿主决定。测试成功只说明这些案例成立，仍需独立比较性能并验证机器码的语义保持。

```sh
cargo test --test native
CC=clang cargo test --test native
```

本机还用 GCC 的 AddressSanitizer、UndefinedBehaviorSanitizer 和泄漏检测重跑了 12 项生成程序的测试。脚本只对可执行文件测试启用这些运行库，避免给无宿主对象引入依赖。

```sh
cat > "$d/checked-cc" <<'EOF'
#!/bin/sh
exec cc -fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer -no-pie "$@"
EOF
chmod u+x "$d/checked-cc"
ASAN_OPTIONS=detect_leaks=1:halt_on_error=1:abort_on_error=1 \
UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1 \
CC="$d/checked-cc" cargo test --test native -- \
    arithmetic_matches short_circuit preconditions_postconditions c_callbacks \
    unit_calls loops_recompute reverse_program binary_io strings_preserve \
    vector_mutation vector_traps repeated_vectors
```
