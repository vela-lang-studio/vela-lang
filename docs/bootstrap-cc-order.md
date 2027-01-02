# 自举优化构建的归档与 C 源码顺序

[统一工具链](bootstrap-toolchain.md)的 `build --release` 接受重复的 `--link FILE`。在 Linux x86-64 上，受信任的 C 源码、ELF 可重定位目标文件和带索引的普通静态库可以任意交错。[共享库](bootstrap-cc-dynamic.md)须在它们之后。传入链接文件需要 `--allow-ffi`。调用者应按所选宿主链接器的规则安排依赖顺序。

## 调用 Xeno 静态库，再从库回调 C

在仓库根目录运行。令 `X` 指向已有的自举工具链可执行文件。示例把[应用](../examples/ffi/use_host.xeno)需要的 `c_add` 放在 Xeno 静态库中，在后面的 C 文件中提供库需要的 `c_tail`。

```sh
set -eu
d=$(mktemp -d)
cat > "$d/add.xeno" <<'XENO'
extern "C" fn c_tail(value: i64) -> i64;

pub extern "C" fn c_add(x: i64, y: i64) -> i64 {
    return x + c_tail(y);
}
XENO
cat > "$d/tail.c" <<'C'
#include <stdint.h>
int64_t c_tail(int64_t value) { return value; }
C
"$X" build "$d/add.xeno" --allow-ffi --emit static -o "$d/libadd.a"
for cc in gcc clang
do
    "$X" build examples/ffi/use_host.xeno --release --cc "$(command -v "$cc")" \
        --allow-ffi --link "$d/libadd.a" --link "$d/tail.c" -o "$d/app-$cc"
    test "$("$d/app-$cc")" = 42
done
```

两条路径都应得到 `42`。静态库生成时允许保留待解析的 C 符号。最终应用的链接器负责选中库成员，并解析它们的依赖。这里调用的 `c_tail` 仅在库的声明中出现，外部实现者负责让 C 签名和库内声明一致。

## 同一个链接步骤

[构建入口](../bootstrap/cli/toolchain/release.xeno)先检查所有输入，保留到最后一个 C 文件为止的先后顺序。外部 C 文件仍由[宿主适配](../bootstrap/cli/toolchain/linux_cc.xeno)逐个编译，强制包含由本次应用快照生成的 C 声明。应用和外部 C 的目标文件均经过 ELF 检查。最终只调用一次宿主链接器。

- 没有 C 文件时，程序目标文件作为单一主输入。后续目标文件、库和装载参数按顺序传给链接器。
- 所有 C 文件都先于静态库时，程序和前段的显式对象仍通过[内部归档](bootstrap-cc.md)整体传入。恢复按需提取模式后才传入用户的静态库。
- 静态库和后续 C 文件交错时，前段的程序、已编译的 C 文件和显式目标文件各自占用一个密封的匿名文件。宿主适配用 [`process::run_files`](process.md) 在对应的参数位置传递文件名，用户静态库保留自身的绝对路径和位置。最后一个 C 文件之后的参数按原规则传入。

例如 `app.o first.a middle.c second.a end.c` 中，GNU ld 可以为 `middle.c` 的引用从 `second.a` 提取成员。把 `second.a` 移到 `middle.c` 之前时，GNU ld 通常不会因后续出现的新引用回查该库。需要再次检查该库时应在后面再次显式传入它。其他链接器可能采用不同的提取规则。

## 可用范围

匿名文件在宿主工具执行期间占用文件描述符。进程和子工具须能通过 `/proc` 访问这些文件。使用独立的 `--cc` 包装程序时，它必须等待链接完成。工具失败或输出没有通过可执行文件及依赖检查，均不发布新程序。权限、描述符和内存资源仍由宿主限制。自 `dd6194a` 起，进程接口报告的准备、启动或收集错误另附宿主错误编号。例如 `C linker failed (host errno 24, too many open files)` 表示描述符上限不足。链接器本身的非零退出保留其标准错误。

调用方须保证外部路径和工具在构建期间稳定。工具会按路径重新打开外部源码、归档及末段目标文件。预先核对 ELF 格式不能证明外部签名、机器码或最终装载行为。导入外部函数的构建仍不接受 `--verified` 或 `--total`。本次变化限于自举优化应用，直接开发链接、独立归档和[机器码证书](bootstrap-certificates.md)沿用原有范围。

## 回归与取舍

以下命令在已准备好依赖、GNU binutils、GCC、Clang 和相应证明工具的环境运行。

```sh
for CC in gcc clang
do
    export CC
    cargo test --offline --locked --test selfhost -- toolchain::release_order toolchain::optimized
done
```

[命令回归](../tests/selfhost/toolchain/release_order.rs)覆盖未使用成员、两次交错、构造顺序、弱定义、归档提前造成的缺符号、失败后的旧输出及启动对象影响。对启动对象的测试把同一份 C 源直接交给宿主作对照。GNU ld 的启动文件已提供弱定义 `data_start` 时，普通链接会跳过另一个带构造函数的归档成员。试验中提前用 `-nostdlib -r` 合并前段会多提取这个成员，程序输出从 `42` 变为 `17`。该方案已舍弃。

按 `improve-codebase-architecture` 复查 [V02、V05、V08 至 V11、V13 至 V18](requirements.md)。文件顺序由项目驱动维护。宿主适配负责传参和状态，格式检查与其他原生路径共用。保留内部归档路径使原先可用的项目无需增加描述符预算。实测在 20 个描述符的上限下，24 个已有目标文件加一个 C 文件再加归档仍可链接。将归档移到这些对象前面时，新路径需要 26 个匿名文件，达到上限会失败并保留旧程序。恢复正常限额后得到 `42`。

在 `25d11af`，GCC 调试和 Clang 发布各通过 100 项关联回归。直接原生和两种 C 重建的工具链分别执行 74 组链接对照与 20 组额外检查。每轮包括 66 组成功、8 组按预期拒绝，额外检查涉及错误工具输出、资源不足和重复生成。实例包含 GCC 的两种 LTO 归档，仅说明本次宿主组合可用。一般的 LTO、任意启动文件和自定义工具组合没有兼容性保证。

同一版本的三代自编、独立重链接、[从旧驱动升级](bootstrap-output.md#从旧驱动升级)和两种 C 编译器重建的原生程序 SHA-256 均为 `92c2f954c6e94c6b8132fee255cad09c931c4bfb3067c4974876cff3573e3d39`。两条路径再生成的完整 C 源和原始 C 源逐字节一致。测试只涉及给定版本及环境。
