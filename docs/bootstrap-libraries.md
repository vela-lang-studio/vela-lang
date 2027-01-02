# 自举库入口和 C 头文件

自举驱动让同一个已锁定项目选择应用或库。入口选择在[项目层](../bootstrap/project/lock.xeno)完成。[前端](../bootstrap/frontend/modules.xeno)检查根包和依赖的语义。[头文件后端](../bootstrap/backends/header)只读取检查后的声明、布局和名称，输出 C11 头文件字节。这里覆盖 [V05、V10、V11、V13、V15 和 V16](requirements.md) 的一部分。

## 选择入口

| 项目内容 | 默认入口 | 显式 `--lib` |
| --- | --- | --- |
| 仅 `src/main.xeno` | 应用 | 缺少库，失败 |
| 仅 `src/lib.xeno` | 库 | 库 |
| 两者都有 | 应用 | 库 |
| 两者都没有 | 失败 | 失败 |

`project_bundle_for(root, library)` 先列出根包的 `src/`，再按上表选择文件。遇到已有但无法读取的应用入口时直接失败。两种入口复用[锁定图](bootstrap-lock.md)，都只加载所选根文件和各依赖的库。原有 `project_bundle(root)` 仍用于仅接受应用的调用者。单文件输入不接受 `--lib`。

应用以 `#!xeno-project-v1` 开头，库以 `#!xeno-library-v1` 开头。余下的[源码帧格式](bootstrap-project.md#图顺序与源码位置)相同，包括根包位置、源码长度和直接依赖索引。前端对每个文件保留独立命名空间和一个文件结束位置。库中禁止 `main`，应用中即使有 C 导出也必须定义 `main`。不为库注入入口。没有 C 导出的库可以通过检查和生成头文件。

## 声明和产物

- `check_source(input)` 和 `compile_header(input)` 共用[声明与函数检查](../bootstrap/frontend/functions.xeno)。即使未导出的函数体也必须通过检查。头文件只在整份输入检查成功后生成。检查过程沿用直接原生后端处理函数体，临时生成的指令不发布。
- 普通 Xeno 函数不出现在头文件中。C 导入和导出按声明顺序保留原名，使用 `<stdint.h>` 中的定宽整数类型和 `void`。带 `#[ptr_len]` 的切片展开成元素指针与 `size_t` 长度，只读指针带 `const`。只有出现这样的切片或对 C 可见的结构体才引入 `<stddef.h>`。
- 公开结构体通过 C 签名及嵌套字段传递暴露，依赖和根包共享 C 标签及符号命名。声明保护允许同一份头文件重复包含。每次包含时都会检查字段数、大小、对齐、成员类型和偏移。对数组成员取地址后用 `_Generic` 核对元素类型与完整长度。即使缩短数组后只是多了填充字节，也能在编译客户端时发现。
- 库不能直接生成应用 ELF。生成库目标文件要求图中至少有一个 C 导出。驱动构建带外部 C 导入的目标文件时需要显式 `--allow-ffi`。检查和生成头文件不调用外部函数。各后端可链接的 C 类型范围需分别验证。下面的直接目标文件只使用标量，结构体和切片调用另用 C 后端复验。

## 真实双入口项目

在 Linux x86-64 的仓库根目录运行。需要可离线构建的种子、Python、GNU binutils 和 C 编译器。先用直接 ELF 二代编译器构建驱动。驱动从[离线样例](../examples/offline)的临时副本选择库，使用同一份锁，生成与种子逐字节相同的头文件以及库目标文件。静态归档与共享库由种子的链接命令完成。两个 C 客户端各输出一行 `42`。

```sh
set -eu
cargo build --release --locked --offline
seed="${CARGO_TARGET_DIR:-$PWD/target}/release/xeno"
d=$(mktemp -d)
cp -R examples/offline "$d/dual"
cp examples/ffi/math.xeno "$d/dual/src/lib.xeno"
scripts/bootstrap-native-source.py > "$d/compiler.xeno"
scripts/bootstrap-native-source.py --driver > "$d/driver.xeno"
"$seed" build "$d/compiler.xeno" -o "$d/stage1"
PATH=/nonexistent "$d/stage1" < "$d/compiler.xeno" > "$d/stage2"
chmod +x "$d/stage2"
PATH=/nonexistent "$d/stage2" < "$d/driver.xeno" > "$d/driver"
chmod +x "$d/driver"
PATH=/nonexistent "$d/driver" check "$d/dual" --lib --locked --offline
PATH=/nonexistent "$d/driver" build "$d/dual" --lib --emit header --locked -o "$d/xeno_math.h"
PATH=/nonexistent "$d/driver" build "$d/dual" --lib --emit obj --locked -o "$d/math.o"
"$seed" build "$d/dual" --lib --emit header --locked -o "$d/seed.h"
cmp "$d/seed.h" "$d/xeno_math.h"
"$seed" link --emit static -o "$d/libmath.a" "$d/math.o"
"$seed" link --emit shared -o "$d/libmath.so" "$d/math.o"
for lib in libmath.a libmath.so; do
    "${CC:-cc}" -std=c11 -I"$d" examples/ffi/caller.c "$d/$lib" -Wl,-rpath,'$ORIGIN' -o "$d/client"
    "$d/client"
done
```

## 回归与架构复查

```sh
set -eu
cargo fmt --check
cargo clippy --release --locked --offline --test bootstrap_library --test bootstrap_lock --test bootstrap_project -- -D warnings
cargo test --release --locked --offline --test bootstrap_library --test bootstrap_project --test bootstrap_lock \
    --test bootstrap_object --test project_libraries --test bootstrap --test selfhost
CC=clang cargo test --release --locked --offline --test bootstrap_library
export XENO="${CARGO_TARGET_DIR:-$PWD/target}/release/xeno"
scripts/bootstrap-native.sh --cross
scripts/bootstrap.sh
```

本轮共 82 项回归通过，其中 12 项[库与头文件测试](../tests/bootstrap_library.rs)另用 Clang 复跑。[二代夹具](../tests/bootstrap_project/stages.rs)分别让直接 ELF 二代和经 C 构建的二代编译器构建头文件工具。两条路径生成的数组接口与种子相同，函数体错误均以状态 1 退出且没有头文件前缀。两个自举脚本还对照了二代与三代 ELF、C 源码和经 C 编译的可执行文件，实测分别逐字节相同。

架构复查保留一次声明与函数检查，将输出逻辑放在独立后端。这样项目加载器无需了解 C 拼写，前端也不需要跟踪包含保护或 C11 类型断言。测试使用真实 [C 数组客户端](../examples/ffi/arrays.c)和[切片客户端](../examples/ffi/buffers.c)调用自举 C 后端生成的函数，客户端再回调 Xeno。故意将四字节数组改为三字节时，GCC 和 Clang 都因成员类型断言失败。

这些检查没有证明前端、链接器或外部实现正确。调用者须保证外部指针有效，签名与实现一致。两种自举路径共用前端，固定点不能排除共同错误。初始化、清单编辑、链接器和验证器的自举进度另计。
