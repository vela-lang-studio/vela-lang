# 自举编译器加载标准库

两条自举路径可以直接编译调用 `math::`、`mem::` 和 `bytes::` 的单文件程序。[对齐](../examples/verified/alignment.xeno)、[向量字节序](../examples/verified/byte_order.xeno)、[写入范围](../examples/verified/write_range.xeno)和[紧凑报文](../examples/verified/packed_frame.xeno)都以原文件作为输入，输出 `42`。库内的算术、位操作、借用和契约由同一套 Xeno 前端检查，函数体由所选后端生成。

## 从源码重建

[打包脚本](../scripts/bootstrap-native-source.py)将[数值](../std/math.xeno)、[对齐](../std/mem.xeno)和[字节序](../std/bytes.xeno)三个文件的原始 UTF-8 字节编码为 Xeno 字符串。模块名、数量和原文随编译器一起重建。修改库时只编辑对应的 `std/*.xeno` 文件，然后重新打包。[公共清单](../bootstrap/sources)列出前端和共享类型。`--c` 选择 [C 发射器](../bootstrap/backends/c)。默认路径拼入[直接 ELF 发射器](../bootstrap/backends/x86_64)和[固定运行时](bootstrap-native.md)。

从仓库根目录运行下面的命令即可用种子生成第一代，再用二代编译原样报文。拿到旧二代和完整的新源码时可以省去种子，按[旧二代升级](#旧二代升级)的步骤重建。

```sh
set -eu
work=$(mktemp -d)
cargo build --locked --bin xeno
seed="${CARGO_TARGET_DIR:-target}/debug/xeno"
scripts/bootstrap-native-source.py > "$work/native.xeno"
scripts/bootstrap-native-source.py --c > "$work/emit-c.xeno"
"$seed" build "$work/native.xeno" -o "$work/native1"
"$seed" build "$work/emit-c.xeno" --release -o "$work/emit-c1"
PATH=/nonexistent "$work/native1" < "$work/native.xeno" > "$work/native2"
chmod +x "$work/native2"
PATH=/nonexistent "$work/emit-c1" < "$work/emit-c.xeno" > "$work/emit-c2.c"
cc -std=c11 -O3 -Isrc/backends/c "$work/emit-c2.c" -o "$work/emit-c2"
src=examples/verified/packed_frame.xeno
PATH=/nonexistent "$work/native2" < "$src" > "$work/native-app"
chmod +x "$work/native-app"
PATH=/nonexistent "$work/emit-c2" < "$src" > "$work/app.c"
cc -std=c11 -O3 -Isrc/backends/c "$work/app.c" -o "$work/c-app"
PATH=/nonexistent "$work/native-app"
PATH=/nonexistent "$work/c-app"
```

## 名字、位置与依赖

- 用户文件中的 `math::min` 和本地 `min` 可同时存在。库函数按所属模块查找未限定的名字，允许前向调用和私有递归助手。调用者只能访问公开函数。调用者的同名函数和结构体在库中不可见。
- 词法扫描跳过字符串和注释，允许模块名、`::` 和成员之间出现 ASCII 空白或注释。`mem::size_of`、`mem::align_of` 和 `mem::offset_of` 是布局查询，单独使用它们时，自举前端不会装入对齐库。种子前端会在这些查询中装入 `mem`。普通库调用不能放入契约。
- 每个文件独占一个结束位置。用户源码长度为 `n` 时，数值库起点为 `n + 1`，后续依次为对齐库、字节序库，按前一文件的起点加字节数再加一计算。跳过模块也保留其位置。用户程序中的名字和实参错误指向用户输入，库内前置条件失败指向对应的库源码。二代编译器报告绝对字节偏移。
- [共享前端](../bootstrap/frontend)保留全部用户函数，先读被引用模块的声明，再从限定调用出发追踪库内助手，每个可达函数只处理一次。按声明顺序生成选中的签名与函数体。选择阶段跳过函数契约，避免把入口观察 `old(...)` 当成同名助手。代码中的正常同名调用仍会解析。未选中的库函数体只做声明扫描。种子前端会检查已装入模块中的全部函数体。修改标准库后，要对各模块单独运行种子验证。

## 两条固定点与回归

```sh
set -eu
cargo build --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-target}/debug/xeno"
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test standard --test bytes \
        --test project_driver --test ownership --test mut_slices --test slices \
        --test arrays --test entry_values --test write_ranges --test records
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

两种工具链各通过 126 项测试。脚本分别比较二代、三代和交叉重建的产物，两个自举代都编译并运行原样的对齐与报文程序。[标准库回归](../tests/bootstrap/stdlib.rs)覆盖 30 个公开函数，检查 16、32、64 位整数按两种端序在向量和切片中的每个字节。180 组动态输入将带输出标记的取小值、向下对齐、切片窗口和字节序读写串联起来。对照种子解释器的结果包括 18 次成功、72 次对齐前置条件失败、63 次非法窗口和 27 次写入前置条件失败。

架构复查中用临时库副本验证装载边界。破坏未引用模块的首字节，包含同名字符串、注释或布局查询的正确程序仍可编译，真正导入时才报告对应模块的起点。向字节序库追加带中文、引号与转义的函数，二代可以重建修改后的编译器。调用新增函数会改变行为，原来不依赖它的程序产物逐字节不变。此测试还覆盖了复查中修正的调用者结构体泄漏、同名入口观察和宿主输出编码问题。

额外本地抽样包含 2,441 组限定名、遮蔽、实参、借用和契约输入。直接二代、由它构建的 C 发射器及 GCC 和 Clang 构建的 C 发射器均与种子一致，接受 620 组，拒绝 1,821 组，首个错误字节偏移一致。Clang 地址与未定义行为消毒器重建两种发射器，复验四个原样程序和 180 组动态输入。差分与固定点不能排除各代共有的缺陷。

## 旧二代升级

已有旧原生二代与新版完整源码时，直接执行 `./old < new.xeno > upgraded && chmod +x upgraded`。C 路径使用 `--c` 打包的完整源码，并用同一套宿主 C 工具链编译输出。

下面从 Git 历史还原切片版 `0e8e7e6` 和标准库版 `31d9fb7`。用 `CC=gcc` 和 `CC=clang` 各复验一次。种子只构建两版的第一代。随后移除临时种子，旧版二代应在字节 227 拒绝紧凑报文，升级后六个程序均应输出 `42`。

```sh
set -eu
old=0e8e7e6
new=31d9fb7
cc=${CC:-gcc}
work=$(mktemp -d)
cargo build --locked --bin xeno --target-dir "$work/seed"
for rev in "$old" "$new"; do
    mkdir "$work/$rev"
    git archive "$rev" bootstrap std scripts/bootstrap-native-source.py src/fast/runtime.S src/native/runtime.h |
        tar -x -C "$work/$rev"
    "$work/$rev/scripts/bootstrap-native-source.py" > "$work/$rev.vela"
    if [ "$rev" = "$new" ]; then
        "$work/$rev/scripts/bootstrap-native-source.py" --c > "$work/$rev-c.vela"
    else
        cp "$work/$rev/bootstrap/velac.vela" "$work/$rev-c.vela"
    fi
    "$work/seed/debug/xeno" build "$work/$rev.vela" -o "$work/$rev-stage1"
    "$work/seed/debug/xeno" build "$work/$rev-c.vela" --release -o "$work/$rev-c1"
done
git archive "$new" examples/verified | tar -x -C "$work"
cd "$work"
rm -r -- ./seed
for rev in "$old" "$new"; do
    PATH=/nonexistent "./$rev-stage1" < "$rev.vela" > "$rev-stage2"
    chmod +x "$rev-stage2"
    PATH=/nonexistent "./$rev-c1" < "$rev-c.vela" > "$rev.c"
    "$cc" -std=c11 -O3 -I"$rev/src/native" -x c - -o "$rev-c2" < "$rev.c"
done
PATH=/nonexistent "./$old-stage2" < "$new.vela" > upgraded
chmod +x upgraded
PATH=/nonexistent ./upgraded < "$new.vela" > rebuilt
chmod +x rebuilt
PATH=/nonexistent ./rebuilt < "$new.vela" > again
cmp rebuilt again
cmp rebuilt "$new-stage2"
PATH=/nonexistent "./$old-c2" < "$new-c.vela" > upgraded.c
"$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o upgraded-c < upgraded.c
PATH=/nonexistent ./upgraded-c < "$new-c.vela" > rebuilt.c
"$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o rebuilt-c < rebuilt.c
PATH=/nonexistent ./rebuilt-c < "$new-c.vela" > again.c
cmp rebuilt.c again.c
cmp rebuilt.c "$new.c"
cmp rebuilt-c "$new-c2"
wc -c upgraded rebuilt upgraded.c rebuilt.c upgraded-c rebuilt-c
sha256sum upgraded rebuilt upgraded.c rebuilt.c upgraded-c rebuilt-c
printf '42\n' > expected

for exe in "$old-c2" "$old-stage2"; do
    status=0
    PATH=/nonexistent "./$exe" <examples/verified/packed_frame.vela > rejected 2> rejected.err || status=$?
    test "$status" -eq 1
    grep '^#error byte ' rejected
done
for name in inline_frame packet packed_frame byte_order alignment write_range; do
    PATH=/nonexistent ./upgraded < "examples/verified/$name.vela" > sample
    chmod +x sample
    PATH=/nonexistent ./sample > actual
    cmp expected actual
    PATH=/nonexistent ./upgraded-c < "examples/verified/$name.vela" > sample.c
    "$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o sample-c < sample.c
    PATH=/nonexistent ./sample-c > actual
    cmp expected actual
done
```

实测环境为 Linux x86-64、Rust 1.99.1、Python 3.14.4、GNU binutils 2.46。直接 ELF 从过渡代起与独立二代相同。函数签名增加模块归属后，按签名位置编号的内部 C 符号发生变化。C 过渡代仍能编译新版和所有样例，接着重建的两代源码和独立二代逐字节相同。C 可执行文件只在同一宿主工具链内比较。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF 固定点 | 129,195 | `23c84694ce221aac79a566e64ab7617ac2ac8160c26079b1186686512ccc933e` |
| 过渡 C 源码 | 397,149 | `c38ccb0474a417010ab8dbaabbc55fdfe370de8688f6f4e537d8ff5b8d2e635b` |
| C 源码固定点 | 397,256 | `d3223c83e5c58e6f5353baba09e76617e11667eee05b3f8e0f05f1d1e2aa3a38` |
| GCC 15.2.0 编译的 C 发射器固定点 | 130,344 | `cfb683c4d9db6ee39f2018c8296a11e52ed0a0d8a778e7125d4f180d17cb343f` |
| Clang 21.1.8 编译的 C 发射器固定点 | 141,856 | `ebfb7a7a1893b6b36c9c89e5a4c219510f6e14b20d77694d86bb5188907ab97b` |

## 合入紧凑向量运行时后的复验

将以上脚本改为 `old=2eba4c5`、`new=e139ba4`，分别用 GCC 和 Clang 运行。旧二代仍在字节 227 拒绝原样的紧凑报文，升级后的两条路径都编译并运行六个原样示例。新版[运行时](typed-vectors.md)改变了固定指令和入口偏移。过渡代沿用旧运行时生成编译器本身，内嵌供下一轮使用的新版运行时。因此直接 ELF 过渡代为 129289 字节，重建的连续两代和独立二代均为 129305 字节，SHA-256 为 `ab845e4a346bf8a920c950fe129e7e410a51b3932932ff3406277a1ac245aeb2`。C 的过渡代源码为 397149 字节，重建后仍为 397256 字节，摘要与上表相同。各工具链分别通过 126 项关联回归以及直接 ELF 和 C 交叉重建。

独立复核另测 2141 个输入。共同子集的 1988 个输入中，种子与四种二代都接受 746 个、拒绝 1242 个，错误偏移一致。其余 144 个使用非 ASCII 空白的输入被自举前端拒绝。9 个尝试使用限定结构体的输入均失败，种子在类型名处拒绝，自举前端在期待函数调用的位置报错。修改模块的临时副本还确认，单独调用布局查询和未选中的错误库函数体会触发两代装载范围的差异。

用种子对 `std/{math,mem,bytes}.xeno` 以及 `examples/verified` 下的 `alignment`、`byte_order`、`write_range` 和 `packed_frame` 执行总正确性验证。Z3 独立重放的查询数依次为 24、24、1338、68、614、92、419，共 2579 条。验证范围为相应程序的受检 IR，不包含打包工具和自举生成物。

## 支持边界

本次只装入随工具链提供的三个函数模块。库内允许未限定助手和内建调用，不支持库内结构体声明、库间导入或任意项目依赖。应用仍可声明本地结构体。增加模块时需要同步种子的模块顺序及打包清单。初始打包依赖 Python，直接原生路径额外依赖 GNU binutils。标准库原文、固定运行时、编译器和初始打包工具仍受信任，C 路径另需宿主 C 编译器与运行时头文件。

`modifies` 和 `decreases` 按[自举契约](bootstrap-ranges.md)规则检查并擦除。模块中的函数契约继续执行运行时检查。项目驱动、通用包加载、对外 C 接口、解释器、Wasm 和静态证明仍由种子提供。
