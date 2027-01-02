# 在自举链接器中复验 BSS 基址换算

[范围检查](bootstrap-verified-core.md)验证输入文件内的相对区间。这里另外验证真实链接器的 [`link_address`](../bootstrap/linker/elf64/address.xeno)。它在生成可执行程序时用于[填写重定位](../bootstrap/linker/elf64/relocations.xeno)，保留符号时还用于[填写符号表](../bootstrap/linker/elf64/retained.xeno)。两处生产调用共用同一份定义。

普通工具仍编译私有 Xeno 函数，不需要 Lean 或外部 C。复验工具用两个受证 AMD64 对象提供范围检查和地址换算。**机器码定理仅覆盖复验工具里这两个函数的指令。** 本项推进 [V09、V10、V13 和 V15](requirements.md)，仍需验证完整调用约定、链接与加载过程。

## 合法输入和失败

[布局](../bootstrap/linker/elf64/layout.xeno)时，BSS 存放运行时清零的数据。它的起点要等文件内容排定后才能确定。链接器暂以负数 `-(offset + 1)` 表示相对 BSS 起点的偏移，偏移 0 编码为 `-1`。重定位和符号表使用最终地址。

[手写证明项](../proof/LinkAddress.lean)给出 `Meets subject`。它证明前提可满足、对任意寄存器输入安全求值，并在前提成立时证明任意候选返回值的后置检查安全，实际返回值满足契约。[附加定理](../proof/LinkAddressSpec.lean)使用证书中的 `object_correct`。其中 `addressResult` 以有符号 64 位输入 `code = rdi`、`base = rsi` 描述模型执行结果，计算条件用数学整数表示。

| 条件 | 执行结论 |
| --- | --- |
| `code ≥ 0` | 原样返回 `code`，不使用 `base` |
| `code < 0`，`base ≥ 0` 且 `base + (-1 - code) < 2^63` | 精确返回 `base + (-1 - code)` |
| `code < 0` 且基址为负或最终和过大 | 陷阱 |

两个返回分支都保留返回地址和调用者栈。解码先算 `-1 - code`，再加基址。原来先算 `base - code`，在 `code = -2^63`、`base = 0` 时中间结果溢出，新表达式返回 `2^63 - 1`。这个极端用例检查函数的算术定义。实际链接器仍限制映像大小。

`bssSymbol` 对应负编码的生产路径。设节在 BSS 中从 `placement` 开始，节长 `length`，符号在节中的偏移和大小为 `value`、`size`，BSS 总长为 `memory`。前提来自以下实现约束。

- [节与符号布局](../bootstrap/linker/elf64/layout.xeno)要求 `placement ≥ 0`、`placement + length ≤ memory`、`value ≥ 0`、`size ≥ 0` 且 `value + size ≤ length`。
- [静态布局](../bootstrap/linker/elf64/program.xeno)和[动态布局](../bootstrap/linker/elf64/dynamic.xeno)从非负长度向上对齐得到基址，检查 `base + memory ≤ 0x7fffffff`。
- 参数寄存器已收到按 `-placement - 1 - value` 编码的 64 位字和上述基址。

在这些前提下，表示节位置的 `-placement - 1` 和减去符号偏移后的值都可表示。函数返回 `base + placement + value`，符号起点不早于基址，终点不越过 `base + memory`。零长度符号可以位于末尾。定理对这些数学前提给出结论。它没有证明读取 ELF、收集所有节或传递寄存器参数的实现。

## 复现

在 Linux x86-64 仓库根目录将 `X` 设为已有[自举工具](bootstrap-toolchain.md)的绝对路径，`TMPDIR` 指向 iSCSI 上的私有临时目录。需要 Python 3、GNU objdump 和 Lean 4.19.0。以下脚本开关仅用于复验。同时省略 `--address` 和 [`--loan`](bootstrap-verified-loan.md) 时只验证范围检查。

```sh
set -eu
work=$(mktemp -d "${TMPDIR:?}/address.XXXXXXXX")
d="$work/evidence"
scripts/bootstrap-verified-core.py "${X:?}" --address -o "$d"
lean -DwarningAsError=true "$d/RegionSpec.lean"
lean -DwarningAsError=true "$d/AddressSpec.lean"
objdump -wr -j .text "$d/xeno.o" | grep -E 'link_region_end|link_address'
"$d/xeno" build examples/offline --locked --offline -o "$work/app"
test "$("$work/app")" = 42
```

[复验脚本](../scripts/bootstrap-verified-core.py)用普通工具构建证书并复核最终映像。在全新输出目录再运行一次，传入 `--seed /绝对路径/xeno` 可让独立 Rust 种子复核相同对象和映像。脚本逐字节比较两次生成的证明，保留 `Plain.lean`、`Seed.lean` 和 `AddressPlain.lean`、`AddressSeed.lean`。脚本仅将附加定理拼到证书后。上面两条独立 Lean 命令才检查这些附加定理。

## 实测与证据边界

在 `9487cf2` 上分别用普通自举工具和种子复核。两个读取器匹配同一映像内的 897 字节范围检查和 569 字节地址换算。两代都重新构建对象和手证，两个受证对象、调用方对象、证明与最终程序分别逐字节相同。`AddressSpec.lean` 中 `object_correct`、`addressResult` 和 `bssSymbol` 的公理清单都只有 `propext`、`Classical.choice` 和 `Quot.sound`。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 普通工具 `plain` | 1,593,344 | `3049e726d8b476e4ff6e069f974b6bd3bfabccb448c0a141fe056dae96a7ee6e` |
| 地址换算对象 `address.o` | 1,168 | `7dc20ad94e90084ddb124723e70c7a6c54973b231a960dd64fabd5b0d17daec8` |
| 两函数复验工具 `xeno` | 1,593,904 | `fc1ac39e695868db3e1d8dfabaecbd3ff375786243bee4ca42ff528dc5e0b718` |

1. **调用位置。** [导入适配器](../bootstrap/backends/x86_64/abi.xeno)由每个外部符号的所有调用方共享。两个内部调用位于 `0x139fdf` 和 `0x141ac0`，均指向 `0x183d74`。适配器中唯一的 `R_X86_64_PLT32` 对应链接后 `0x183daa` 的 `E8`，指向 `0x184170` 的 `link_address`。脚本用 GNU objdump 2.46 对照调用方和最终文件中的位移，用当前适配器前导字节定位其入口。分别改动两个内部位移、外部位移和适配器前导都被拒绝。只改函数体一字节时，调用路径仍匹配，`verify --linked` 拒绝函数体。此处是对指定布局的文件核对，依赖脚本和反汇编工具。
2. **实际执行。** [回归](../tests/bootstrap_verified_core.rs)以 128 位参考算术对照 44 组合法输入，运行解释器及直接链接受证对象的程序。无法表示的和触发 `SIGILL`。另以 GNU as 生成两个 BSS 节，首节长 24，次节按 16 对齐且目标符号在节内偏移 8。程序执行得到间距 40，GNU nm 读取的保留符号表间距也是 40。只把地址换算对象换成丢弃偏移的错误桩后，两项结果均为 0。实测覆盖这两条使用路径，未证明所有调用可达。
3. **独立路径。** 通过 GCC 15.2 和 Clang 21.1.8 优化构建的普通工具分别重建了上表的 `plain`，并生成相同的 BSS 测试程序。种子和自举对地址函数的自动总正确性验证都通过 15 条义务，三份错误函数体触发种子后置条件反例。自动验证使用 Z3 5.5.0，手写证明路径不调用 Z3。

以本次复验工具作为起点，把工具搜索路径限制为 Python、Lean 和 objdump，不传种子，重新运行 `--address`。普通程序、复验程序、三份对象、两个证明和两个附加定理文件都与带种子复核的一轮逐字节相同。另在上述 BSS 测试程序的第二个节末添加零长度符号，执行得到偏移 48，保留符号地址为 `0x1030`。把该符号长度改成 1 后，旧工具、普通工具、复验工具和两种优化工具都报告 `invalid ELF symbol extent`，均未写出程序。

## 普通链接开销

在 Intel Core i5-14490F 的逻辑 CPU 4，使用修改前 `9f3c8cd` 的同一份七包项目及其调用方对象。关闭程序缓存，工具交替执行，预热两轮后计时，逐次核对产物摘要。下表为毫秒中位数，包含启动与 iSCSI 读写，不包含手证检查。

| 工作量 | 每种工具样本 | 修改前 | 普通工具 | 复验工具 |
| --- | ---: | ---: | ---: | ---: |
| 链接同一对象 | 31 | 119.03 | 115.59 | 117.97 |
| 同上并保留符号 | 31 | 102.32 | 107.07 | 107.76 |
| 重建同一七包项目 | 9 | 1,361.87 | 1,183.50 | 1,191.22 |

保留符号的链接中位数上升约 5%。这组数据存在并行任务干扰，仅旧工具的单次读数就从 77.1 到 177.7 毫秒不等。当前抽样不足以说明普遍的性能变化。

## 复查

```sh
cargo fmt --all -- --check
cargo clippy --offline --locked --test bootstrap_verified_core -- -D warnings
RUST_TEST_THREADS=1 LEAN_NUM_THREADS=1 cargo test --offline --locked \
    --test bootstrap_verified_core --test bootstrap_linker --test bootstrap_linked \
    --test bootstrap_retained --test bootstrap_cc --test packaging
```

上述 85 项测试通过。按 improve-codebase-architecture 复查后，把基址换算与重定位写入分开。普通构建、手写证明和重建项目使用同一份源码。只在临时项目替换定义并显式启用外部导入。复验脚本和测试共用原有范围检查的装配方式。独立复查还对照了布局约束与负编码，并在单独工作目录重放了种子生成的证书。

可信假设沿用[机器码证书](certificates.md)与[链接后函数复验](bootstrap-linked-function.md)。本次没有证明文件解析、对齐、链接器整体、实际加载或物理硬件，也没有给默认构建产物增加机器码证书。

## 合流复验

在 `f0c8237` 上先用普通自举工具和种子逐一复核，再从复验工具本身独立重建，不传种子。两次分别重放两个附加定理文件。两份调用方对象、两份复验工具、各自的受证对象、证明和定理文件逐字节一致。普通工具与七包直接重建的产物也相同。加入清单解析和解释器改动后，地址函数的两个内部调用位置移至 `0x13cfaf`、`0x144a90`，都到 `0x18996b`。适配器在 `0x1899a1` 调用 `0x189d60` 的受证函数。范围检查调用位置为 `0x12e8c6`。地址换算对象摘要与上表完全一致。复验工具的 SHA-256 为 `107a731cece90c0e1e11ad5348583d75f39aad41a74434f2dc59614ece008a2a`。
