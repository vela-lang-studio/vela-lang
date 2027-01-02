# 静态库

Xeno 可以把 C ABI 实现打包为 Linux x86-64 ELF 静态库。归档 `.a` 中保存目标文件和符号索引，调用方在最终链接时取出需要的成员。归档可以保留未解析的外部调用。应用仍可能依赖 libc 或其他共享库。

| 入口 | 行为 |
| --- | --- |
| `xeno build INPUT [--lib] --emit static [-o FILE]` | 从 Xeno 源码构建默认名为 `.xeno/libNAME.a` 的归档，要求至少一个 `pub extern "C"` 导出 |
| `xeno link --emit static -o FILE A.o [B.o ...]` | 按命令行顺序归档显式提供的可重定位目标文件 |
| `xeno build APP --release --allow-ffi --link LIB.a` | 编译应用，按需从静态库提取实现 |
| `xeno link --emit exe -o APP APP.o LIB.a` | 链接独立应用和静态库，检查实际引用的外部符号 |
| `xeno link --emit shared -o LIB.so LIB.a` | 将静态库的全部成员链接进共享库，要求能做位置无关链接 |

源码输入可以是单文件或项目，双入口项目用 `--lib` 选择库。库文件名取单文件主名或包名，成员名固定为 `program.o`。一个项目的这一份 C ABI 实现编成一个位置无关目标文件。需要不同的提取粒度时，用 `--emit obj` 分别生成具名目标，再用独立的 `link --emit static` 组成多成员归档。

## 从 C 调用 Xeno 静态库

在仓库根目录按顺序运行。以下命令使用 Bash、已安装的 Xeno 以及[原生工具链](linking.md)。可设置 `XENO_BIN` 选用另一个编译器。

```bash
set -eu
xeno=${XENO_BIN:-xeno}
d=$(mktemp -d)
"$xeno" build examples/ffi/math.xeno --emit static -o "$d/libmath.a"
"$xeno" build examples/ffi/math.xeno --emit header -o "$d/xeno_math.h"
ar t "$d/libmath.a"
nm -s "$d/libmath.a"
cc -std=c11 -I"$d" -c examples/ffi/caller.c -o "$d/caller.o"
cc "$d/caller.o" "$d/libmath.a" -o "$d/caller"
"$d/caller"
```

`ar t` 列出 `program.o`，`nm -s` 的索引将 `v_add` 映射到该成员，C 程序调用它并打印 `42`。最终程序已经包含所需成员，运行时无需保留归档。

## 从 Xeno 调用 C 静态库

先把[宿主实现](../examples/ffi/host.c)编成目标文件，再用 Xeno 创建归档。[Xeno 应用](../examples/ffi/use_host.xeno)声明了 `c_add`，最终链接后打印 `42`。

```bash
cc -std=c11 -O3 -fPIC -c examples/ffi/host.c -o "$d/host.o"
"$xeno" link --emit static -o "$d/libhost.a" "$d/host.o"
"$xeno" build examples/ffi/use_host.xeno --release --allow-ffi \
  --link "$d/libhost.a" -o "$d/app"
"$d/app"
```

带 C 导入的 Xeno 库可用 `build --emit static --allow-ffi` 生成，导入在对应成员被提取后才需要解析。源码归档命令不接受 `--link`。独立归档命令只接受受信任的 `.o`，不能把 C 源码、另一个归档、可执行文件或共享库改名后直接装入。预编译文件的签名和 ABI 由提供方负责。

## 何时提取全部成员

普通的可执行文件链接以及包含 `.o` 或 `.c` 实现的共享库链接都按需提取，静态库应放在引用它的输入之后。例如一个成员调用未定义的 `missing`，只要其他输入未引用这个成员中的符号，它通常不会参与链接。源码构建通过 `--link` 添加的归档也使用这个规则。

独立 `link --emit shared` 没有 `.o` 或 `.c` 实现时，以显式列出的每个静态库作为实现来源。仅对这些归档启用 [GNU ld 的 `--whole-archive`](https://sourceware.org/binutils/docs/ld/Options.html)，处理完每项后恢复原有链接状态。可以同时提供多个 `.a` 和所依赖的 `.so`。全部被提取的成员都要满足符号解析和位置无关要求。结果没有导出定义时命令失败，已有产物保持不变。

```bash
"$xeno" link --emit shared -o "$d/libmath.so" "$d/libmath.a"
"$xeno" link --emit exe -o "$d/dynamic-caller" "$d/caller.o" "$d/libmath.so"
"$d/dynamic-caller"
```

最后的程序打印 `42`。部署时需要把 `libmath.so` 放在它旁边。其他加载布局和直接依赖检查见[共享库部署与加载](linking.md#部署与加载)。

## 归档与复核

- `AR` 指定归档工具的可执行文件，默认使用 `ar`。新建普通归档时执行 `rcsD`，生成索引并规范化归档元数据。可用 [GNU ar](https://sourceware.org/binutils/docs/binutils/ar-cmdline.html) 或 [LLVM ar](https://llvm.org/docs/CommandGuide/llvm-ar.html)。同一工具链、输入字节、成员名、顺序和构建配置可以复现实测归档。跨工具链、不同代码生成选项或包含时间与路径信息的目标文件没有逐字节等价承诺。
- 独立命令采用解析后的文件主名和扩展名作为成员名，支持空格、逗号及长文件名，前导连字符可用 `--` 分隔。拒绝重名成员、控制字符、非 UTF-8 名称和重复的强全局定义。输入须符合小端 ELF64、x86-64、可重定位对象的标识。外部输入、工具链、目标文件内容和代码行为仍需信任。
- 先在目标目录中生成临时归档，用 GNU `readelf` 复核普通归档的非空符号索引和成员顺序。索引缺失、薄归档、错误工具输出或链接失败时不会替换已有文件。新建归档时不会继承旧文件中的成员。
- `build --verified` 和 `build --total` 对应源码层的验证。独立归档不会继承整包证明。若要检查[受证对象](certificates.md)，保留它的源码和证明文件，提取原成员后重放。归档、外部实现、最终重定位及运行环境都在该定理的范围之外。

下列命令还需要 Lean。它们将手证对象归档，提取成员并用原证明重新检查。

```bash
src=proof/examples/successor.xeno
proof=proof/examples/successor.lean
"$xeno" build "$src" --emit certified-obj --proof "$proof" -o "$d/inc.o"
"$xeno" link --emit static -o "$d/libinc.a" "$d/inc.o"
ar p "$d/libinc.a" inc.o > "$d/recovered.o"
cmp "$d/inc.o" "$d/recovered.o"
"$xeno" verify "$src" --object "$d/recovered.o" --proof "$proof"
```

[静态库集成测试](../tests/static_libraries.rs)覆盖真实客户端、成员提取和字节复现、两个归档共享同一动态依赖、错误输入和工具失败。可以分别运行两种宿主工具组合。

```bash
CC=gcc AR=ar cargo test --locked --test static_libraries
CC=clang AR=llvm-ar cargo test --locked --test static_libraries
```
