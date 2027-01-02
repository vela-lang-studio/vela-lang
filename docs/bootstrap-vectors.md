# 用自举编译器构建定宽整数向量

[共享前端](../bootstrap/frontend)与两个后端都能直接编译 [owned_bytes.xeno](../examples/verified/owned_bytes.xeno)。程序把一个 16 位字拆成两个字节，独占修改首字节，移动向量再弹出尾字节，输出 `42`。

## 元素与访问权限

- `Vec<T>` 的元素限于 `i8`、`u8`、`i16`、`u16`、`i32`、`u32`、`i64` 和 `u64`。`vec::new(T)` 解析一个类型名，允许尾逗号。`vec::new()` 仍然创建 `Vec<i64>`。自举编译器本身继续使用旧语法，旧二代能直接编译它。
- `vec::len` 返回 `i64`。`get` 和 `set` 的下标、写入范围端点和递减度量都要求 `i64`。`get` 和 `pop` 返回元素类型，`set` 和 `push` 接受完全匹配的元素。不同符号或宽度需要显式转换。
- 按值传参或返回会转移所有权。共享调用借用只读，独占调用借用可写，也可以按同一元素类型传给只读形参。借用不能存储或返回。扩容可能搬移数据，独占访问期间不能再通过原变量读写。
- 前置、后置、断言和循环不变量继续执行运行时检查。可以借用返回的向量 `&result`，也可用 `old(vec::get(v,i))` 捕获入口标量。禁止让向量或借用本身通过 `old` 逃逸。`modifies` 和 `decreases` 只检查声明并擦除，证明义务仍由种子验证器处理。

## 存储与复查

类型标签低四位保留整数种类，向量另记所有者、共享或独占权限。复查时将栈上传递的聚合值、可查询布局的值和向量分开判定，避免把高位标签当成结构体表索引。借用、移动、返回值和两个后端都使用同一组判定。保留旧的 C 临时变量编号，避免升级时仅因类型编码变化产生源码差异。

C 发射器按元素类型选择[运行时](../src/backends/c/runtime.h)函数，保留原来的 `i64` 函数名。容量按元素数计，分配字节数为容量乘元素宽度。[直接 ELF](../bootstrap/backends/x86_64)的所有者是一个映射指针，空向量可为空指针。映射头用 16 字节保存逻辑长度与映射字节数。读写先检查完整下标再按宽度寻址，窄元素读取后按符号扩展或补零。压入时若映射为空或已满，通过[固定运行时](../src/backends/x86_64/runtime.S)扩容，使用返回的新地址并更新所有者槽。两条路径都按源码顺序求值实参，再执行内建操作的边界检查。

## 重建与回归

下面的记录对应提交 `29a10a6`。在 Linux x86-64 仓库根目录执行以下命令。

```sh
set -eu
cargo build --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-target}/debug/xeno"
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test standard --test bytes \
        --test project_driver --test ownership --test mut_slices --test slices \
        --test arrays --test entry_values --test write_ranges --test records --test typed_vectors
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

GCC 和 Clang 各通过 135 项测试。两个脚本在移除临时种子后重建，比较二代、三代和交叉编译产物，再用原样示例和修改过的编译器源码检查行为。[向量回归](../tests/bootstrap/vectors.rs)覆盖以下情况。

- 每种元素压入 4,097 个值，检查符号极值、更新、邻接元素、移动和逆序弹出。C 分配探针每次扩容都搬移数据，验证最终释放的分配大小为 8,192 乘元素宽度。
- 直接 ELF 在 1,800,000 字节虚拟地址空间上限内，分别压入并逆序弹出 100 万个 `u8`、50 万个 `i16` 和 25 万个 `u32`。检查使用 Linux 的 `prlimit`。
- 54 组动态输入组合未分配、有元素和已弹空的向量，以及负数、超出 32 位和 `i64` 极值等索引。与种子解释器逐项比较输出、退出状态、陷阱原因和源码字节位置。8 次成功，12 次空弹出，越界读写各 17 次。
- 验证不同元素类型、错误实参、非法借用、分支和循环移动、契约入口值与范围端点的拒绝位置。把合法的写入范围换成等长空白，生成物逐字节不变。

额外本地差分使用 5,615 个构造、交叉类型调用、移动借用与契约样例。直接二代、由直接二代构建的 C 发射器和两种宿主 C 工具链构建的发射器均接受 461 个，拒绝 5,154 个，与种子首次报错位置一致。Clang 地址及未定义行为消毒器下重建 C 与直接 ELF，逐字节比对通过，再运行五个示例、八种宽度与 54 组动态输入。这些抽样无法排除各代共有的缺陷。

## 从旧二代升级

本节重建更名前的向量里程碑，应在 `733eccd` 的工作树中运行。同一代使用配套的头文件。跨名称边界时请按[迁移说明](xeno.md)切换第一轮的运行时头文件。

已有旧版直接二代和 C 发射器二代时，设置 `OLD_NATIVE` 与 `OLD_C` 指向这两个可执行文件。下面的命令只用旧工具、新版源码及打包和 C 构建工具。

```sh
set -eu
w=$(mktemp -d)
cc=${CC:-gcc}
scripts/bootstrap-native-source.py >"$w/new.xeno"
scripts/bootstrap-native-source.py --c >"$w/new-c.xeno"
PATH=/nonexistent "$OLD_NATIVE" <"$w/new.xeno" >"$w/1"
PATH=/nonexistent "$OLD_C" <"$w/new-c.xeno" >"$w/1.c"
for i in 1 2 3; do
    chmod +x "$w/$i"
    "$cc" -std=c11 -O3 -Isrc/backends/c -x c - -o "$w/c$i" <"$w/$i.c"
    if test "$i" -lt 3; then
        PATH=/nonexistent "$w/$i" <"$w/new.xeno" >"$w/$((i+1))"
        PATH=/nonexistent "$w/c$i" <"$w/new-c.xeno" >"$w/$((i+1)).c"
    fi
done
cmp "$w/2" "$w/3"
cmp "$w/2.c" "$w/3.c"
cmp "$w/c2" "$w/c3"
sha256sum "$w/2" "$w/2.c" "$w/c2"
```

可按[标准库版重建步骤](bootstrap-stdlib.md#从源码重建)在旧提交取得两个起点。实测旧版 `7efd5d1` 和集成基线 `2d964d5` 均在字节 32 拒绝原样字节向量示例。用 GCC 和 Clang 分别升级后，两个过渡代都能编译该示例及六个既有示例，全部输出 `42`。两条 C 路径从过渡代起就和同一宿主工具链的独立二代相同。直接 ELF 从 `2d964d5` 升级也满足此条件。从 `7efd5d1` 升级时，过渡代使用旧固定运行时，大小为 132,899 字节。随后两轮重建和独立二代逐字节一致。

| 固定点产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 132,915 | `d55169d25cb5ed1ff68926541d128c757ce18481fd5fe8db71da9c065b7a0d7e` |
| C 源码 | 403,056 | `7c365fff85a944e9b8f4c43c7bef7ebef71557b6f31c01e7911bfc596572d4a0` |
| GCC 15.2.0 编译的 C 发射器 | 130,408 | `9487090a5085be337c6525d1015a7f4196d26807bee21ea2d5a7578f8a942f8a` |
| Clang 21.1.8 编译的 C 发射器 | 146,072 | `6e9e53e42a0cf8f77df3b6d40494bc10213be81ad26379d0f1c4571cde60973a` |

实测使用 Rust 1.99.1、Python 3.14.4 和 GNU binutils 2.46。初始打包工具、标准库原文、固定运行时、分配器与编译器仍受信任，C 路径另依赖宿主工具链和头文件。当前只支持单文件及随工具链打包的标准库。向量转切片、项目驱动、Wasm 和证明器均未在这版自举编译器中实现。
