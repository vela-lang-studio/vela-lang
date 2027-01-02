# 给 Xeno 静态应用保留符号

对应[核心诉求](requirements.md) V09c、V09d、V10、V13 至 V18。自举工具链的独立链接命令 `xeno link --emit exe --keep-symbols` 给静态应用保留已解析的全局符号。这样可以用[链接后函数复验](bootstrap-linked-function.md)检查 Xeno 客户端实际链接进去的受证指令。默认链接继续省略节表。

## 用 Xeno 调用受证函数

在仓库根目录使用新版[自举工具链](bootstrap-toolchain.md)和 Lean。客户端通过 C ABI 调用 `successor`。生成客户端对象时显式允许外部调用。

```sh
set -eu
work=$(mktemp -d)
src=proof/examples/successor.xeno
proof=proof/examples/successor.lean
cat > "$work/client.xeno" <<'XENO'
extern "C" fn successor(x: i64) -> i64;
fn main() -> i64 { return successor(41); }
XENO
xeno build "$src" --emit certified-obj --proof "$proof" -o "$work/successor.o"
xeno build "$work/client.xeno" --allow-ffi --emit obj -o "$work/client.o"
xeno link --emit exe --keep-symbols "$work/client.o" "$work/successor.o" -o "$work/client"
xeno verify "$src" --object "$work/successor.o" --linked "$work/client" --proof "$proof"
"$work/client"
```

复验成功会报告 `matched 121 linked function bytes` 和标识整个程序文件的 `linked image sha256`。独立运行客户端会打印 `42`。两项检查分别覆盖文件中的受证指令和这次调用结果。调用方遵守前置条件、加载后内存和应用其余代码仍需要独立保证。

也可以先生成[静态库](static-libraries.md)。同一例子中只提取定义 `successor` 的成员，最终可执行文件与直接链接对象的输出逐字节相同。

```sh
xeno link --emit static "$work/successor.o" -o "$work/libproof.a"
xeno link --emit exe --keep-symbols "$work/client.o" "$work/libproof.a" -o "$work/from-archive"
cmp "$work/client" "$work/from-archive"
```

## 选项与文件布局

- 该选项只用于自举驱动的独立 `link --emit exe`，接受对象与静态归档。重复选项、`build`、共享库输入及静态库或共享库输出都会拒绝。已有输出文件保持原样。
- [链接器](../bootstrap/linker/image.xeno)仍按已有规则提取成员、解析强弱定义并应用重定位。[符号写入](../bootstrap/linker/elf64/retained.xeno)只使用最终全局定义，保留绑定、类型、可见性、地址和大小。局部符号、未提取的归档成员与调试信息不在保留范围内。
- 对同一组静态输入，原文件范围内只更新 ELF 头的节表字段。追加的普通符号表、字符串表、节名表和节表都在装载段声明的文件范围之后。只读可执行段继续包含入口、指令和只读数据。若有零初始化数据，保留单独的可写段以及对应的 `.bss` 节，文件支持的段长度仍为零。
- 保留符号会增加文件大小，也会公开全局定义的名称。无需复验时可继续使用默认紧凑输出。

## 复验条件与证据

当前 Linux x86-64 静态应用采用无解释器、无动态段的 `ET_DYN`。[Xeno 复验器](../bootstrap/linker/elf64/function.xeno)只接受能够按该布局重建的静态应用。重新生成头部、程序头、节名表与节表后逐字节比较。[种子读取器](../src/linker/elf64/retained.rs)独立核对相同的字段和布局。两者还须通过原有的强定义、节范围、只读可执行映射及指令比对。普通动态程序即使缺失动态符号表，也不能仅凭普通符号表通过。没有节表的默认输出会被拒绝。

[回归测试](../tests/bootstrap_retained.rs)覆盖 Xeno 客户端、带 8 KiB 零初始化数据的 C 客户端、归档选择、输出保护，以及损坏的头部、节表、动态表与指令。只提供弱定义时，客户端打印 `40`，复验拒绝该定义。再加入受证强定义后，客户端打印 `42`，复验成功。以下命令分别用 GCC 和 Clang 生成样本，每轮均通过 24 项回归。

```sh
CC=gcc cargo test --locked --test bootstrap_retained --test bootstrap_linked
CC=clang cargo test --locked --test bootstrap_retained --test bootstrap_linked
```

另以[十六份受证函数](bootstrap-certificates.md)创建静态归档，用 GCC 与 Clang 分别编译 [C 客户端](../proof/examples/linked.c)。每种编译器各链接普通版和增加 8 KiB 零初始化数据的版本。四个程序均可执行，自举复验器在每个映像内逐件核对了 6,235 个指令字节。

## 架构复查

本轮 `improve-codebase-architecture` 复查发现初版为动态链接多复制了一次节表。现在[共享写入函数](../bootstrap/linker/elf64/sections.xeno)直接向指定缓冲区写入节名表、对齐填充和节表。静态复验只需重建头尾的元数据。整理前后的 12 份产物逐字节相同。

默认驱动与基点 `74ecfd2` 分别生成的客户端对象、静态库、共享库、静态应用、动态应用和源码直接构建的应用逐字节相同。新旧驱动互相链接对方的编译器对象，都能重现该版本的工具链。`afb27dc` 上的三代自举编译器与独立重链接结果一致，大小均为 1,703,936 字节。保留符号的版本增加 480 字节，也能重建同版的默认工具链。

合入商余优化、映像摘要和独立读取器后，在 `b46a01d` 上从种子和已有自举驱动分别重建。七包直接产物、后续重建以及对象重新链接均为 1,654,784 字节，SHA-256 为 `695a231b7803a97521147f51c7a6e60092c2dc4eb1621e3a4734094989de2663`。保留符号的程序为 1,655,264 字节。它与 GCC、Clang 生成的两款优化编译器都能独立重建完全相同的直接产物。两种配置下的 102 项链接回归都包含真实静态客户端的跨实现长度、摘要和错误布局对照。
