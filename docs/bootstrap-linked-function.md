# 复验链接后函数的指令字节

对应[核心诉求](requirements.md) V09c、V09d、V10、V13、V15 至 V18。将[受证对象](bootstrap-certificates.md)链接进 C 程序或共享库后，可以逐字节复验最终 ELF 文件中同名函数的指令。

[自举链接器](../bootstrap/linker/elf64/function.xeno)的 `link_check_function(object: &Vec<u8>, image: &Vec<u8>) -> i64` 接受两个只读快照。成功返回正的函数字节数，失败通过现有链接诊断拒绝。比较过程不读取路径，不调用外部工具，也不执行被检查的映像。调用方可以先检查字节，但必须在**同一份对象**的源码、对象布局和证明也通过后，才能报告受证函数的复验结果。

[种子链接器](../src/linker/elf64.rs)通过 `xeno::check_linked_function(object, image)` 提供同一检查。两个实现分别解析 ELF。它们只接收字节，均由 `verify --object` 负责证明与发布。单独调用链接模块得到的长度不能当作受证结果。

## 从 C 程序复验一个函数

在仓库根目录使用带有 `--linked` 选项的[统一工具链](bootstrap-toolchain.md)，并确保 `cc` 和 Lean 可用。

```sh
set -eu
work=$(mktemp -d)
src=proof/examples/successor.xeno
proof=proof/examples/successor.lean
xeno build "$src" --emit certified-obj --proof "$proof" -o "$work/successor.o"
cc -std=c11 -O2 -fPIE -pie proof/examples/caller.c "$work/successor.o" -o "$work/caller"
xeno verify "$src" --object "$work/successor.o" --linked "$work/caller" \
    --proof "$proof" --emit-lean "$work/Replay.lean" > "$work/report"
cat "$work/report"
grep -Fx "matched 121 linked function bytes" "$work/report"
grep -Fx "linked image sha256 $(sha256sum "$work/caller" | cut -d' ' -f1)" "$work/report"
lean -DwarningAsError=true "$work/Replay.lean"
"$work/caller"
```

种子和自举驱动都支持本例。成功报告的长度只统计指定函数，`linked image sha256` 则覆盖整个最终文件，包括节表和未装载的数据。该摘要与比较使用同一份映像快照。需要留档时保存源码、对象、手写证明、完整映像和命令报告。重新部署前核对摘要，文件有变动就重新复验。

`--linked` 只能在 `verify --object` 里出现一次。命令首先检查映像中的函数是否与同一份对象相符，再复核源码和对象上的定理，最后独占创建可选的 `.lean` 文件并报告匹配结果。省略 `--proof` 时执行自动验证。单独重放 Lean 文件只复验对象对应的定理，映像匹配和摘要由受信任的读取器与命令保证。

若仅改动目标文件内的源码摘要，即使指令相同，证书复核也会拒绝该对象，且不会发布 Lean 证明文件。例子最后一步单独运行 C 客户端。

## 复验范围

| 输入 | 接受条件 |
|---|---|
| 目标文件 | 当前 Linux x86-64 ELF64 小端格式的 `ET_REL`。保留的空符号之外只有一个函数，起点为零，覆盖整个代码节。拒绝 REL、RELA、RELR 重定位节 |
| 可执行程序 | `ET_EXEC` 或有解释器的常规 PIE，需有文件支持的可执行入口。静态 `ET_EXEC` 可无动态表。对无解释器的静态 `ET_DYN` 只接受[保留符号的 Xeno 布局](bootstrap-retained.md)。程序中的函数可以不对外导出 |
| 共享库 | 入口为零、无解释器的 `ET_DYN`，必须有对应的动态定义。允许只有动态符号表的 Xeno 共享库 |
| 静态库 | 先将所需成员链接进最终映像，再检查该映像。归档没有可直接复验的装载映射 |

若保留普通符号表，其中必须有该定义。若动态符号表也记录了同名符号，两者的类型、绑定、可见性、节索引、地址和长度都必须相同。两表中至少一张须命中。按[符号表](https://gabi.xinuos.com/elf/05-symtab.html)与[字符串表](https://gabi.xinuos.com/elf/04-strtab.html)检查空项、全局符号范围与名称原始字节。仅接受唯一、已定义、默认可见的全局强函数。仅从共享库导入该函数的客户端应改验实际提供定义的共享库。

用符号虚拟地址减去节地址，再加节文件偏移，得到指令的完整文件范围。该范围须位于只读可执行的 `SHT_PROGBITS` 节内。独立按[程序头](https://gabi.xinuos.com/elf/07-pheader.html)定位同一范围，要求恰有一个可读、可执行且不可写的 `PT_LOAD`，两种定位的文件偏移完全一致。检查文件和内存大小、页内偏移及对齐。其他装载段不得覆盖相同虚拟页，也不得重复引用该函数的文件字节。目标页大小与机器 ABI 由[现有平台模块](../bootstrap/linker/linux_x86_64/entry.xeno)提供。

动态表复用[已有读取器](../bootstrap/linker/elf64/dependencies.xeno)核对符号表、字符串表和装载地址。拒绝文本重定位声明、压缩 RELR 与已分配 REL/RELA 表中[重定位起点](https://gabi.xinuos.com/elf/06-reloc.html)落在函数所在页的情形。同页的其他重定位也可能被保守拒绝。每个受证字节都要与对应的文件字节相同，无法定位时不会在文件中搜索相似指令。

## 结论与限制

该检查只确认两个快照中指定范围逐字节相同。ELF 读取器、字节比较和调用方对输入快照的管理仍在可信基内。现有 Lean 定理的范围不变。它不覆盖整个链接器、所有重定位写入、加载后的内存、符号抢占、实际调用目标、调用方前置条件或外部 C 代码。若文件之后变化，需重新复验。

没有节表、没有可用的同名定义或映射含歧义时会失败。Xeno 默认静态应用没有节表。需要复验时，用自举驱动的 [`link --emit exe --keep-symbols`](bootstrap-retained.md) 保留符号。其他目标平台和交叉编译仍未启用。

## 回归与复查

```sh
CC=gcc cargo test --locked --test bootstrap_linked
CC=clang cargo test --locked --test bootstrap_linked
```

[回归入口](../tests/bootstrap_linked.rs)用 `successor` 的手写证明生成目标文件，独立编译 Xeno 链接模块，在无外部工具搜索路径的子进程中复验。固定地址程序、PIE、C 与 Xeno 共享库均返回 121 个匹配字节，另有独立 C 调用。对[异常样本](../tests/bootstrap_linked/image.rs)同时断言退出状态和诊断。覆盖改动首、中、末字节，节表指向装载段外的一份完整副本，重复或可写映射，动态表矛盾，重定位与截断。

另以[十六份受证对象](bootstrap-certificates.md)逐件对照已有手写和自动证明产物。用自举编译器构建独立检查程序，复验 GCC 和 Clang 各生成的固定地址程序、PIE、从 Xeno 静态归档提取成员的 PIE、完全静态程序和共享库，另验一份 Xeno 共享库。11 个映像各包含 6,235 个匹配指令字节。[C 示例](../proof/examples/linked.c)分别调用这些函数并检查结果。

本轮 `improve-codebase-architecture` 将节、符号和装载映射的核对集中在一个链接模块内，证书后端与命令无需解释 ELF 字段。复查后补上对动态段缺符号表、保留空项被占用、定义落在局部范围和缺节表的拒绝。既有普通链接流程、目标约束和证明预算保持不变。

在 `97e7d6a` 上复验同一批十六个对象和带 C 客户端的最终文件，两个命令均报告 `d5a80ca7c391552e35048b2f5cf7a2e911307333b74d74187f37552854513467`。两者独立生成的证明逐件与原始证明一致。另用包装脚本在启动真实 Lean 时更新磁盘对象与映像，两者均报告之前读取的快照，下一次请求均拒绝新内容。摘要只标识本次映像，换用其他链接器或参数时需按实际文件核对。
