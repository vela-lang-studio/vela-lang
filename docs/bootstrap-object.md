# Xeno 自举生成 Linux x86-64 目标文件

Xeno 编写的原生后端可以把程序编译为 ELF64 `ET_REL`。把这个编译器自身编译成目标文件，分别链接为 PIE 和静态可执行文件，运行两者再次编译自身，得到相同的目标文件。发射器也支持应用、带 C 导出的库、C 回调、静态归档和共享库的链接输入。

这里记录从 `acaa7c1` 升级至 `2abb92f` 的发射器，以及 `ea54af7` 的回归测试。这个节点通过 `compile_object` 选择对象输出。[流式入口](../bootstrap/cli/stream.xeno)默认仍生成可直接运行的 ELF。[测试入口](../tests/bootstrap_object.rs)只替换最后的 `main`，保留同一前端、类型表、所有权检查、标准库、原生后端和固定运行时。项目命令行、头文件生成、归档和最终链接各有独立的入口。

## 生成与链接

下列命令在 Linux x86-64 上运行。需要 Rust 和 Cargo 的锁定依赖、Python 3、GNU binutils、支持静态链接的 C 工具链和可执行的临时目录。在使用独立缓存盘时先设置 `TMPDIR`、`CARGO_TARGET_DIR`、`XENO_CACHE_DIR`。`CC` 可选 `gcc` 或 `clang`。

```sh
set -eu
cc=${CC:-gcc}
work=$(mktemp -d)
git archive 2abb92f bootstrap std examples/ffi scripts/bootstrap-native-source.py \
    src/backends/x86_64/runtime.S | tar -x -C "$work"
cargo build --offline --locked --bin xeno --target-dir "$work/seed"
cd "$work"
scripts/bootstrap-native-source.py > compiler.xeno
python3 - <<'PY'
from pathlib import Path
source = Path("compiler.xeno").read_text()
stream = Path("bootstrap/cli/stream.xeno").read_text()
assert source.count(stream) == 1
main = "fn main(){let image=compile_object(read_source());publish_image(&image);return;}"
Path("objects.xeno").write_text(source.replace(stream, main))
PY
./seed/debug/xeno build compiler.xeno -o stage1
./seed/debug/xeno build examples/ffi/math.xeno --emit header -o xeno_math.h
rm -r ./seed
PATH=/nonexistent ./stage1 < objects.xeno > emit
chmod +x emit
PATH=/nonexistent ./emit < objects.xeno > emit.o
"$cc" -pie emit.o -o pie
PATH=/nonexistent ./pie < objects.xeno > pie.o
cmp emit.o pie.o
"$cc" -static pie.o -o static
PATH=/nonexistent ./static < objects.xeno > static.o
cmp pie.o static.o
sha256sum emit.o pie.o static.o

PATH=/nonexistent ./static < examples/ffi/use_host.xeno > app.o
readelf -hSWrs app.o
"$cc" -pie app.o examples/ffi/host.c -o app
./app

PATH=/nonexistent ./static < examples/ffi/math.xeno > math.o
ar crsD libmath.a math.o
"$cc" -shared -Wl,-z,defs,-z,text math.o -o libmath.so
for lib in libmath.a libmath.so; do
    "$cc" -I. examples/ffi/caller.c "$PWD/$lib" -o client
    ./client
done
printf '%s\n' "$work"
```

三个示例均输出 `42`。`readelf` 能看到 `app.o` 的 `main`、未定义的 `c_add` 与指向它的 `R_X86_64_PLT32`。`xeno_math.h` 只给示例里的 C 调用方使用。用 `strace -f -e execve,execveat ./static < objects.xeno > traced.o` 复测时，只有 `./static` 自身的一次执行，输出与 `emit.o` 一致。

编译错误以状态 1 退出，并在标准输出报告 `#error byte` 和源位置。运行时陷阱将原因和源位置写到标准错误。调用者应在成功退出后再读取或发布目标文件，输入输出失败可能留下不完整文件。

## 实现与可信基

[原生后端清单](../bootstrap/backends/x86_64/sources)把代码写入、目标文件、调用约定和外部缓冲区分别组织。前端收集签名并检查全部函数。原生程序和目标文件共用表达式与控制流发射逻辑。对象模式在所有函数体通过检查后添加 C 入口与导入适配代码。

- [目标文件](../bootstrap/backends/x86_64/object.xeno)写入小端 ELF64，机器类型为 `EM_X86_64`。`.text` 包括运行时、私有函数和 C 入口。内部调用用已知相对位移连通。`.symtab` 只公开应用的 `main`、声明的 C 导出和存在调用点的 C 导入。`.note.GNU-stack` 标记不需要可执行栈。未使用的声明不要求链接器提供实现。
- [调用适配](../bootstrap/backends/x86_64/abi.xeno)按 [System V AMD64 调用规则](https://www.ucw.cz/~hubicka/papers/abi/node10.html)处理现有整数子集。Xeno 内部仍从左到右入栈。整数参数按顺序占 `rdi`、`rsi`、`rdx`、`rcx`、`r8`、`r9`，溢出部分上栈。按自然对齐的整数字段、嵌套记录和定长整数数组组成的公开结构体可按值传递。至多两个八字节的值只有在寄存器足够时整体使用寄存器。其他结构体整体上栈。大于 16 字节的结果由调用方给出存储地址，导出只写回声明大小。
- [缓冲区](../bootstrap/backends/x86_64/buffers.xeno)将每个 `#[ptr_len]` 切片展开为独立的指针和元素数，两者可以跨寄存器和栈。先按声明顺序检查每段长度、非空段指针、对齐和末地址回绕。然后比较包含独占借用的非空字节区间，最后运行前置条件。检查失败使用导出函数名的字节偏移。一次调用只生成一份区间扫描循环，代码大小随形参数量线性增长，扫描时间最坏为平方级。有效分配、元素类型、存活时间、可写性和跨回调别名仍依赖 [C 调用者约定](c-buffers.md)。
- C 调用点经私有适配代码实现栈对齐，每个有调用点的外部函数只需一个 `R_X86_64_PLT32`。当前使用参数或目录锁的应用需要私有 24 字节 `.bss`。三字依次保存参数个数、参数地址和加一后的锁描述符，零表示未持锁。每次从 C 进入时用 `R_X86_64_PC32` 取得这块状态，保存并恢复 C 调用者的 `r12`。无 `main` 的库拒绝 `env` 和 `fs` 操作。独立执行路径在入口从初始栈读取参数并在栈上构造相同状态。
- [打包器](../scripts/bootstrap-native-source.py)按 `XENO_BOOTSTRAP_OBJECT=1` 一次汇编[固定运行时](../src/backends/x86_64/runtime.S)，包含五个缓冲区错误出口。该选项只用于自举打包。本次修改前后，用种子选项生成的运行时汇编目标文件相同。编译每个 Xeno 输入时由 Xeno 代码直接产生指令、符号和重定位，不执行宿主编译命令。

调用约定只覆盖现有的八种定宽整数、无返回值、符合条件的按值结构体和标记过的借用切片。顶层数组、拥有向量和返回借用不能穿过 C 接口。本节点的外部工具负责最终链接和归档。未新增无宿主对象、异常展开、调试信息或独立的机器码证明。保留运行时 Linux 系统调用、栈空间、外部 C 及装载器的假设。目标文件受 2 GiB 以内相对位移和最终链接布局限制。

## 升级与固定点

在 `acaa7c1` 与 `2abb92f` 分别归档 `bootstrap`、`std`、`scripts/bootstrap-native-source.py`、`src/backends/x86_64/runtime.S` 和 `src/backends/c`。按[直接原生自举](bootstrap-native.md)和 [C 自举](bootstrap.md)的流程分别用脚本默认参数和 `--c` 打包。种子只用于建立各版第一代。用旧二代编译新版编译器，接着连续重建两次，与独立新二代比较。C 路径每轮使用 `"$CC" -std=c11 -O3 -I"<版本目录>/src/backends/c" -x c - -o <程序>` 从标准输入编译生成的 C 源。

再将上面的 `objects.xeno` 交给旧版直接二代、新版直接二代和旧版 C 二代。旧版 C 二代输出 C 源，需要同样的宿主编译步骤。分别运行三个生成的编译器，以 `objects.xeno` 为输入生成自身的目标文件，再按上例经 PIE 和静态链接各重建一轮。五份目标文件逐字节相同。旧代和新代编译出的首个可执行发射器本身字节有差异，比较的是它们生成的对象。

以下为 Linux x86-64、GCC 15.2、Clang 21.1.8、GNU binutils 2.46 实测结果。更新源码、打包顺序或工具版本后应比较同一轮连续重建的产物。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF 二代 | 176,701 | `98a8b559c297d94f6d8c8a95c70eef2f3e031a377167f5593de04acb973c450d` |
| C 源 | 499,795 | `a7fec3d089cb30f6b99259f59b4f793a67b2613bd8aa04e384ece410dcb6c530` |
| GCC 编译器 | 155,712 | `3d1e7afe4f11ae41149695abc2f81831e7b91fc8c08716da47bb9d5832beb97f` |
| Clang 编译器 | 179,416 | `d28daa5b1ce299a1abc471f3e7c4ec8c505a5926edc669e99eb855ee8f465ef9` |
| 对象发射器的自身目标文件 | 177,128 | `625a09c7c9e5ceae0050984f2b5876dbd4447b8582f55cd7b7521268efe707cb` |

## 回归与复查

在仓库根目录运行。八组共 142 项在两种宿主编译器下分别通过，自举脚本的源码变更和交叉重建均通过。

```sh
set -eu
cargo build --offline --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-$PWD/target}/debug/xeno"
for CC in gcc clang; do
    export CC
    cargo test --offline --locked --test bootstrap --test bootstrap_object \
        --test bootstrap_project --test bootstrap_lock --test host \
        --test linking --test c_buffers --test native
    scripts/bootstrap-native.sh --cross
    scripts/bootstrap.sh
done
```

[应用测试](../tests/bootstrap_object.rs)覆盖真实进程参数、从 C 回调恢复寄存器、静态链接的编译器编译独立样例及多轮重建。[链接测试](../tests/bootstrap_object/linking.rs)检查多包同名隔离、未解析导入、按需提取归档成员和两层共享库依赖。[调用测试](../tests/bootstrap_object/abi.rs)和[缓冲区测试](../tests/bootstrap_object/buffers.rs)使用种子生成的 C 声明作为外部对照，验证八种元素宽度、17 字节返回值、嵌套数组、切片边界和错误先后。`header` 与 `wire` 客户端分别遍历 8 和 18 个合法偏移处的全部 16 位值。

另用临时独立 C 客户端对照 40 个结构体大小与 0 至 8 个前置整数参数。大小包括 1 至 32、63、64、129、257、4095、4096、4097 和 65536 字节。先由 C 导入修改末字节，再由 Xeno 导出修改首字节，逐字节检查结果和原始输入。360 种布局与直接发射、自举 C 发射、GCC、Clang、客户端 `-O0` 和 `-O3` 组合，合计 2,880 组通过。以上仅为有限输入上的实测。

架构复查将地址布局集中到 `system_layout`，避免导入、导出和缓冲区检查各自分配寄存器。符号编号在写入记录时计算，重定位复用当时的编号。测试还复现了 C 回调临时改写 `r12` 导致程序读取错误参数的问题，改成私有参数区后，PIE、非 PIE 和静态可执行文件均返回预期结果。
