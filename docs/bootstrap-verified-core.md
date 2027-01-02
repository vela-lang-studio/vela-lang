# 在自举链接器中使用受证的范围检查

对应[核心诉求](requirements.md) V02、V09、V10、V13 至 V18。七包工具链的链接器在读取目标文件、归档、节和装载段时，通过 [`link_region`](../bootstrap/linker/bytes.xeno) 检查输入范围。[链接后函数复验](bootstrap-linked-function.md)也依赖这个操作。其相对终点由同一个 [`link_region_end`](../bootstrap/linker/region.xeno) 计算。

普通构建继续将它作为私有 Xeno 函数编译。下述复验构建用受证 AMD64 对象提供该函数，让重建出的编译器实际调用它。**默认复验范围是这一个函数的指令**。普通构建的机器码和链接器的其他部分仍需独立验证。

使用脚本的 `--address` 选项还可以[同时复验 BSS 基址换算](bootstrap-verified-address.md)。用 `--loan` 可[复验借用判定](bootstrap-verified-loan.md)，两个选项可组合。下文描述默认模式。

如需同时验证三个函数和调用方，可以直接使用 [`bootstrap --replay-core`](bootstrap-replay-core.md)，下文的 Python 脚本保留为独立对照。

## 复现

在 Linux x86-64 仓库根目录，使用已构建的[自举驱动](bootstrap-driver.md)或[统一工具链](bootstrap-toolchain.md)。以下命令假定 `X` 指向其可执行文件，还需要 Python 3、GNU objdump 和 Lean 4.19.0。脚本使用新目录保存中间输入、两个编译器对象、完整证明和最终程序。失败时可能保留部分文件，应检查退出状态。

```sh
set -eu
work=$(mktemp -d)
d="$work/evidence"
scripts/bootstrap-verified-core.py "$X" -o "$d"
lean -DwarningAsError=true "$d/RegionSpec.lean"
"$d/xeno" build examples/offline --locked --offline -o "$work/answer"
test "$("$work/answer")" = 42
```

带上已有的 Rust 种子会增加一次独立复核。它只参与检查，不参与此重建路径。

```sh
scripts/bootstrap-verified-core.py "$X" --seed "${CARGO_TARGET_DIR:-target}/release/xeno" -o "$work/checked"
cmp "$work/checked/Plain.lean" "$work/checked/Seed.lean"
```

[复验脚本](../scripts/bootstrap-verified-core.py)先在 `default` 组装普通项目，以 `--locked --offline` 重建无外部函数导入的 `plain`。自举进程的工具搜索路径为空，Lean 由绝对路径显式传入。脚本不调用外部 C 编译器、宿主链接器、Cargo 或 Z3。默认的 `bootstrap` 和 `build` 命令没有新增选项或证明依赖。

## 数学结论

对任意三个有符号 64 位参数 `limit`、`offset`、`size`，在无界整数上定义合法条件为

```text
offset ≥ 0  且  size ≥ 0  且  offset + size ≤ limit
```

合法时返回 `offset + size`，否则返回 `-1`。空区间可以位于末尾。函数没有前置条件。实现先比较偏移量，只有在 `0 ≤ offset ≤ limit` 时才计算剩余长度。只有在大小非负且不超过剩余长度时才相加。后置条件分别限制成功和拒绝，检查任意候选返回值时也不会溢出。

- [手写证明项](../proof/LinkRegion.lean)给出 `Meets subject`。原有 [AMD64 模型](certificates.md)把它与实测对象字节的解码、翻译定理组合为 `Xeno.object_correct`，覆盖寄存器输入、返回值、返回地址和调用者栈。脚本要求两代工具分别验证手证，首次工具还须经过普通工具的 `verify --object --linked` 复核。
- [附加定理](../proof/LinkRegionSpec.lean)从 `object_correct` 推出 `Xeno.regionResult`，直接用数学整数描述从三个参数寄存器到返回值的关系。脚本仅将它附在 `Region.lean` 后生成 `RegionSpec.lean`。上面的独立 Lean 命令检查两条结论。[回归测试](../tests/bootstrap_verified_core.rs)另用种子生成相应证明并重放附加定理，检查公理清单，只允许 `propext`、`Classical.choice` 和 `Quot.sound`。

## 源码、链接与运行证据

1. 读取单个函数文件，仅增加 `pub extern "C"` 前缀得到 `region.xeno`。在新组装的 `project/src/main.xeno` 中要求原始文件的全部字节只出现一次，将该定义替换成同样参数和返回类型的导入声明。仓库源码和普通项目保持原样。只有这个临时调用方构建显式指定 `--allow-ffi`。
2. `plain` 分别生成受证对象 `region.o` 和七包调用方 `xeno.o`。自举链接器用 [`--keep-symbols`](bootstrap-retained.md) 生成 `xeno`。普通工具和可选种子分别核对同一对象的契约、实际指令、最终映像的符号和装载映射。两者报告的指令长度、完整文件摘要和证明内容都须与本次产物相符。
3. 脚本另用 GNU objdump 读取调用方 `.text` 的 `R_X86_64_PLT32` 重定位与两个文件的 `main` 地址。当前编译器只有一个可执行输入节，以 `main` 的地址差计算节的放置位置。脚本检查原始和链接后指令均为 `E8`，将链接后四字节有符号位移加到下一条指令地址，要求结果恰好等于 `link_region_end` 的定义地址。该检查针对当前的 Linux x86-64 静态程序布局。
4. 用复验后的 `xeno` 再次组装项目，重新生成和检查手证，再编译调用方并链接。两代的 `region.o`、`xeno.o`、`Region.lean` 和 `xeno` 均须逐字节相同。
5. 回归测试以 128 位参考算术对照 512 组边界输入，分别运行普通函数和真实调用受证对象的 Xeno 客户端。用始终拒绝的同接口实现替换受证对象后，同一编译器调用方对一组有效输入执行链接会以状态 1 报告 `invalid link input range`，没有创建输出。测试还检查三种错误函数体均使自动契约检查给出反例。此处自动验证另依赖 Z3。

## 复验及架构复查

```sh
cargo fmt --check
cargo clippy --offline --locked --test bootstrap_verified_core -- -D warnings
RUST_TEST_THREADS=1 LEAN_NUM_THREADS=1 cargo test --offline --locked \
    --test bootstrap_verified_core --test bootstrap_linker --test bootstrap_linked \
    --test bootstrap_retained --test bootstrap_cc --test packaging
```

在 `44de5fc` 上使用 Linux x86-64、Lean 4.19.0、Python 3.14.4 和 GNU objdump 2.46。上述 81 项测试通过。普通工具和种子均报告 897 个匹配指令字节。调用方的重定位偏移为 `0x193604`，最终文件中的调用地址为 `0x193823`，目标为 `0x193850`。单独改动一位调用位移，独立的调用位置核对即拒绝。两条 Lean 结论分别通过独立重放。

| 产物 | 文件字节 | SHA-256 |
| --- | ---: | --- |
| 普通工具 `plain` | 1,654,784 | `2f8b69b5c358d22e114ae25d33f9d7c6b3886d48bf86534cb2df57dd5989c76f` |
| 受证对象 `region.o` | 1,496 | `0e5486db2bbe65cf36831b9725ca4a5a970e037395f6e762b5e23d1dc1382361` |
| 含受证函数的工具 `xeno` | 1,655,304 | `2bf3a349e87d8f605ef8d7cfbfbe9ddb52d2ac67298061568db6e726b21f3379` |

另以只含 Python、Lean 和 objdump 的工具搜索路径运行脚本，不传入种子。两个对象、完整映像、`Region.lean` 和 `RegionSpec.lean` 与带种子复核时逐字节相同。普通项目由已有原生、GCC 和 Clang 三种工具链分别直接构建，结果与 `plain` 一致，旧链接器也可由新对象重现该程序。

在同一台 Intel Core i5-14490F 上，以固定的旧版七包项目和其对象，对照旧版、普通新版、含受证函数的新版。每种工作量预热一次，随后交错执行，关闭程序缓存，每次校验输出。下表为毫秒中位数，包含进程启动与文件读写。三种工具的对应产物逐字节相同。

| 工作量 | 每种工具样本 | 旧版 | 普通新版 | 含受证函数 |
| --- | ---: | ---: | ---: | ---: |
| 链接同一七包对象 | 21 | 44.48 | 43.36 | 43.91 |
| 构建 `examples/offline` | 73 | 2.79 | 2.74 | 2.64 |
| 重建同一七包项目 | 7 | 566.81 | 538.84 | 575.24 |

最后一项含受证函数的版本较旧版慢约 1.5%。本次抽样有其他并行任务，未统计 Lean 证明耗时，结果不能概括所有项目。

本轮 `improve-codebase-architecture` 复查将相对范围算术与原有诊断、结构体和基址计算分开。普通实现和受证实现共用一份函数体和契约。复验构建只在临时项目替换定义，默认打包器、外部调用限制、Lean 模型和公理检查均未修改。复查时将第二代重建从复用受证对象改为重新生成并重放手证，另将反汇编工具的输出语言固定为 C。

可信假设沿用[机器码证书](certificates.md)和[链接后函数复验](bootstrap-linked-function.md)。运行脚本需要可信的源码、工具路径、输入快照和私有工作目录。独立的调用位置核对依赖 objdump 和脚本，运行测试只覆盖执行过的路径。数学定理不包含链接器构造基址和总长度、将相对位置转换为绝对位置、外部调用适配器、ELF 读取器、整个编译器、加载后的内存或物理硬件。两代产物一致仍可能保留共同错误。

### 接入连续构建后的复验

在 `cac0f54` 上从已有工具启动，先用种子复核，再以含受证函数的工具启动第二次独立复验。两轮重建的 `Region.lean`、`RegionSpec.lean`、普通工具与复验工具分别相同。两次附加定理重放都只报告三个标准公理。`0x197f89` 的直接调用到达 `0x197fc0`，函数长度 897 字节。普通程序 1,675,264 字节，复验程序 1,675,784 字节，SHA-256 分别为 `3fa8cd5614044b4be594156a6520e99c5828a534d66d15352d7306d6c812e4c8` 和 `18e60999dc0b0e1a5a15c61c4cea581b143872bcbf97879f8684b9170cf2f4ec`。普通程序的[构建会话](bootstrap-session.md)第二轮复用了 2,390 个函数，最终字节与从旧工具升级、从种子启动和两条 C 重建结果相同。
