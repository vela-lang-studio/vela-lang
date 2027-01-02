# 原生链接与共享库

在 Linux x86-64 上，`xeno build` 默认在内存中[链接开发 ELF](incremental.md)。这条路径保留片段复用，编译与运行都无需宿主 C 编译器。优化构建用 C11 编译器分别生成目标文件，再把目标文件和指定的库交给链接器。需要查看重定位、交给其他工具或在不同程序间复用时，可以保留中间的 `.o`。

| 命令 | 结果 |
| --- | --- |
| `xeno build APP --release` | 优化的可执行文件，入口来自 Xeno 的 `main` |
| `xeno build INPUT [--lib] --emit obj` | 使用 `-fPIC` 的目标文件。存在 `main` 时保留应用入口，否则至少需要一个 C 导出 |
| `xeno build INPUT [--lib] --emit static` | [带符号索引的静态库](static-libraries.md)，默认写入 `.xeno/libNAME.a`，外部引用留到最终链接时解析 |
| `xeno build INPUT [--lib] --emit shared` | 位置无关共享库，默认写入 `.xeno/libNAME.so`。至少需要一个 C 导出，不生成 `main` 包装函数 |
| `xeno build INPUT [--lib] --emit header` | [C ABI](native.md) 的函数声明与布局。调用方可在编译时检查类型 |
| `xeno link --emit exe -o FILE INPUT...` | 从原生输入链接可执行文件，输入应提供 `main` |
| `xeno link --emit static -o FILE OBJECT...` | 按显式顺序归档可重定位的 `.o` |
| `xeno link --emit shared -o FILE INPUT...` | 从原生输入链接共享库，导出范围由这些输入的可见性决定 |

`INPUT` 在构建命令中可以是单文件、项目目录或清单。项目同时包含应用和库时用 `--lib` 选择库。所有构建模式可用 `-o FILE` 指定输出，父目录须已存在。默认文件名使用源码文件名去掉扩展名或项目包名。`--emit freestanding` 保留独立目标语义，仍禁止 C 导入并检查无未解析符号。

宿主工具链需要可执行的 GCC 或 Clang、支持 GNU ld 参数的 ELF 链接器及 GNU `readelf`。可用 `CC=/usr/bin/clang` 选择编译器。要传入额外选项可将 `CC` 指向受信任的可执行包装脚本。Xeno 以参数数组调用工具，不展开 shell 命令。

## 让 C 程序调用 Xeno 库

在仓库根目录用 Bash 运行以下命令。使用已安装的 `xeno` 或将这里的 `xeno` 变量改成编译器的绝对路径。

```bash
set -eu
xeno=${XENO_BIN:-xeno}
d=$(mktemp -d)
mkdir -p "$d/bundle/bin" "$d/bundle/lib"
"$xeno" build examples/ffi/math.xeno --emit header -o "$d/xeno_math.h"
"$xeno" build examples/ffi/math.xeno --emit shared -o "$d/bundle/lib/libmath.so"
cc -std=c11 -I"$d" -c examples/ffi/caller.c -o "$d/caller.o"
"$xeno" link --emit exe "$d/caller.o" "$d/bundle/lib/libmath.so" -o "$d/bundle/bin/call"
nm -D --defined-only "$d/bundle/lib/libmath.so"
readelf -dW "$d/bundle/bin/call" | grep -E 'NEEDED|RUNPATH'
"$d/bundle/bin/call"
```

导出符号为 `v_add`，客户端打印 `42`。若希望单独保存目标文件，上面的共享库构建可以拆成两步。

```bash
"$xeno" build examples/ffi/math.xeno --emit obj -o "$d/math.o"
"$xeno" link --emit shared "$d/math.o" -o "$d/bundle/lib/libmath.so"
```

## 让 Xeno 程序调用 C 库

继续在同一个 shell 中运行。这个 C 库没有显式指定 SONAME。两个客户端分别经过优化构建和独立链接，运行时都打印 `42`。迁移整个目录后，三个程序仍能找到各自的库。

```bash
cc -std=c11 -O3 -fPIC -shared examples/ffi/host.c -o "$d/bundle/lib/libhost.so"
"$xeno" build examples/ffi/use_host.xeno --release --allow-ffi \
  --link "$d/bundle/lib/libhost.so" -o "$d/bundle/bin/fast"
"$xeno" build examples/ffi/use_host.xeno --emit obj --allow-ffi -o "$d/app.o"
readelf -rW "$d/app.o" | grep c_add
"$xeno" link --emit exe "$d/app.o" "$d/bundle/lib/libhost.so" -o "$d/bundle/bin/app"
mv "$d/bundle" "$d/deployed"
for program in call fast app; do
  env -u LD_LIBRARY_PATH -u LD_PRELOAD "$d/deployed/bin/$program"
done
```

共享库也可以引入其他共享库。在上述命令里用 `--emit shared` 替换 `--release`，配合一个带 C 导出的 Xeno 库源文件即可。[集成测试](../tests/linking.rs)覆盖 Xeno 应用调用 Xeno 共享库，再调用无 SONAME 的 C 库，并在迁移目录后从无关的工作目录启动。

## 输入、导出与签名检查

- `build --release` 和 `build --emit shared` 用可重复的 `--link PATH` 指定外部输入。包含 C 导入或附加链接输入的构建需要 `--allow-ffi`，生成头文件除外。有 C 导入时，最终链接须显式提供输入。`--verified` 和 `--total` 都不能附加外部代码。
- `xeno link` 直接接收受信任的本地文件，不读取项目清单或推断 Xeno 函数签名，也不接受证明选项。生成可执行文件和共享库的两条链接路径都接受 `.c`、`.o`、`.a`、`.so` 和 `.so.3.4` 一类带数字版本的库。按参数顺序链接，静态归档应放在使用它的目标文件之后。独立生成共享库时若没有 `.o` 或 `.c` 实现，将[整包提取显式指定的归档](static-libraries.md#何时提取全部成员)。共享库的目标文件及归档成员须能进行位置无关链接。
- `build --link helper.c` 会在生成目标文件时强制包含 Xeno 生成的头文件，C 编译器可以拒绝同名函数的错误声明。独立 `link` 编译的 `.c` 须自行包含正确声明。编译器不会还原预编译二进制的 C 类型。签名、对齐、内存有效性和调用约定仍由提供方与调用方保证。
- `build --emit shared` 用匿名版本脚本只公开该程序的 C 导出，隐藏链接进来的辅助实现。独立 `link --emit shared` 无 Xeno 声明可供筛选，输入中可见的全局定义会按 ELF 规则公开。共享库用 `-Bsymbolic-functions` 将库内函数引用绑定到本库定义。链接时拒绝需要文本重定位、存在未解析强引用或直接依赖自身缺符号的共享库。
- 参数支持绝对路径、相对路径、空格和逗号。前导连字符用 `./-part.o`，独立命令也可以写 `xeno link --emit exe -o app -- -part.o`。共享库文件名和写入搜索路径的目录分量须是 UTF-8，禁用冒号、美元符号和控制字符。
- 发布在最终目录内暂存，所有编译、链接和产物检查通过后才重命名。CLI 会保护项目源码、清单、锁文件、已有 Lean 证据及链接输入，拒绝符号链接输出。发生错误时保留此前的产物。

## 部署与加载

共享库使用最终文件名作为 `DT_SONAME`。外部共享库提供 SONAME 时，解析后的库所在目录必须存在这个名称并指向同一个文件。比如 `libfoo.so.3.4` 的 SONAME 是 `libfoo.so.3`，部署时需保留对应的符号链接。没有 SONAME 时，链接器通过私有查找目录按精确文件名选取输入，避免将构建机绝对路径写进 `DT_NEEDED`。[GNU ld 的参数说明](https://sourceware.org/binutils/docs/ld/Options.html)解释了 SONAME、精确库名和搜索路径行为。含用户数据的链接器选项通过 [GCC 的 `-Xlinker`](https://gcc.gnu.org/onlinedocs/gcc/Link-Options.html) 单独传递。

每个带直接共享库依赖的产物按输入顺序记录 `DT_RUNPATH`。搜索目录从最终产物所在目录开始，用 `$ORIGIN` 表达，同目录仅写 `$ORIGIN`。例如 `bin/app` 依赖 `lib/libapi.so` 时写入 `$ORIGIN/../lib`，后者的依赖由它自身的 RUNPATH 解析。保持相对布局并一起迁移，避免只移动单个文件。搜索目录依据规范化后的真实路径生成。构建阶段不继承 `LD_RUN_PATH`。

**只使用受信任、无其他用户写权限的部署目录与库文件。** 发布前检查直接依赖的重名、搜索顺序中的同名文件遮蔽、动态符号冲突和最终 ELF 中的 SONAME、RUNPATH 与直接依赖名。对可见的全局或弱定义，重名检查按去掉版本后缀的名称保守判断。它不分析整棵传递依赖、所有符号版本、动态装载代码或部署后的替换。运行环境中的 `LD_LIBRARY_PATH`、预加载、已载入的同名库及系统加载器仍可能改变行为。[Linux 动态加载器说明](https://man7.org/linux/man-pages/man8/ld.so.8.html)给出了查找顺序和 RUNPATH 只对直接依赖生效的规则。

## 验证到哪里

`--verified` 和 `--total` 检查类型化 Xeno 程序。它们不验证宿主 C 编译器、链接器及加载器。`--emit certified-obj` 生成的[受证对象](certificates.md)可以作为独立链接输入，证书绑定指定源码和整个目标文件。链接后的共享库和可执行文件具有不同的 ELF 布局，不能拿它们替代原对象执行 `verify --object`。保留原对象和证明文件以便重放。用 [`verify SOURCE --object OBJ --linked IMAGE`](bootstrap-linked-function.md) 可在复验原对象时同时检查同名定义和装载范围，报告函数字节数及映像摘要。

[链接测试](../tests/linking.rs)将手证的 `successor` 对象链接进共享库，逐字节对比对象和共享库中的函数指令，并从真实 C 客户端验证边界输入。这是该次链接的实测证据。加载地址、重定位、外部函数、宿主环境与运行期行为仍在证明范围之外。

```bash
cargo test --locked --test linking --test native --test driver
CC=clang cargo test --locked --test linking
```
