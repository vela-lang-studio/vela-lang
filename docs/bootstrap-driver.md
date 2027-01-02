# 从命令行自举项目驱动

[原生前端](../bootstrap/frontend)、[项目管理](../bootstrap/project)、[x86-64](../bootstrap/backends/x86_64)、[C 头文件](../bootstrap/backends/header)和[命令入口](../bootstrap/cli)一起组成 Xeno 编写的文件驱动。它可以重建自身，[初始化项目、编辑依赖和更新锁](bootstrap-edits.md)，检查应用和库，生成独立应用、目标文件、头文件、静态库和共享库。构建一个项目无需重新启动 Rust 种子。从分目录源码重新组装各代编译器见[自举打包](bootstrap-pack.md)。

最小驱动和完整工具都支持 [`bootstrap --rebuild -o 新目录`](bootstrap-rebuild.md)，从检出的源码生成三代项目、目标文件和程序，自动核对后保留顶层可执行文件。

## 工具版本

`xeno --version` 和 `xeno -V` 在种子、文件驱动和[完整自举工具链](bootstrap-toolchain.md)上输出相同的一行，例如 `xeno 0.1.0`。版本查询不接收位置参数。自举的两个入口和 `bootstrap` 生成的编译器各包共用 [`driver_version`](../bootstrap/cli/driver.xeno)。重建测试会逐包与种子的 Cargo 版本核对。更新工具版本时同步修改这两处。

初始化的用户包仍以 `0.1.0` 为初始版本。`add --version` 继续选择依赖的版本范围，和工具版本各自独立。

## 连续重建和离线项目

在 Linux x86-64 仓库根目录执行。初次生成需要已构建的种子、Python 3 和 GNU binutils，输出目录所在文件系统须支持[独占发布](host.md)。命令使用一个干净目录，避免覆盖已有文件。

```sh
set -eu
seed=${XENO:-target/release/xeno}
d=$(mktemp -d)
scripts/bootstrap-native-source.py --driver > "$d/compiler.xeno"
"$seed" build "$d/compiler.xeno" -o "$d/stage1"
env -i PATH=/nonexistent "$d/stage1" build "$d/compiler.xeno" -o "$d/stage2"
env -i PATH=/nonexistent "$d/stage2" build "$d/compiler.xeno" -o "$d/stage3"
env -i PATH=/nonexistent "$d/stage3" build "$d/compiler.xeno" -o "$d/stage4"
cmp "$d/stage2" "$d/stage3"
cmp "$d/stage3" "$d/stage4"
cp -R examples/offline "$d/demo"
mv "$d/demo/Xeno.lock" "$d/reference.lock"
driver() { env -i PATH=/nonexistent "$d/stage2" "$@"; }
driver lock "$d/demo" --offline
cmp "$d/reference.lock" "$d/demo/Xeno.lock"
driver tree "$d/demo" --locked
driver check "$d/demo/Xeno.toml" --locked
driver build "$d/demo" --offline --locked -o "$d/answer"
test "$("$d/answer")" = 42
sha256sum "$d/stage2" "$d/stage3" "$d/stage4"
```

`stage1` 是种子编译的驱动。`stage2` 至 `stage4` 应逐字节相同。测试将进程环境清空并令 `PATH` 指向不存在的路径。依赖树按 `units`、`scale`、`answer` 输出，校验和覆盖原始清单和库源码的字节。

## 目标文件边界

沿用上一段中的临时目录和函数。以下命令由二代驱动生成可重定位的 ELF64 文件，再由同一驱动完成[链接与归档](bootstrap-linker.md)。宿主 C 编译器只负责 C 函数和两个 C 客户端。

```sh
driver build examples/ffi/math.xeno --emit header -o "$d/math.h"
driver build examples/ffi/math.xeno --emit obj -o "$d/math.o"
driver build examples/ffi/use_host.xeno --emit obj --allow-ffi -o "$d/app.o"
driver link --emit static -o "$d/libmath.a" "$d/math.o"
driver link --emit shared -o "$d/libmath.so" "$d/math.o"
printf 'long c_add(long a, long b) { return a + b; }\n' > "$d/host.c"
"${CC:-cc}" -O2 -fPIC -c "$d/host.c" -o "$d/host.o"
driver link --emit exe -o "$d/app" "$d/app.o" "$d/host.o"
driver build examples/ffi/use_host.xeno --allow-ffi --link "$d/host.o" -o "$d/from-source"
cmp "$d/app" "$d/from-source"
test "$("$d/app")" = 42
printf '#include "math.h"\nint main(void){return v_add(20,22)!=42;}\n' > "$d/client.c"
for extension in a so; do
    "${CC:-cc}" "$d/client.c" "$d/libmath.$extension" '-Wl,-rpath,$ORIGIN' -o "$d/client"
    "$d/client"
done
```

## 支持范围

- `check`、直接原生构建和构建会话的前端错误可以[定位到原始文件、行和列](bootstrap-diagnostics.md)，包括锁定的路径依赖。流式入口继续报告原始字节位置。
- `build` 默认写入[项目根目录或当前目录下的 `.xeno`](bootstrap-output.md)，成功后可再次构建。显式 `-o FILE` 要求新名称。普通应用先生成可重定位对象，再在内存中[链接](bootstrap-linker.md)。`build --emit static` 归档库对象，`build --emit shared` 只公开源码对象自身的可见函数。[`--emit obj`](bootstrap-object.md) 写可重定位对象，[`--emit header`](bootstrap-libraries.md) 从同一套已检查的签名生成 C11 声明。含 C 导入的对象需要 `--allow-ffi`。C 函数仍属于外部信任边界。
- `link --emit exe|static|shared -o FILE [--] INPUTS...` 独立链接或归档已有文件。共享链接按 ELF 可见性导出函数。`build` 的可执行程序和共享库可配合 `--allow-ffi` 重复指定 `--link FILE`。外部输入须是支持范围内的对象、归档或共享库。自举链接器不编译 C 文件，不自动加入 libc。`--emit static` 只接受对象。
- `check` 检查函数体，不要求库提供 C 导出。`check` 和 `build` 接受源码、项目目录或 `Xeno.toml`。双入口默认选应用，`--lib` 选择根库。项目使用[库或应用帧](bootstrap-modules.md)区分根入口。只有无参数的标准输入模式接受已组装的帧。
- `lock`、`tree` 和项目构建均只访问本地依赖。首次缺锁时按[确定性选择规则](bootstrap-lock.md)解析并创建新锁。`--locked` 要求已有且有效的锁。现有锁一律先验证，发现失效、缺少源码或校验和变动直接失败。普通构建不重选已有锁。`update` 显式重新选择版本，`add` 和 `remove` 优先保留兼容的选择。项目读取和编辑遵循[目录锁协议](host.md)。输出使用这次检查的根包名与入口。
- [验证器](bootstrap-verification.md)和 [C11 编译器](bootstrap-cabi.md)可由二代构建。[自举证书工具](bootstrap-certificates.md)从实际目标文件重放手写证明或复核自动验证的翻译结果。[独立解释器](bootstrap-interpreter.md)和 [Wasm 发射器](bootstrap-wasm.md)也由二代构建。`bootstrap -o NEW_DIRECTORY` 可进一步组装[统一工具链](bootstrap-toolchain.md)，接入解释、JIT、Wasm、[项目测试](bootstrap-project-tests.md)和验证命令。统一工具链还提供[优化构建](bootstrap-cc.md#优化应用)。最小驱动保持独立，不需要宿主 C 工具。自举固定点只说明所测编译器的连续输出一致。

[驱动回归](../tests/selfhost.rs)覆盖独立重建、原生客户端、双入口、错误选项、伪装成单文件的项目帧与受保护目标。[链接命令测试](../tests/selfhost/link.rs)重新链接编译器自身，对照程序字节、C 客户端、两层动态依赖搬迁和不兼容 ABI 的拒绝行为。[目标文件回归](../tests/bootstrap_object.rs)另检查链接后再次生成相同对象。
