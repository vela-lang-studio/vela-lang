# 用 Xeno 重放编译器中的三个函数

在 Linux x86-64 源码树根目录执行 `xeno bootstrap --replay-core -o 新目录`。它编译一个包含三个手证函数的 Xeno 工具，并检查链接后的实际调用。只在[统一工具链](bootstrap-toolchain.md)提供此入口。普通[三代重建](bootstrap-rebuild.md)保持七包，不需要 Lean。首次冷启动见[构建和复验](bootstrap-toolchain.md#构建和复验)。

## 快速复验

`X` 指向已有的自举工具，`TMPDIR` 指向私有临时目录。需要可信的 Lean 4.19.0 和 Linux 上的 `/usr/bin/env`、`/usr/bin/timeout`、`/usr/bin/prlimit`。指定 `--lean` 时传入绝对路径。以下两次复验均在空工具搜索路径下执行，无需 Rust、Python、Z3、宿主编译器、汇编器、链接器或反汇编器。

```sh
set -eu
d=$(mktemp -d)
lean=$(command -v lean)
replay() {
    env -i PATH=/nonexistent TMPDIR="$d" "$1" bootstrap --replay-core --lean "$lean" -o "$2"
}
replay "${X:?}" "$d/one"
replay "$d/one/xeno" "$d/two"
for f in xeno xeno.o region.o address.o loan.o RegionSpec.lean AddressSpec.lean LoanSpec.lean; do
    cmp "$d/one/$f" "$d/two/$f"
done
diff -r "$d/one/default" "$d/two/default"
diff -r "$d/one/project" "$d/two/project"
"$d/one/xeno" build examples/offline --locked --offline -o "$d/answer"
test "$("$d/answer")" = 42
```

单次命令只重建一代。命令成功时输出三个函数各自的指令字节数，以及最终可执行文件的 SHA-256。用这一版再执行 `bootstrap --rebuild` 可恢复普通七包工具。

## 证据与范围

| 受证定义 | 字节 | 已核对的调用方 | 手证和附加结论 |
| --- | ---: | --- | --- |
| [`link_region_end`](bootstrap-verified-core.md) | 897 | `xeno::link_region` | `Xeno.object_correct`、`Xeno.regionResult` |
| [`link_address`](bootstrap-verified-address.md) | 569 | `xeno::link_relocate_section` 与 `xeno::link_retain` 各一次 | `Xeno.object_correct`、`Xeno.addressResult`、`Xeno.bssSymbol` |
| [`loan_action`](bootstrap-verified-loan.md) | 884 | `xeno`、`c`、`certificate`、`interpreter`、`verify`、`wasm` 六个包各自的 `access` 调用 `loans::decide`，后者只转发一次 | `Xeno.object_correct`、`Xeno.loanResult`、`Borrow.loanDecision` |

1. [项目组装](../bootstrap/cli/toolchain/replay/project.xeno)先把原七包放入 `default`，再在 `project` 建立独立的八包调用方，保留两份锁。只替换上述定义和六处借用调用。对每次替换都要求唯一命中，语法或签名改动可能需要重新审定。
2. [证书与链接](../bootstrap/cli/toolchain/replay/evidence.xeno)把同一份函数正文加上导出声明，分别生成三个对象。`xeno.o` 来自复验项目。Xeno 链接器使用这四份内存快照生成保留符号的可执行映像。[函数复核](bootstrap-linked-function.md)逐个检查实际定义、节、装载映射和指令字节。
3. [原生后端](../bootstrap/backends/x86_64/session/calls.xeno)只在复验时记录发射的直接调用及带包名的函数区间。使用片段标记区分指令和字面量。普通编译没有这个记录步骤。[ELF 读取](../bootstrap/linker/elf64/calls.xeno)据 `main` 定位调用方代码，核对三个导入各自唯一的 `R_X86_64_PLT32` 重定位。[平台检查](../bootstrap/linker/linux_x86_64/calls.xeno)在输入和最终映像中核对 `E8`、有符号位移、两种参数数量的适配器和三参数转发指令。驱动再用函数区间逐个匹配上表中的调用方。适配器或转发器改用等效的新编码也需要重新核对。
4. 用同一份受证对象及手证生成三份可独立重放的 `*Spec.lean`。每份经[受限 Lean 入口](../bootstrap/cli/toolchain/linux_tools.xeno)检查，工作目录为 `/`，清除 `LEAN_PATH` 和 `LEAN_SRC_PATH`，把警告当错误，每份限时 30 秒。要求进程成功、标准错误为空、[定理报告](../bootstrap/verification/certificate/library.xeno)逐条匹配且无多余输出，只接受 `propext`、`Classical.choice`、`Quot.sound` 三个基础公理及其子集。
5. 上述检查全部通过后依次新建三份证明、四份对象，最后才创建 `xeno`。既有目录会被拒绝。失败可能留下项目或部分证据，应以退出状态为准。写入多个文件不具备断电事务保证。

信任前提包括本次检出的源码与手证、用于启动的编译器、私有工作目录、工具路径和 Lean 内核。调用身份检查依赖本次发射时的记录。它核对静态连接关系，不能保证每个分支可达，不能推导调用方给出的值满足定理前提，也不能证明调用后的用途正确。例如把保留符号的基址换成 BSS 末端仍能抵达 Lean 步骤。三处定义合计 2,350 个指令字节，不代表相邻适配器、整个调用方、加载后内存或整个工具链均已有证明。

## 独立对照

以下步骤复用上面的 `d`。另需 Python 3、GNU objdump 和 Rust 种子 `SEED`。独立脚本重新编译，再由种子核对并用反汇编结果检查调用位置。脚本不使用 Xeno 记录的函数区间。它生成附加定理文件供单独重放。

```sh
scripts/bootstrap-verified-core.py "$X" --address --loan --seed "${SEED:?}" -o "$d/other"
for f in xeno xeno.o region.o address.o loan.o RegionSpec.lean AddressSpec.lean LoanSpec.lean; do
    cmp "$d/one/$f" "$d/other/$f"
done
diff -r "$d/one/default" "$d/other/default"
diff -r "$d/one/project" "$d/other/project"
for f in Region Address Loan; do
    "$lean" -DwarningAsError=true "$d/other/${f}Spec.lean"
done
```

在 `417d5f5` 上，两代命令和上述独立组装的 15 个普通项目文件、17 个复验项目文件、四份对象、三份定理文件和最终程序逐字节相同。`0x191c6c`、`0x191ca9`、`0x191c20` 三个调用分别到达 `0x191ce0`、`0x192070`、`0x1922b0`。用复验后的工具重新生成普通三代，最终程序和起始普通工具一致。

| 编译器 | 文件字节 | SHA-256 |
| --- | ---: | --- |
| 普通 | 1,650,688 | `52a57af7988201da23d657a42a7654ee466aaf37bca7e6c971a3c44916ec9be2` |
| 三个受证函数 | 1,651,280 | `b44190078ba5c5dc2e1747dc8b64b59cc3ea8e4bdd7159a809bb8239a014b167` |

[回归测试](../tests/selfhost/toolchain/replay_core.rs)检查已有目录、空报告、附加定理漏报、直接重链、调用方对象重编，以及去掉保留符号调用再在另一函数补一次的反例。[单独的链接器输入](../tests/selfhost/toolchain/call_sites.xeno)覆盖正负位移和数据中的 `E8`，七种错误都应被拒绝。

```sh
RUST_TEST_THREADS=1 LEAN_NUM_THREADS=1 cargo test --offline --locked --test selfhost -- replay_core::
```

本次 `improve-codebase-architecture` 复查将声明与编译信息留在原生后端，ELF 结构与平台指令分别核对。只有驱动知道需要复验哪些包和函数。独立复查曾发现只数调用总次数会放过调用位置被替换的情况，现要求每个指定函数恰有一次对应调用。复验工具与独立脚本的空依赖表已统一，证据比较包括清单。
