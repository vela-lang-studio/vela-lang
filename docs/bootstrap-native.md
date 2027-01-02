# Xeno 的 Linux x86-64 原生自举

在这一条[单文件自举](bootstrap.md)路径上，Xeno 编译器从标准输入读取 UTF-8 源码，向标准输出写出可独立执行的 ELF64。Rust 种子生成第一代。第一代和后续各代都可以直接编译自己的完整源码，编译过程无需 C 编译器、汇编器、外部链接器、动态加载器或外部运行时文件。

## 复验

在 Linux x86-64 上准备 Rust、Cargo 和锁定依赖，Python 3、GNU binutils、常规 shell 工具和一个允许执行的临时目录。构建 Rust 种子本身需要宿主链接工具。已有可信种子时可设置 `XENO=/absolute/path/to/xeno`。在仓库根目录运行以下命令。

```sh
scripts/bootstrap-native.sh
cargo test --locked --test bootstrap -- elf
```

[脚本](../scripts/bootstrap-native.sh)在私有临时目录构建第一代并删除种子副本。编译时将 `PATH` 指向不存在的目录。脚本逐字节比较第二代和第三代，检查第二代没有动态加载依赖。两代各自编译一个接收两位十进制数的程序，检查正常输入和触发断言的输入，再拒绝缺分号、隐式返回、错误类型、越出作用域、移动后使用与借用冲突。第三代还要编译诊断文本改变的编译器。变更版必须显示新的诊断，用它编译原源码必须恢复原来的 ELF。

可选的 `scripts/bootstrap-native.sh --cross` 在直接原生自举成功后再使用 `CC` 指定的 C 编译器。它让原生第二代从打包后的 C 后端源码生成一个能输出 C 的编译器。由该工具把原生编译器源码编译成 C，交给宿主 C 编译器生成可执行文件。运行这个可执行文件再次编译原生源码，要求得到的 ELF 与直接路线的第二代逐字节相同。两条路径仍共享前端与运行时语义。

以下步骤保留各代产物，便于独立检查。正常输出包括 `42` 和换行。也可以用 `strace -f -e execve,execveat ./stage2 < compiler.xeno > traced` 跟踪第二代，检查它没有执行其他程序，再用 `cmp traced stage3` 复核。

```sh
set -e
work=$(mktemp -d)
cargo build --locked --bin xeno --target-dir "$work/seed"
scripts/bootstrap-native-source.py > "$work/compiler.xeno"
cp examples/count.xeno "$work/"
cd "$work"
./seed/debug/xeno build compiler.xeno -o stage1
rm -r -- ./seed
PATH=/nonexistent ./stage1 < compiler.xeno > stage2
chmod +x stage2
PATH=/nonexistent ./stage2 < compiler.xeno > stage3
cmp stage2 stage3
sha256sum stage2 stage3
readelf -lW stage2
chmod +x stage3
PATH=/nonexistent ./stage3 < count.xeno > count
chmod +x count
./count
```

编译错误会以状态 1 退出。标准输出的 `#error byte` 行给出从零起算的源字节偏移和原因。标准错误里的断言位置属于编译器自身。原生发射器把整个 ELF 暂存在内存中，检查完成才开始输出。写入失败仍可留下截断文件，**只允许执行退出状态为零时生成的文件**。所编译程序在运行时陷阱会向标准错误报告源位置与原因，并以状态 1 结束。

## 单文件源码与可信基

[源码生成器](../scripts/bootstrap-native-source.py)在构建第一代之前执行一次。它读取[公共清单](../bootstrap/sources)中的前端和类型表，再按[后端清单](../bootstrap/backends/x86_64/sources)接上 [Xeno 的 x86-64 发射器](../bootstrap/backends/x86_64)。两条路径都把[标准库源码](bootstrap-stdlib.md)打包进编译器。加 `--c` 时选择[独立的 C 发射器](../bootstrap/backends/c)，生成用于 [C11 路径](bootstrap.md)的完整源码。两条路径共用签名收集、表达式解析、类型、作用域、所有权和借用检查。检查器按求值顺序调用发射函数，C 后端输出具名临时变量，原生后端生成机器指令。

生成器仅用 `as`、`ld`、`objcopy` 和 `nm` 处理[固定运行时](../src/backends/x86_64/runtime.S)。它把从零地址链接的 `.text` 字节编码为一个十六进制 Xeno 字符串，把运行时入口偏移编码为 Xeno 函数。用相同工具运行生成器两次可用 `cmp` 检查源码一致性。运行时提供字节流、十进制输出、向量映射和错误退出。编译器自身、ELF 文件头、函数体和跳转位移都由 Xeno 源码生成。保留 `compiler.xeno` 和第一代可执行文件就可以在同一目标平台继续自举。

原生发射器用相对寻址生成静态 PIE。程序头只有可读可执行的 `PT_LOAD` 和不可执行的 `PT_GNU_STACK`。函数定义前的调用和提前返回通过待修补的相对位移链连接，标签确定后回填。文本以长度和字节存放在只读映射中，执行流跳过字面量。实参从左到右入栈。函数保存返回槽，局部标量占一个 8 字节栈槽，数组和结构体按布局向上取整占连续栈槽，正常离开块时逆序释放所有者并弹出局部槽。提前返回先保存结果并释放活动所有者，跳到统一的后置条件检查处，再恢复调用者栈帧。借用指向所有者槽，向量扩容可以更新映射地址。

种子工具链、源码生成器、运行时汇编和处理它的工具、两代可能共有的编译器缺陷、Linux 系统调用和处理器语义都需要信任。固定点只说明给定源码的产物可重复。它没有证明编译器正确、消除初始种子信任或建立端到端形式化保证。

## 覆盖和限制

- 支持[自举子集](bootstrap.md)中的显式 `return`、简单语句分号、分支循环、前向调用与递归、[八种受检整数与转换](bootstrap-widths.md)和位运算、[结构体、布局查询与字段更新](bootstrap-records.md)、[定长数组](bootstrap-arrays.md)、[切片读写](bootstrap-slices.md)、[序列契约](bootstrap-observations.md)、[入口值](bootstrap-old.md)、`bool`、`str`、[八种整数向量](bootstrap-vectors.md)、调用借用、字节流和[标准库](bootstrap-stdlib.md)。前置条件、后置条件、循环不变量和断言运行时检查。[`modifies` 和 `decreases`](bootstrap-ranges.md)检查类型、作用域与借用，不发射表达式或字面量。
- 接受单个带入口的用户文件或[依赖已解析的多包输入](bootstrap-modules.md)，可调用内置的三个函数模块。[项目驱动](bootstrap-driver.md)增加磁盘读取、建锁、C 声明和目标文件。内部调用用私有栈约定，C 互调使用独立的 [System V 入口](../bootstrap/backends/x86_64/abi.xeno)。[标量验证](bootstrap-verification.md)有独立入口。解释器、JIT、Wasm、全量契约检查与证书仍由种子提供。
- 沿用 64 层语句块限制、每个表达式 128 次递归解析预算以及按读取和确定写入判断的循环移动检查。ELF 大小限制为 2 GiB 以下，运行时源码位置按 32 位编码。源码与产物用每字节一个 `i64` 的向量暂存，每字节读写需单独系统调用。内存、栈深度和映射数量受宿主限制。陷阱终止进程，不逐帧释放。

## 实测证据

在版本 `eea27f4`、Linux x86-64、Rust 1.99.1、Python 3.14.4、GNU binutils 2.46 上，打包的编译器源码为 50,520 字节。第一代为 60,827 字节，第二、三代均为 58,937 字节，SHA-256 同为 `dac17f920b37c650ec8dbc4773b5eaa2ae139068f7a2e7ba89f4d3f34d1ee9a4`。跟踪第二代重编过程仅见它自己的 `execve`。环境和源码变化可改变散列，以本轮 `cmp` 为准。

[集成测试](../tests/bootstrap.rs)给 C 和直接 ELF 两条路径运行同一组程序，核对手算结果、种子解释器的标准输出、退出状态以及陷阱原因和源字节偏移。额外交叉复验中，用原生第二代编译 C 输出版，再让该工具经 C 路径重建原生编译器。GCC 15.2 和启用 ASan、UBSan 的 Clang 21.1.8 生成的工具都复现了上述 ELF。这项交叉复验单独使用 C 工具链。

[扩展整数后的复验](bootstrap-widths.md)在 `eda196d` 重新打包得到 55,248 字节的 Xeno 源码。第一代为 63,374 字节，第二代为 61,289 字节。从旧版第二代直接升级、再编译两轮均与新版种子生成的第二代完全一致。

[支持序列契约后](bootstrap-observations.md)，`771c698` 的第二代为 64,174 字节。两种发射器均可读取向量返回槽，且不把所有权交给后置条件。
