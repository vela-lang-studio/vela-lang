# Xeno

Xeno 是一门系统级编程语言，采用显式返回、强类型和函数契约。目标包括无需显式生命周期标记的内存安全、Rattle 式端到端验证、快速原生构建、C ABI 双向互操作和自举。

```rust
fn double(x: i64) -> i64
    requires x >= 0 && x <= 100;
    ensures result == x + x;
{
    return x * 2;
}

fn main() -> i64 {
    return double(21);
}
```

原有项目可按[迁移说明](docs/xeno.md)改名并复用锁文件。

## Roadmap

**2027-01-02 · 0.1.0 开发中 · Linux x86-64**。七包编译器已能脱离 Rust 连续重建自身。当前重点是补齐项目兼容性、扩大机器码证明覆盖面和缩短优化构建时间。

| 里程碑 | 进度 | 主线已通过的验收 |
| --- | --- | --- |
| 系统语言内核与标准库 | 已可用 | [显式 `return` 和分号](docs/language.md)、定宽整数、结构体、数组、切片、向量及[核心库](docs/standard-library.md)，可[分开写入标准错误](docs/error-stream.md)。[三份标准库](docs/bootstrap-parity.md#已修复的入口问题)可直接验证 |
| 内存安全 | 推进中 | [所有权与借用](docs/standard-library.md#向量与调用借用)无需生命周期标记，能拒绝移动后使用和借用冲突。[局部规则的五条定理](docs/bootstrap-borrow-safety.md)已重放，[借用冲突判定](docs/bootstrap-verified-loan.md)已验证到机器码。[编号与槽链表模型](docs/bootstrap-loan-chain.md)能核对嵌套调用的首个冲突，[六处调用](docs/bootstrap-loan-adapter.md)的传参与返回已重放。整体安全性仍待验证 |
| 原生构建与 C ABI | 已可用 | [双向调用](docs/bootstrap-cabi.md)、独立编译与[链接](docs/bootstrap-linker.md)、静态库、共享库和[无宿主对象](docs/bootstrap-cc.md#无宿主目标文件) |
| 解释执行、JIT 与 Wasm | 已可用 | [非 JIT 解释器](docs/bootstrap-interpreter.md)、[V8 JIT](docs/bootstrap-jit.md) 和 [Wasm 输出](docs/bootstrap-wasm.md)已通过跨实现对照。已优化[指令分派](docs/interpreter-dispatch.md)和[文件复制](docs/interpreter-bytes.md)。三引擎均可测试含 C 导出的库，宿主接口覆盖范围不同 |
| 构建与依赖管理 | 已可用 | [项目清单和依赖锁](docs/bootstrap-project.md)、[转义与多行值](docs/bootstrap-strings.md)、离线解析、升级、[历史锁恢复](docs/bootstrap-lock-recovery.md)、[项目测试](docs/bootstrap-project-tests.md)、[应用缓存](docs/bootstrap-cache.md)、[会话内按包复用](docs/bootstrap-session.md)和[源文件定位](docs/bootstrap-diagnostics.md)，覆盖 [C 和受证对象](docs/bootstrap-c-diagnostics.md) |
| 完整自举 | 推进中 | [一条命令重建三代](docs/bootstrap-rebuild.md)，七包源码、锁、目标文件和程序逐字节一致，已通过[搬迁后的四包验收](docs/bootstrap-readiness.md)和[解释运行编译器](docs/bootstrap-compact-vm.md)。仍有[种子命令差异](docs/bootstrap-parity.md) |
| Rattle 式形式化验证 | 推进中 | [契约与终止性](docs/verification.md)、[手写 Lean 证明](docs/certificates.md)、[含越界下标的候选反例](docs/bootstrap-counterexamples.md#越界时的下标和长度)和[链接后函数复验](docs/bootstrap-linked-function.md)已接通。[Lean 重放](docs/lean-replay-cost.md)保持 30 秒时限。16 个示例共核对 6,235 字节。用 [`bootstrap --replay-core`](docs/bootstrap-replay-core.md) 另核对[范围检查](docs/bootstrap-verified-core.md)、[基址换算](docs/bootstrap-verified-address.md)和[借用判定](docs/bootstrap-verified-loan.md)共 2,350 字节，另按[栈和返回规则](proof/PrivateABI.lean)核对 466 字节的借用调用片段。整库与全工具链仍待证明 |
| 编译速度与原生性能 | 推进中 | [四档单文件开发构建](docs/bootstrap-native-loads.md#编译成本)速度为同轮 rustc 的 8.15 至 17.42 倍。[优化构建](docs/bootstrap-bounded-arithmetic.md)在 2,048 函数样本的三组中位数之比为 4.50 至 5.06，逐轮配对中位数均低于五倍。64 函数仍慢于 rustc，[短循环](docs/bootstrap-native-loads.md#短函数与标准库)有回退 |
| 编译器分包与扩展 | 已分包 | [前端、各后端与验证器](docs/compiler-packages.md)分目录维护。为交叉编译预留目标与 ABI 接口，本阶段不提供跨平台编译 |

**近期进展与下一步**

- [x] [借用调用](docs/bootstrap-loan-adapter.md)的三参数传递、两层转发和结果入栈已在六个实际调用点证明。
- [x] [自举复验命令](docs/bootstrap-replay-core.md)已纳入槽链表和六处借用调用的证明。两代输出与独立提取结果一致。
- [x] [C、优化构建、无宿主与机器码证书](docs/bootstrap-c-diagnostics.md)的共享前端错误能按原始快照定位，自动证书反例沿用同一份源码。
- [ ] 证明链接器的区间检查和基址换算从调用到返回的栈与寄存器行为。
- [ ] 减少词法重复扫描，核对 Unicode、文件尾和错误位置。
- [ ] 补齐依赖锁格式号的等价写法，核对显式编辑和锁定构建对旧包顺序的处理。

[核心诉求与验收标准](docs/requirements.md) · [自举缺口](docs/bootstrap-readiness.md) · [架构复查记录](docs/architecture-reviews.md)

## 从源码运行

使用稳定版 Rust 工具链构建种子编译器。Linux x86-64 的直接后端需要 GNU binutils。静态验证需要 Z3，机器码证明和完整测试还需要 Lean 4.19.0，优化原生构建需要 GCC 或 Clang，JIT 和 Wasm 测试使用 Node.js 24.20.0。首次由种子打包时需要 Python 3，后续 Xeno 可独立[汇编运行时](docs/runtime-assembler.md)并重新打包。Linux 上的内存上限测试使用 util-linux 的 `prlimit`。在仓库根目录执行以下命令。

```sh
cargo build --release --locked
target/release/xeno check examples/count.xeno
target/release/xeno run examples/count.xeno
target/release/xeno run examples/verified/alignment.xeno
target/release/xeno verify examples/verified/clamp.xeno
target/release/xeno verify examples/verified/termination.xeno --total
target/release/xeno verify examples/verified/returned.xeno --total
target/release/xeno verify examples/verified/byte_order.xeno --total
target/release/xeno verify examples/verified/packet.xeno --total
target/release/xeno run examples/offline --jit --locked
target/release/xeno build examples/offline --locked --verified
examples/offline/.xeno/answer
target/release/xeno build examples/count.xeno --release
.xeno/count
target/release/xeno build examples/bytes.xeno --emit wasm
printf abc | node scripts/wasm.cjs .xeno/bytes.wasm
cargo test --locked
```

`check` 检查语法、类型和返回路径。`run` 在解释器中执行示例并输出 `42`。运行时的契约检查只覆盖当前输入。`verify` 以所有满足前置条件的输入为对象，检查标量、结构体、数组、[切片读写](examples/verified/packed_frame.xeno)、向量访问和 UTF-8 字节操作，支持循环归纳和反例。默认检查带类型 IR 上的部分正确性。使用 [`--total`](docs/termination.md) 还会证明循环和递归终止。

## 分开编译和链接

Linux x86-64 的开发构建在内存中链接机器码。以下命令保留可重定位的对象，并将同一实现分别制成[静态库](docs/static-libraries.md)和[共享库](docs/linking.md)。

```sh
d=$(mktemp -d)
target/release/xeno build examples/ffi/math.xeno --emit header -o "$d/math.h"
target/release/xeno build examples/ffi/math.xeno --emit obj -o "$d/math.o"
target/release/xeno link --emit static -o "$d/libmath.a" "$d/math.o"
target/release/xeno link --emit shared -o "$d/libmath.so" "$d/math.o"
target/release/xeno build examples/ffi/use_host.xeno --emit obj --allow-ffi -o "$d/app.o"
target/release/xeno link --emit exe -o "$d/app" "$d/app.o" examples/ffi/host.c
"$d/app"
```

直接用 `build --emit static` 或 `build --emit shared` 也可以从源码得到库。`--allow-ffi` 表示接受外部实现的信任边界。

## 复核原生目标文件

```sh
python3 scripts/check-certificates.py target/release/xeno
```

脚本检查[递增](proof/examples/successor.lean)、[两数取大](proof/examples/maximum.lean)、[局部变量交换](proof/examples/swap.lean)、[分支汇合取绝对值](proof/examples/magnitude.lean)、[循环计算精确余数](proof/examples/batch_remainder.lean)、[循环累计进度](proof/examples/advance_by.lean)、[按请求分配额度](proof/examples/quota_grant.lean)、[计算剩余容量](proof/examples/tail_room.lean)、[获批后扣除额度](proof/examples/remaining.lean)、[计算带头尾的帧大小](proof/examples/framed_size.lean)、[限制无符号容量](proof/examples/cap_size.lean)、[计算区间末端](proof/examples/window_end.lean)、[网络字节序](proof/examples/be16.lean)、[受检窄化](proof/examples/checked_octet.lean)、[字段相加](proof/examples/field_sum.lean)和[窄返回值再扩展](proof/examples/wide_echo.lean)十六份手写证明，独立重放 Lean 定理，将 C 调用者与全部目标文件链接，逐个比较证明、目标文件和可执行文件中的指令字节。[定宽整数证明](docs/certificate-widths.md)覆盖八种整数签名。[机器码证书](docs/certificates.md)目前限于 Linux x86-64 上的专用后端，支持独立入口、[一次本地调用](docs/certificate-calls.md)、[调用前的局部计算](docs/certificate-prefix.md)及[返回后的计算](docs/certificate-resume.md)。普通构建与一般 C 代码不在这项证明内。

`verify SOURCE --object OBJ --linked IMAGE` 可[复验链接后的函数](docs/bootstrap-linked-function.md)，并报告匹配字节数和整个程序或共享库的 SHA-256。单独重放 Lean 证明覆盖对象。实际装载、外部调用和程序的其余代码仍需独立保证。

## 复现自举

[多包工具链](docs/bootstrap-toolchain.md)用 Xeno 的项目、依赖管理和链接器重建自身。下面的命令会比对连续三代项目和程序，保留通过复验的可执行文件。`-o` 需要新文件名。

```sh
d=$(mktemp -d)
scripts/bootstrap-toolchain.sh -o "$d/xeno"
"$d/xeno" run examples/offline --locked
"$d/xeno" run examples/offline --locked --jit
"$d/xeno" verify examples/verified/packed_frame.xeno --total
```

已有自举工具后，在源码根目录执行 [`bootstrap --rebuild`](docs/bootstrap-rebuild.md) 即可重建。该命令的 `-o` 接受新目录。每代都生成独立的对象并显式链接，对照通过后才创建顶层 `xeno`。

```sh
"$d/xeno" bootstrap --rebuild -o "$d/rebuilt"
"$d/rebuilt/xeno" run examples/offline --locked
```

若需[重放编译器中的三个受证函数](docs/bootstrap-replay-core.md)，使用统一工具和 Lean 4.19.0。命令会核对实际链接的定义和指定调用位置。它与上面的普通三代重建可以分别运行。

```sh
"$d/xeno" bootstrap --replay-core --lean "$(command -v lean)" -o "$d/checked"
"$d/checked/xeno" run examples/offline --locked
```

该工具链的 [`test` 命令](docs/bootstrap-project-tests.md)能对同一份项目快照做验证、解释执行、JIT 或原生测试。

使用 [`build --emit c`](docs/bootstrap-c-library.md) 可生成带 Xeno 运行时的 C11 源码。`scripts/bootstrap-toolchain-c.sh "$d/xeno"` 可从 C 重建完整工具链并对照原生结果。

已有自举工具还可[优化构建](docs/bootstrap-cc.md#优化应用)编译器自身。以下命令先后用两代工具编译完整项目，核对直接 ELF、C 源码及优化程序。`CC` 可选择 GCC 或 Clang。保留的程序可以直接用于后续开发。

```sh
CC=clang scripts/bootstrap-release.sh "$d/xeno" -o "$d/xeno-opt"
"$d/xeno-opt" build examples/offline --locked --release -o "$d/answer"
"$d/answer"
```

也可以分别复验最小的原生和 C 编译器。

```sh
export XENO="$PWD/target/release/xeno"
scripts/bootstrap-native.sh
scripts/bootstrap.sh
scripts/bootstrap-native.sh --cross
```

用 Xeno 编写的[编译器前端](bootstrap/frontend)和独立后端在移除种子副本后继续编译自身。[直接原生路径](docs/bootstrap-native.md)从第一代起独立生成 Linux x86-64 ELF。两条路径都支持[八种整数和受检转换](docs/bootstrap-widths.md)、[按值结构体与布局查询](docs/bootstrap-records.md)、[定长整数数组](docs/bootstrap-arrays.md)、[调用借用切片](docs/bootstrap-slices.md)、[序列契约](docs/bootstrap-observations.md)、[入口值](docs/bootstrap-old.md)、[写入范围声明](docs/bootstrap-ranges.md)、[数值、对齐与字节序标准库](docs/bootstrap-stdlib.md)、[整数向量](docs/bootstrap-vectors.md)和[多包应用流](docs/bootstrap-modules.md)。初始打包使用 Python 3，直接路径另需 GNU binutils。另有[宿主 C 路径](docs/bootstrap.md)。脚本检查连续两代产物、独立程序、错误与源码变更，`--cross` 交叉核对两个发射器。

[自举项目驱动](docs/bootstrap-driver.md)可[逐代打包并重建](docs/bootstrap-pack.md)、[初始化项目、增删依赖、更新和核对离线锁](docs/bootstrap-edits.md)、展示依赖树、选择应用或库并生成可执行文件、ELF 对象和 C 头文件。[自举链接器](docs/bootstrap-linker.md)也能独立链接应用、共享库和生成静态归档。[自举验证器](docs/bootstrap-verification.md)可生成标量和[序列契约](docs/bootstrap-sequences.md)、循环与递归终止义务并检查外部 Z3 的响应。[自举机器码证书](docs/bootstrap-certificates.md)可直接生成并独立核对 Linux AMD64 目标文件，支持手证及自动路径。[统一命令](docs/bootstrap-toolchain.md#从源码到可复验的机器码)通过 `build --emit certified-obj` 出证，`verify --object` 直接复核已有目标文件。[Xeno 解释器](docs/bootstrap-interpreter.md)可由二代独立构建。[Xeno Wasm 后端](docs/bootstrap-wasm.md)可在引擎内重建自身。[自举 JIT](docs/bootstrap-jit.md)使用同一份 Wasm 后端并随新工具内嵌运行器。

## 文档

[编译器分包与依赖方向](docs/compiler-packages.md) · [参数与文件](docs/host.md) · [子进程](docs/process.md) · [自举依赖解析](docs/bootstrap-lock.md) · [自举 C ABI](docs/bootstrap-cabi.md) · [自举向量切片](docs/bootstrap-vector-windows.md)

[核心诉求与验收](docs/requirements.md) · [语言参考](docs/language.md) · [定宽整数](docs/integers.md) · [结构体和布局](docs/records.md) · [定长数组](docs/arrays.md) · [整数向量](docs/typed-vectors.md) · [切片](docs/slices.md) · [向量窗口](docs/vector-windows.md) · [项目构建](docs/packages.md) · [项目测试](docs/project-tests.md) · [独立开发库](docs/project-libraries.md) · [添加与移除离线依赖](docs/project-deps.md) · [增量构建](docs/incremental.md) · [直接 ELF](docs/fast.md) · [开发构建的整数与向量](docs/fast-integers.md) · [优化与 C ABI](docs/native.md) · [C 缓冲区](docs/c-buffers.md) · [Wasm 与 JIT](docs/wasm.md) · [标准库](docs/standard-library.md) · [字节序](docs/bytes.md) · [形式化验证](docs/verification.md) · [终止性](docs/termination.md) · [序列契约](docs/heap-proof.md) · [入口值](docs/entry-values.md) · [写入范围](docs/write-ranges.md) · [机器码证书](docs/certificates.md) · [本地调用证明](docs/certificate-calls.md) · [分支证明及栈上界](docs/certificate-joins.md) · [循环与回跳证明](docs/certificate-loops.md) · [多个局部的更新](docs/certificate-state.md) · [循环内分支](docs/certificate-branches.md) · [指令数上界](docs/certificate-steps.md) · [自举](docs/bootstrap.md) · [性能测量](docs/performance.md) · [架构复查](docs/architecture.md) · [决策地图](https://github.com/vela-lang-studio/vela-lang/issues/1) · [术语](GLOSSARY.md) · [测试约定](docs/testing.md)

[无标注安全模型调研](https://github.com/vela-lang-studio/vela-lang/blob/91bff32172eb042f1ba86b4585a3310fcfc9edbb/docs/research/safety.md) · [性能与后端调研](https://github.com/vela-lang-studio/vela-lang/blob/94887591d51cbda42ba20b3f816603102b48990f/docs/research/backends.md) · [形式化验证调研](https://github.com/vela-lang-studio/vela-lang/blob/85cca650b35ed51575eca5a2615babb003c99326/docs/research/proofs.md)
