# 自举编译器的向量切片

在 `04932e8` 和回归提交 `cb54995`，自举的两条原生路径已能直接编译[网络字交换示例](../examples/verified/vector_window.xeno)。调用者借出向量中的两个字节，读取原值、按大端序写回、核对哨兵并返回 `42`。这项工作对应 V02、V05、V08、V10、V13 和 V14。路径和哈希均以该节点为准。

## 语义与架构复核

沿用[向量切片规则](vector-windows.md)与[设计记录](adr/0010-vector-windows.md)。`&v` 仍借用整个向量，`&v[..]` 借用切片。`&mut v[lo..hi]` 允许写入指定区间。向量所有者与形参借用都能作为来源。临时切片可直接读取，如 `(&v[..]).len()` 与 `(&mut v[..])[0]`。借用无法存入局部变量或逃逸到返回值。

[共享前端](../bootstrap/frontend)沿用原有切片的 `view`。端点按源码顺序各求值一次，此时保护来源并允许共享观察。独占向量形参应显式使用 `vec::len(&v)` 观察端点。计算完成后，整个来源在调用或直接读取结束前按请求权限借出。即便区间看似不相交，也不能在同一调用中再独占同一向量。`read_owner` 统一普通借用、窗口和按值传递的移动检查。调用结束后可以继续增长或移动所有者。

C 后端从运行时向量取数据指针和逻辑长度。[直接 ELF](../bootstrap/backends/x86_64)从映射头读取长度，跳过 16 字节头部，不必复制向量。空映射的地址与长度均为零。两条路径从此都复用切片的地址与元素数表示。C 转发空窗口不对空指针做零偏移加法。

复核发现，仅检查上界不超过向量长度会接受完整的 65,537 字节借用。现统一使用 `max_count` 为数组、窗口与 C 缓冲区计算每种整数的元素数上限。端点合法后再检查区间至多 65,536 字节，显式 `[..]` 也会检查。较大的向量可以按段处理。出错指向左方括号，早于下一实参的副作用。

## 复验

```sh
set -eu
cargo build --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-target}/debug/xeno"
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test vector_slices --test c_buffers \
        --test native --test project_driver --test project_libraries --test records \
        --test arrays --test entry_values --test slices --test mut_slices
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

GCC 15.2 和 Clang 21.1 各通过 165 项测试。[窗口用例](../tests/bootstrap/windows.rs)对照种子解释器，覆盖八种整数、空向量、增长后恰好 64 KiB 和超出一项、尾后空区间、已弹出元素、负数、64 位下标、借用冲突、临时读取、跨循环移动、`old` 与端点顺序。[C 客户端回归](../tests/bootstrap/cabi.rs)执行[向量回调](../examples/ffi/vector_window.xeno)。C 回调再把窗口交回 Xeno，返回后原所有者可以扩容。

在本节版本 `04932e8` 上执行[自举 C ABI](bootstrap-cabi.md#从源码到对象和共享库)的第一段命令，再沿用它生成的 `d` 和 `xenoc-c`，可对每一种 16 位输入复验回调。种子只在这里为独立客户端生成声明。外部代码必须保证指针仅在借用期间使用，不得保留地址或越界。

```sh
"$d/seed/debug/xeno" build examples/ffi/vector_window.xeno --emit header -o "$d/vector_window.h"
PATH=/nonexistent "$d/xenoc-c" < examples/ffi/vector_window.xeno > "$d/window.c"
sed 's/value += 257/++value/' examples/ffi/vector_window.c > "$d/full.c"
for gen in gcc clang; do
    for opt in -O0 -O3; do
        "$gen" -std=c11 "$opt" -Isrc/backends/c -fPIC -c "$d/window.c" -o "$d/window.o"
        for caller in gcc clang; do
            "$caller" -std=c11 -O3 -pedantic-errors -Wall -Wextra -Werror -I"$d" \
                "$d/full.c" "$d/window.o" -o "$d/client"
            PATH=/nonexistent "$d/client"
        done
    done
done
```

8 种编译组合各通过 65,536 个输入。另以原客户端运行 Clang 地址与未定义行为检查。静态补充差分覆盖 5,238 份输入，种子、直接 ELF 二代和由该二代生成的 C 发射器都接受 1,044 份，拒绝 4,194 份，首个拒绝字节一致。动态补充差分按每个输入字节的高低四位选择两个端点，八种整数共 2,048 组，比较写入后全部元素、输出、出错位置与原因。直接 ELF、GCC 优化构建以及带地址和未定义行为检查的 Clang 构建都与种子解释器一致。运行时陷阱通过退出进程报告，该组陷阱路径未做退出泄漏检查。

## 旧二代升级

在[重建脚本](bootstrap-cabi.md#从旧二代升级)中令 `old=2f7bba0`、`new=04932e8`。旧二代都在 `examples/verified/vector_window.xeno` 的字节 530 拒绝原始输入。移除临时种子后，两条升级路径从过渡代起就与独立新版二代逐字节一致。升级后的编译器通过十个独立样例，包含上述交换示例。GCC 和 Clang 工具链内部分别比较 C 编译器文件。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 152,328 | `e44116826f28c9aa9243dbad92a8355e7a8d29bb47d925e1303bf9264f473c17` |
| C 源 | 491,819 | `9e8eb45ddfaa618a12bdf686abe2156158b99c7e02125b95dd9686f5e1dcbde0` |
| GCC 编译器 | 155,712 | `b15c50972296848d8c04cb45cc3a8ab953efee8b895cf4f6c49e956a5a36b21e` |
| Clang 编译器 | 175,280 | `03d1d89b66a1eac3b5a32193d5a8567f112c980f377b4f48defb61295602d9c4` |

该节点继续拒绝直接 ELF 的 C ABI，真实回调由 C 发射器和宿主链接器完成。形式化验证仍由种子提供。以上差分和固定点不证明编译器、外部 C 实现或分配器正确。
