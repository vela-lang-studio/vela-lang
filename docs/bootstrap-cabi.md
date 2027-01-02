# 自举编译器的 C ABI 和共享库

本文记录 `acc0f92` 相对 `cffaa61` 的改动，覆盖 V02、V05、V10、V13、V14 和 V15。自举编译器读取单文件或[多包源码流](bootstrap-modules.md)，向标准输出写入 C11 源代码。当前复现命令按[分包](compiler-packages.md)后的目录书写。基线提交使用 `src/native`，现行目录为 `src/backends/c`。编译对象、解析外部符号、生成共享库和加载动态依赖仍由宿主工具链完成。

## 从源码到对象和共享库

在 Linux x86-64 的仓库根目录运行。这里使用 GCC 和 Clang，两次编译各自指定头文件目录，避免客户端的 `buffers.h` 与运行时同名。任何编译命令失败后都应丢弃该次输出。

```sh
set -eu
d=$(mktemp -d)
cargo build --locked --bin xeno --target-dir "$d/seed"
scripts/bootstrap-native-source.py --c > "$d/compiler.xeno"
"$d/seed/debug/xeno" build "$d/compiler.xeno" --release -o "$d/stage1"
PATH=/nonexistent "$d/stage1" < "$d/compiler.xeno" > "$d/stage2.c"
gcc -std=c11 -O3 -Isrc/backends/c -x c - -o "$d/xenoc-c" < "$d/stage2.c"
PATH=/nonexistent "$d/xenoc-c" < "$d/compiler.xeno" > "$d/stage3.c"
cmp "$d/stage2.c" "$d/stage3.c"

PATH=/nonexistent "$d/xenoc-c" < examples/ffi/use_host.xeno > "$d/use.c"
gcc -std=c11 -O3 -Isrc/backends/c -c "$d/use.c" -o "$d/use.o"
clang examples/ffi/host.c "$d/use.o" -o "$d/use"
test "$("$d/use")" = 42

PATH=/nonexistent "$d/xenoc-c" < examples/ffi/math.xeno > "$d/math.c"
gcc -std=c11 -O3 -Isrc/backends/c -fPIC -c "$d/math.c" -o "$d/math.o"
gcc -shared -Wl,-z,defs "$d/math.o" -o "$d/libxeno_math.so"
nm -D --defined-only "$d/libxeno_math.so"
printf '#include <stdint.h>\nint64_t v_add(int64_t,int64_t);\n' > "$d/xeno_math.h"
clang -std=c11 -O3 -I"$d" examples/ffi/caller.c "$d/libxeno_math.so" -o "$d/client"
test "$("$d/client")" = 42
```

这里的共享库用绝对路径链接，客户端在同一临时目录下运行。分发时需另选部署路径和动态加载策略。上面的两个 `42` 分别来自 Xeno 调 C 和 C 调 Xeno。用户程序的编译只依赖二代编译器、运行时头和宿主工具链。上例由客户端提供兼容的 C 声明。

## 支持范围和可信基

- `extern "C" fn` 导入以分号结尾。`pub extern "C" fn` 导出须有函数体和显式 `return`，可以带运行时契约。根包有 `main` 时生成应用。无 `main` 且根包有至少一个 C 导出时生成库。依赖中的导出无法代替根包入口。
- 支持八种定宽整数、无值返回和按值公开结构体。嵌套结构体和内联整数数组按[平台布局](records.md)传递。禁止私有结构体、直接按值数组、布尔、文本、向量和借用返回穿过 C ABI。同名 C 符号或不同公开类型占用同一个 C 标签时，编译在后一个签名处失败。未暴露给 C 的同名类型仍可在不同包中共存。
- `#[ptr_len]` 限用于 C 切片参数。只读与独占分别展开成 `const T *` 与 `T *`，后面紧跟 `size_t` 元素数。每段最多 65,536 字节。在任何用户契约之前，[运行时](../src/backends/c/buffers.h)检查非空要求、长度、对齐、地址回绕和涉及独占参数的字节区间重叠。空缓冲区可为空指针，转发显式零偏移时跳过指针加法。内部调用仍传递已借用切片。
- C 调用者和实现负责保证真实分配范围、内容有效、权限和生命周期。不得越界、私留指针或通过其他别名违反独占约束。外部函数、宿主 C 编译器、链接器和动态加载器均在可信基内。入口检查和运行时契约不构成形式化证明，`modifies` 仍仅检查声明。低层源码过滤器没有选择链接对象或授权外部代码的职责，集成驱动仍须管理这些输入。
- 自举 C 路径尚未独立生成头文件。下方测试借用种子生成的头文件作为独立对照。直接 ELF 在首次 C 函数名处报告 `C ABI requires the C emitter and a linker`，退出 1，避免发布无法链接的 ELF。该节点未实现直接输出可重定位对象、独立链接器，也未支持向量切片。

## 架构复核与差分

[共享前端](../bootstrap/frontend)在签名处检查 C 声明和递归可见性。C 发射器用内部函数名调用 Xeno 函数，在导入和导出入口各自完成参数转换，避免合法的 C 符号与局部临时变量重名。直接生成独立 ELF 时共用前端并拒绝该调用约定。后续增加的[原生项目驱动](bootstrap-driver.md)支持 `--emit obj` 使用系统 ABI。运行时头从配置的 `-I` 目录加载，同目录项目头不再遮住运行时声明。

初次交叉链接时，内部 `struct r16` 与客户端的 `struct Pair` 布局相同，程序能运行，但同一翻译单元内的声明发生冲突。现按记录表中唯一的类型和字段编号绑定公开名字，所有字段数组均以内联 C 数组存放。数组作为独立值时仍使用按值包装。C11 断言校验大小、对齐、偏移、字段数、符号位和数组长度。回归同时要求无外部头独立构建对象，以及预包含独立头文件后通过语法检查。三份大小和对齐都一致但字段有变的旧头文件会在编译期失败。

[自举用例](../tests/bootstrap/cabi.rs)还包括标量极值、八参数求值顺序、递归、前后条件、跨包同名标签、4 KiB 按值返回、混合宽度区间、空切片回调和入口错误位置。另将 C 保留字表、标识符变体、八种元素、类型、属性和参数位置组合成 3,029 份输入，种子与 C 二代均接受 827 份，拒绝 2,202 份，首次拒绝的字节位置全部一致。这是抽样差分，未穷举所有多错程序。

```sh
set -eu
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test c_buffers --test native \
        --test project_driver --test project_libraries --test records --test arrays \
        --test entry_values --test slices --test mut_slices
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

GCC 15.2 和 Clang 21.1 各通过上述 156 项相关测试。沿用第一段的 `d`，下列命令对每个目标文件使用两种客户端编译器。`header` 和 `wire` 无未解析的用户函数，另用共享库重复测试。其余三个样例仍需 C 端提供回调，单独链接共享库并启用 `-z defs` 应当失败。

```sh
for name in records arrays header buffers wire; do
    "$d/seed/debug/xeno" build "examples/ffi/$name.xeno" --emit header -o "$d/$name.h"
    PATH=/nonexistent "$d/xenoc-c" < "examples/ffi/$name.xeno" > "$d/$name.c"
    for cc in gcc clang; do
        "$cc" -std=c11 -Isrc/backends/c -include "$d/$name.h" -fsyntax-only "$d/$name.c"
        "$cc" -std=c11 -O3 -Isrc/backends/c -fPIC -c "$d/$name.c" -o "$d/unit.o"
        for client in gcc clang; do
            "$client" -std=c11 -O3 -I"$d" "examples/ffi/$name.c" "$d/unit.o" -o "$d/client"
            "$d/client"
        done
        if grep -q '^extern' "examples/ffi/$name.xeno"; then
            if "$cc" -shared -Wl,-z,defs "$d/unit.o" -o "$d/libunit.so" 2>"$d/err"; then exit 1; fi
            grep -q 'undefined reference' "$d/err"
        else
            "$cc" -shared -Wl,-z,defs "$d/unit.o" -o "$d/libunit.so"
            for client in gcc clang; do
                "$client" -std=c11 -O3 -I"$d" "examples/ffi/$name.c" "$d/libunit.so" -o "$d/client"
                "$d/client"
            done
        fi
    done
done
```

五份样例的 20 种对象组合、8 种共享库组合及 Clang 地址和未定义行为检查均通过。每组 `header` 遍历 8 个偏移和全部 16 位值，每组 `wire` 遍历 18 个偏移和全部 16 位值。动态符号表仅包含声明的导出。

## 从旧二代升级

沿用[跨包结构体的重建方法](bootstrap-package-records.md)，令 `old=cffaa61`、`new=acc0f92`。两版均用 `scripts/bootstrap-native-source.py` 和 `--c` 打包。两条旧二代遇到 `examples/ffi/use_host.xeno` 都在字节 0 拒绝 `extern`。移除种子后，由旧二代编译新版编译器，再连续重建两轮，并与独立构建的新版二代比较。GCC、Clang 两组都通过。旧编译器生成的首轮 C 源保留旧命名，后续两轮源码和各自的编译器逐字节一致。直接 ELF 从过渡代起已相同。升级得到的 C 编译器还通过上面的两个 `42` 调用。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 151,318 | `b681e21c96b70ffaaa6537a70063ab9d70a459995f97c303b6b81b00c6681236` |
| 过渡 C 源 | 487,382 | `c4df0040f161cdabc163db129893b3a96b3f11a9c65ac7bf43c3ae16ef87dfd9` |
| C 源固定点 | 488,566 | `74508a90037de9a4415635151022cccae302a6b9370b93851cf7cb251d89081f` |
| GCC 编译器 | 155,680 | `9dfb905d9fef71f8311efbcd772529ea259ebd5a04f27ce07796bbb2875b3217` |
| Clang 编译器 | 175,216 | `b2565d44d336389570e4bfb609e01f0048bdc9f79ebae7930c3aa41777858e0a` |

以下命令从两个历史提交取出编译器源码。`seed` 只用于生成两版第一代，随后阶段都从标准输入读取编译器。设置 `CC=gcc` 或 `CC=clang` 分别运行。

```sh
set -eu
old=cffaa61
new=acc0f92
cc=${CC:-gcc}
work=$(mktemp -d)
cargo build --locked --bin xeno --target-dir "$work/seed"
for rev in "$old" "$new"; do
    mkdir "$work/$rev"
    git archive "$rev" bootstrap std scripts/bootstrap-native-source.py src/fast/runtime.S src/native |
        tar -x -C "$work/$rev"
    "$work/$rev/scripts/bootstrap-native-source.py" > "$work/$rev.xeno"
    "$work/$rev/scripts/bootstrap-native-source.py" --c > "$work/$rev-c.xeno"
    "$work/seed/debug/xeno" build "$work/$rev.xeno" -o "$work/$rev-stage1"
    "$work/seed/debug/xeno" build "$work/$rev-c.xeno" --release -o "$work/$rev-c1"
done
cd "$work"
rm -r -- ./seed
for rev in "$old" "$new"; do
    PATH=/nonexistent "./$rev-stage1" < "$rev.xeno" > "$rev-stage2"
    chmod +x "$rev-stage2"
    PATH=/nonexistent "./$rev-c1" < "$rev-c.xeno" > "$rev.c"
    "$cc" -std=c11 -O3 -I"$rev/src/native" -x c - -o "$rev-c2" < "$rev.c"
done
PATH=/nonexistent "./$old-stage2" < "$new.xeno" > upgraded
chmod +x upgraded
PATH=/nonexistent ./upgraded < "$new.xeno" > rebuilt
chmod +x rebuilt
PATH=/nonexistent ./rebuilt < "$new.xeno" > again
cmp rebuilt again
cmp rebuilt "$new-stage2"
PATH=/nonexistent "./$old-c2" < "$new-c.xeno" > upgraded.c
"$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o upgraded-c < upgraded.c
PATH=/nonexistent ./upgraded-c < "$new-c.xeno" > rebuilt.c
"$cc" -std=c11 -O3 -I"$new/src/native" -x c - -o rebuilt-c < rebuilt.c
PATH=/nonexistent ./rebuilt-c < "$new-c.xeno" > again.c
cmp rebuilt.c again.c
cmp rebuilt.c "$new.c"
cmp rebuilt-c "$new-c2"
sha256sum rebuilt upgraded.c rebuilt.c rebuilt-c
```
