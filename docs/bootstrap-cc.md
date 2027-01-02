# 自举工具链调用宿主 C 编译器

[Linux 宿主适配](../bootstrap/cli/toolchain/linux_cc.xeno)把 C 编译和最终链接分成两次独立调用。每一步只返回已经复查的字节。调用者负责选择入口、生成 C 和头文件、检查外部链接输入、决定验证范围和发布结果。当前主机和原生目标均为 Linux x86-64。

## 优化应用

[统一工具链](bootstrap-toolchain.md)接受 `build [输入] --release [--cc 绝对路径] [-o 新文件]`。输入可为单文件、项目目录或 `Xeno.toml`，入口须为应用。项目也可使用 `--locked --offline`。不指定输出时遵循[默认名称与单文件发布](bootstrap-output.md)。无外部输入时可以选择 `--verified` 或 `--total`。验证和代码生成读取同一份项目快照，验证失败不会启动编译器。

使用已有的自举编译器，将环境变量 `X` 设为绝对路径，在仓库根目录运行。

```sh
set -eu
d=$(mktemp -d)
"$X" build examples/offline --locked --offline --release --total -o "$d/app"
test "$("$d/app")" = 42
"$X" build examples/ffi/use_host.xeno --release --cc "$(command -v clang)" \
    --allow-ffi --link examples/ffi/host.c -o "$d/host"
test "$("$d/host")" = 42
```

[优化构建入口](../bootstrap/cli/toolchain/release.xeno)先选定真实输出位置及有序链接输入。`c::executable` 在[后端](../bootstrap/backends/c/library.xeno)检查导入许可和实现来源，再生成内含运行时的 C11。宿主 C 编译器生成 `ET_REL`，单独调用链接阶段得到可执行文件。两份字节各自检查。`--emit c` 允许把链接留给后续命令，`--release` 必须完成最终链接。

使用 `--link` 要显式提供 `--allow-ffi`，导入也必须提供链接输入。外部 C 与源码验证不能同时选择。可多次传入 `.c`、`.o` 和带索引的 `.a`，按[用户顺序](bootstrap-cc-order.md)链接。允许在其后传入[共享库](bootstrap-cc-dynamic.md)，支持 `.so` 和数字版本后缀。受信任的编译器、外部源码、归档、依赖和运行时加载器影响最终行为。普通优化应用没有受证后端的机器码结论。

## 无宿主目标文件

[统一工具链](bootstrap-toolchain.md)的 `build --emit freestanding` 接受单文件或项目，可用 `--lib` 选取项目库。至少定义一个 `pub extern "C"` 函数。这个目标只导出 C 接口，即使文件中另有 `main` 也不会加入进程入口。允许标量、文本、记录、定长数组和切片。所有函数都受检查，包括未调用的定义。禁止 C 导入、向量、输入输出及宿主操作。不能传入 `--link`。

已有自举工具可将其绝对路径放在 `X`。下例先由 Xeno 检查源码和生成对象，再静态链接无运行库的汇编入口。

```sh
set -eu
work=$(mktemp -d)
"$X" build examples/ffi/math.xeno --emit freestanding --cc "$(command -v clang)" -o "$work/math.o"
test -z "$(nm -u "$work/math.o")"
gcc -static -nostdlib examples/ffi/entry_x86_64_linux.s "$work/math.o" -o "$work/bare"
"$work/bare"
scripts/bootstrap-freestanding.sh "$X"
```

`--verified` 和 `--total` 先在同一份源码上检查契约，失败时不启动 C 工具。得到的对象依赖 C 编译器正确性。需要逐条核对实际指令时请使用[受证对象](bootstrap-certificates.md)并遵守该子集的约束。

## 编译与链接接口

| 接口 | 输入 | 成功时返回 |
| --- | --- | --- |
| `driver_cc_compile(cc, source, bare)` | 完整 C 源码字节，`bare` 选择无宿主模式 | 已检查的 ELF 可重定位目标文件 |
| `driver_cc_host(cc, header, path)` | 生成的 C 声明和外部 C 文件的绝对路径 | 强制预包含声明后编译的 ELF 可重定位目标文件 |
| `driver_cc_link(cc, object, args)` | 程序目标文件或驱动自己生成的对象归档，以及逐项以 NUL 结束的可信链接参数 | 带入口的 ELF 可执行文件 |
| `driver_cc_link_files(cc, inputs, args)` | 按顺序交错的目标字节与绝对归档路径，以及其余链接参数 | 完成一次最终链接的 ELF 可执行文件 |

除 `bare` 为 `bool` 外，输入均为 `&Vec<u8>`，返回值为 `Vec<u8>`。空 `cc` 选用 `/usr/bin/cc`。显式指定时只接受绝对可执行文件路径。路径不含 NUL。与 [JIT](bootstrap-jit.md) 一样，工具路径禁止等号，因为 GNU `env` 会把它解释成环境变量赋值。宿主源码路径可以含等号、逗号和空格。

两个编译入口共用 `-std=c11 -O3 -pipe -c -x c`。普通编译通过标准输入传入 C。编译外部文件时，标准输入传入头文件，`-include /proc/self/fd/0` 在读取外部定义前检查声明，源码仍按原路径解析局部头文件。无宿主编译增加 `-ffreestanding -fno-stack-protector -fno-asynchronous-unwind-tables -fno-unwind-tables`。调用者须在源码阶段拒绝不允许的宿主操作，包括没有被调用的函数。编译器可能把大结构体复制降为 `memcpy` 调用，相关源码需同时提供[局部复制实现](../src/backends/c/record_copy.h)。

单输入链接入口从 `/proc/self/fd/0` 读取一种主输入。单个目标文件直接链接。多个需要无条件参与链接的对象先由[自举归档器](../bootstrap/linker/archive.xeno)生成带索引的常规静态库，仅对这个归档启用 `--whole-archive`。在处理 `args` 之前恢复原来的按需提取规则。调用者须保证 `args` 只含按构建计划生成的参数，包括已检查的绝对文件路径和装载路径。禁止把任意用户参数直接接到这组字节上。

## 状态和字节都要复查

两个编译入口及单输入链接通过 [`process::run`](process.md) 传递原始参数、输入和捕获输出。归档先于 C 文件时，`driver_cc_link_files` 采用 [`process::run_files`](process.md#给工具传多份独立文件)，每份独立对象占一个临时描述符。工具接收固定输出路径 `/proc/self/fd/1`，对应本次调用的匿名内存文件。驱动不构造 shell 命令，也不把用户目标路径传给编译器。工具警告和错误保留在标准错误。状态非零时丢弃捕获的字节并报告失败。若进程调用本身返回负数，驱动还报告宿主错误编号。描述符耗尽时额外标明 `too many open files`。Clang 和 GNU ld 可能在失败后尝试删除描述符路径，宿主会拒绝这次删除，原诊断仍可见。

`/usr/bin/env` 清除 `LD_RUN_PATH`，把工具搜索路径设为 `/usr/bin:/bin` 以便找到汇编器和链接器，并保留 `TMPDIR`。GCC 链接期间仍可能在临时目录独占新建随机命名的辅助文件。调用者要保证临时目录、编译器、宿主环境和外部代码可信，输入文件在读取期间保持稳定。这里没有资源隔离或超时。

[ELF 复查](../bootstrap/linker/elf64/artifacts.xeno)复用[目标平台规则](../bootstrap/linker/linux_x86_64/entry.xeno)和[现有 ELF 读取器](../bootstrap/linker/elf64/reader.xeno)。可重定位对象须具有匹配的机器、字节序、ABI 和有效的节表。无宿主目标还须有函数导出，符号表除保留的空项外不能有未定义引用，弱符号也不例外。

链接结果允许固定地址应用和带解释器的 PIE。入口必须落在可执行装载段中有实际文件字节的位置。若文件声明了节表，还要复查表和节的范围。因此工具即使返回零，空输出、截断的节表、错架构、共享库或失效入口也会失败。这些是格式检查。C 编译器、链接器、外部实现、指令行为和动态加载器仍受信任，源码证明不能替代整条链路的证明。

## 独立复验和架构复查

在仓库根目录执行，需有 GCC、Clang、GNU binutils、Python 3 和已准备好的种子依赖。

```sh
cargo test --offline --locked --test bootstrap_cc --test bootstrap_linker --test packaging
cargo test --offline --locked --test selfhost a_locked_multi_package_toolchain
```

在 `9569a23` 上，GCC 15.2、Clang 21.1 和 GNU ld 2.46 环境通过 [10 项适配测试](../tests/bootstrap_cc.rs)、29 项自举链接测试、5 项分包测试及 1 项统一工具链连续重建测试。适配测试通过[独立 Xeno 入口](../tests/bootstrap_cc/driver.xeno)调用三个接口，覆盖合法警告、错误声明、跨编译器链接、归档成员选择、无宿主汇编入口，以及工具异常、空产物和截断产物。

另用二代驱动编译同一适配入口和 C 发射器。对 [C 调用示例](../examples/ffi/use_host.xeno)生成 C 源与头文件并编译 [host.c](../examples/ffi/host.c)。两种编译器与两种链接驱动交叉执行，自举静态归档和带 SONAME 的共享库各四组，均输出 `42`。[数学库](../examples/ffi/math.xeno)的两个无宿主对象经 `nm -u` 检查为空，再与[独立汇编入口](../examples/ffi/entry_x86_64_linux.s)静态链接并成功运行。

按 `improve-codebase-architecture` 复查 [V05、V08、V10、V13 至 V18](requirements.md) 后，编译参数、工具状态和输出传输集中在宿主适配中。ELF 类型、程序头范围和函数导出判定与现有链接器共用。仅在临时源码副本中删除对象复查后，`nm -u` 能看到漏过的 `missing` 引用。删除可执行文件复查后，返回零但没有输出的工具导致测试夹具发布空文件。两处复查均保留。

在 `540f7e6` 上，[无宿主复验](../scripts/bootstrap-freestanding.sh)对 `wire` 和 `header` 分别通过 93 和 115 条总正确性查询。GCC 和 Clang 分别生成对象，再分别与两种编译器的 C 客户端交叉链接。四种组合各检查 26 个偏移上的全部 65,536 个值，包括邻接字节的保持。每个静态程序都由独立的 `_start` 进入，无未解析符号、`INTERP` 或 `NEEDED`。另对空缓冲区观察到 `SIGILL`。外部调用者仍须提供有效内存及真实的可访问长度。

七包 Xeno 源码共 1,496,571 字节。三代、保留对象再链接、末代自编和两种 C 重建的原生程序均为 1,630,208 字节，SHA-256 为 `b253e1bafc12c1234bf9ba1836f94dfa86060eeb41cff430949bea81ad2e81c8`。
