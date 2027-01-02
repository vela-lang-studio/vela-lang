# Xeno 单文件编译器自举

单文件编译器共用前端。以下说明生成 C 的路径。另有[直接原生自举](bootstrap-native.md)，打包运行时并产生第一代后，编译器能直接生成 Linux x86-64 ELF。两个发射器可以交叉重建。

[共享前端](../bootstrap/frontend)和 [C 发射器](../bootstrap/backends/c)均用 Xeno 编写。先用 [`scripts/bootstrap-native-source.py --c`](bootstrap-stdlib.md) 打包三个标准库模块，得到完整的单文件编译器源码。编译器从标准输入读取一份 UTF-8 源码，向标准输出生成一个 C11 翻译单元。它能编译自身，也能编译新程序。词法分析、签名收集、表达式解析、控制流、类型与所有权检查、临时值和释放代码生成都在这份 Xeno 源码中完成。

## 复验

在 Linux x86-64 的干净工作树中，准备构建种子的 Rust/Cargo、Cargo.lock 中的依赖、Python 3、GNU binutils、GCC 或 Clang、系统 C 开发环境和常规 shell 工具。临时目录须允许执行。仓库根目录可直接运行以下命令。

```sh
scripts/bootstrap.sh
CC=clang scripts/bootstrap.sh
cargo test --locked --test bootstrap
```

[脚本](../scripts/bootstrap.sh)默认把种子构建到独立临时目录并删除构建缓存。已有可信的种子时，可以用 `XENO=/absolute/path/to/xeno scripts/bootstrap.sh` 跳过 Cargo。脚本只操作该可执行文件的临时副本。`CC` 应为一个可执行文件名或路径。

1. 在私有临时目录打包出 `xenoc.xeno` 并复制 [runtime.h](../src/backends/c/runtime.h)。用 `xeno build xenoc.xeno --release -o stage1` 生成第一代，随后删除种子副本。
2. 第一代从标准输入读取自身源码，产生 `stage2.c`。用 `cc -std=c11 -O3 -I. -x c - -o stage2 < stage2.c` 生成第二代。后续步骤不再调用 Cargo、Rust 前端或种子。
3. 第二代读取同一份源码，以相同选项生成 `stage3.c` 和第三代可执行文件。两次 C 编译都从标准输入取源码，避免不同文件名写入目标文件。分别用 `cmp` 逐字节比较 C 文件和原生文件，并打印 SHA-256。
4. 第二代和第三代分别编译一个新的字节流程序。两次读取、前向调用、向量转移和短路运算应产生 `sum=42` 和换行。两代还必须拒绝缺少分号、返回类型错误、移动后使用和借用冲突。每条负例都检查退出码和诊断。
5. 改动一份自举源码里的缺失入口诊断，再用第三代编译。改动版和原版应分别给出新的和原有的诊断。这检查了重新编译的工具会随源码变化。

可按以下步骤在单独的临时目录保留产物，检查第二代生成的 C 或可执行文件。各步须在上一步成功后运行。

```sh
set -e
work=$(mktemp -d)
cargo build --locked --bin xeno --target-dir "$work/seed"
scripts/bootstrap-native-source.py --c > "$work/xenoc.xeno"
"$work/seed/debug/xeno" build "$work/xenoc.xeno" --release -o "$work/stage1"
"$work/stage1" < "$work/xenoc.xeno" > "$work/stage2.c"
cc -std=c11 -O3 -Isrc/backends/c -x c - -o "$work/stage2" <"$work/stage2.c"
"$work/stage2" <examples/count.xeno >"$work/count.c"
cc -std=c11 -O3 -Isrc/backends/c -x c - -o "$work/count" <"$work/count.c"
"$work/count"
nm -u "$work/stage2"
```

`count` 的预期输出为 `42` 和换行。编译器边检查边生成 C。输入出错时，标准输出可能已有部分代码，末尾以 `#error byte` 给出从零起算的源字节偏移和原因，随后以断言失败退出。标准错误里的断言位置属于编译器自身。**只可将退出码为零的输出交给 C 编译器。**

## 支持范围

- 单文件、显式 `return;` 或 `return expr;`、简单语句分号、局部类型推断、`let mut`、赋值、`if`、`else`、`while`、前向引用和递归。入口为无参数的 `fn main()` 或 `fn main() -> i64`。
- [八种定宽整数和受检转换](bootstrap-widths.md)、`bool`、`str`、[八种整数向量](bootstrap-vectors.md)、共享和独占调用借用。支持[文本、向量和字节流](standard-library.md)中的操作，可以调用[数值库 `math`、对齐库 `mem` 和字节序库 `bytes`](bootstrap-stdlib.md)。调用实参和二元操作数依次求值，短路右侧只在需要时执行。支持十进制、十六进制和二进制整数字面量，允许数字间的下划线。普通加减乘与取负检查溢出，除法和取余先检查零及最小值与负一的组合。按位与、或、异或、取反、左右移遵循[整数规则](language.md)，移位量须为非负 `i64`，并小于左操作数的位宽。
- `requires`、`ensures`、`invariant` 和 `assert` 在运行时检查。后置条件在所有正常返回路径合流后执行，循环不变量在每次判断条件前执行。前三者和度量表达式允许[序列的只读观察](bootstrap-observations.md)，后置条件可以用 `&result` 读取返回的向量，用 [`old`](bootstrap-old.md) 保存入口观察。函数和循环的 [`decreases` 度量](termination.md)及[`modifies` 写入范围](bootstrap-ranges.md)都会检查类型、作用域和借用，不生成执行代码。自举编译器不提供 [SMT 静态验证](verification.md) 或目标代码正确性证明。
- 语句块最多嵌套 64 层，每个表达式最多 128 次递归解析。源码允许 UTF-8 注释和字面量，词法分隔限 ASCII 空白。参数和实参列表可有一个尾逗号。普通应用须有入口。[库帧](bootstrap-modules.md)允许导出 C 函数。支持 `pub`、[结构体、字段更新与布局查询](bootstrap-records.md)、[定长整数数组](bootstrap-arrays.md)和[共享与独占切片](bootstrap-slices.md)。也接受含应用入口的[多包输入](bootstrap-modules.md)。尚不支持从磁盘解析清单、`extern`、JIT、Wasm、无宿主目标或生成目标文件的命令行选项。

## 检查与生成

第一遍读取函数签名，按名称的源码偏移、返回类型、契约或函数体起点、参数个数和各参数的名称与类型保存。第二遍按优先级解析表达式，先检查操作数，再生成带类型的 C 临时值。C 函数与变量使用数字编号，字面量转成固定三位八进制字节。源码中的名称和字符串不能改变 C 的词法结构。

解析状态先保存游标、临时编号、表达式预算、契约模式、表达式根位置、名称索引末尾、最近借用的绑定、入口观察游标、延迟的借用错误和最后一个向量所有者。名称索引按函数源码大小选择桶数。每个绑定保存声明位置、类型、可变性、移动状态、调用借用、同一桶和借用栈中的前一个绑定，以及每轮首次需要旧值的位置和确定写入标志，并链接到前一个所有者。索引冲突时逐个核对完整名称，离开块时按逆序还原桶头。正借用编号记录最早的共享借用，负编号记录独占借用。嵌套调用结束时，按取得顺序逆向释放本次新增的借用。借用不能存入变量或从函数返回。

移动通过 `xeno_rt_take` 清空原槽位。覆盖赋值先求右值再释放旧值，离开块和提前返回按声明逆序释放局部所有者。分支只合并能继续执行的路径。短路右侧的移动按可能发生处理。每轮在确定赋值之前需要的旧值必须在所有回到循环头的路径上可用。若两个分支都写入了向量，再读写并转移它的所有权是安全的。内层循环可能执行零次，不能单靠内层赋值初始化外层绑定。

## 证据和限制

[集成测试](../tests/bootstrap.rs)使用正式命令行启动第一代，让它编译第二代。对照第二代产物、手算结果和种子解释器，检查标准输出、退出码以及运行时错误的原因和源码字节位置。用例包括 [bytes.xeno](../examples/bytes.xeno)、[count.xeno](../examples/count.xeno) 、[clamp.xeno](../examples/verified/clamp.xeno) 和 [bitfield.xeno](../examples/verified/bitfield.xeno)。测试先复现了无结果调用误作整数、分支返回后误报移动、漏检上一轮移动、结束刷新失败和契约错误定位偏差，修正后保留了回归用例。

在 Linux x86-64、Rust 1.99.1 和版本 `78ca00f` 的本地复验中，GCC 15.2.0 与 Clang 21.1.8 生成的两代 C 各为 167,243 字节。下表记录同一工作树中第二代与第三代分别相同的 SHA-256。环境或编译器变更可改变散列，验收以本次运行的 `cmp` 为准。

| 产物 | 同一轮两代的 SHA-256 |
| --- | --- |
| 两套工具链的 C 源码 | `3f6fc5925758ced4eeeb07318e4a92816cc8ba9f5e26047a7ad223ecc5d6df4b` |
| GCC 原生程序 | `a6c60efd9c3e4e2430aba841949afe93c41db7069d0330682018444f2f469aa6` |
| Clang 原生程序 | `59deed945c457bc4992455972c0fa5cc240c8512dff4b5687872ae528b5228f6` |

另用 Clang 的 `-fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer` 和泄漏检测运行两项集成测试，所测路径通过。正常退出和提前返回保证释放。独立复查还构造了已分配向量后越界的进程级陷阱，该路径直接终止，不逐帧释放。泄漏检查器会报告未显式释放的分配。

该固定点覆盖 Xeno 单文件编译器。[Xeno 项目驱动](bootstrap-driver.md)可独立建锁、检查并构建应用和库，Rust 种子仍提供完整项目管理和其他后端。C 路径依赖宿主 C 编译器的受检算术内建函数、系统链接器、C 运行库和随仓库提供的运行时头文件。全局函数名仍线性查找。局部名称已使用索引，同桶冲突很多时仍会退化。资源耗尽、递归栈深度、终止性、种子与各代共有的缺陷以及宿主工具链正确性，均未通过固定点得到证明。
