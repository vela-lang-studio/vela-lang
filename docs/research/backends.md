# 如何同时衡量快速编译与原生执行能力

[议题 #4](https://github.com/vela-lang-studio/vela-lang/issues/4) · 2027-01-01 · 设计研究，尚无 Vela 性能数据。

建议 Vela 把**编辑到诊断、编辑到可执行文件、进程启动到首个正确结果、同进程持续吞吐量**作为四项指标。每次提交同时保留开发和发布配置的结果。如果发布后端用更长的构建时间换来更高吞吐量，就让使用者看到这笔代价。任何模式编错、回退到别的执行器或跳过该有的检查，都不能算一次有效加速。

## Blood 的证据边界

同名项目有两个，不能交叉引用。以下主样本是 [anomalyco/blood v0.0.30](https://github.com/anomalyco/blood/releases/tag/v0.0.30) 的源码，比较数据另标实际采集版本。本文核过源码和原始记录，没有重跑上游大型基准。

| 证据 | 可以据此判断的范围 |
| --- | --- |
| [控制流图降到 BIR](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/cfg/lower_bir.blood#L1-L20)、[测试求值器](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/eval/test_runner.blood#L1-L12)、[LLVM 指令分派](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/llvm/llvm_body.blood#L81-L96) | 已有共享中间表示 BIR，测试解释器和 LLVM 生成器都以它为输入。求值器显式区分失败与能力缺口。 |
| [开发后端指令分类](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/emit/dev/routes.blood#L1-L20)、[测试路由](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/drive/test_run/exec/core.blood#L536-L600)、[Darwin ARM64 JIT](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/dev_arm64/jit.blood#L1-L25) | 已有直接生成原生码和测试进程映射机器码的实现，默认策略与强制选择可有不同的回退行为。这里看不到面向任意应用的热点分析或自动分层优化保证。 |
| [LLVM 批处理](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/emit/libllvm.blood#L1-L10)、[目标表](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/docs/targets.md#L9-L20)、[Windows 冷自举](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/.github/workflows/windows.yml#L1338-L1367) | 可在进程内将 LLVM IR 编成目标文件。原生和 Wasm 有不同的链接、测试条件，`wasm32-wasip1` 条目标明未链接系统调用。Windows 的这条作业在 B1、B2 已相同时可跳过 B3，否则比较 B2、B3。 |
| [缓存不变量](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/docs/invariants.md#L23-L26) | 文档把统一缓存键和按 IR 字节加工具链身份索引目标文件标为目标。不能假设每条编译路径都已落实。 |
| [jkindrix/blood 的自举说明](https://github.com/jkindrix/blood/blob/3ceccbd2d0a57d43bf6d45a197fdc90d553eddf2/README.md#L26-L44)、[ADR-015](https://github.com/jkindrix/blood/blob/3ceccbd2d0a57d43bf6d45a197fdc90d553eddf2/docs/planning/DECISIONS.md#L366-L390)、[实施计划](https://github.com/jkindrix/blood/blob/3ceccbd2d0a57d43bf6d45a197fdc90d553eddf2/docs/planning/IMPLEMENTATION_ROADMAP.md#L60-L65)、[路线图](https://github.com/jkindrix/blood/blob/3ceccbd2d0a57d43bf6d45a197fdc90d553eddf2/docs/planning/ROADMAP.md#L975-L981) | 另一项目报告了 LLVM 18 原生自举。可选 JIT 属后续阶段且列为延后，Wasm 列在路线图。仅据这些文字无法确认它们已经交付。 |

### 公开测量显示检查与构建可能给出相反结论

[Blood 的原始记录](https://github.com/anomalyco/blood-benchmarks/blob/3834e197aa3d716287d1f4e27a5f9e0a0bc3dbf5/results/v0.0.17/compile-scale.json)里，`scale=large` 使用 50 个包组成线性依赖链、94,706 个函数，约 104 万行。运行环境为共享 Linux x86-64 虚拟机，8 个 vCPU，Blood 0.0.17 对 Cargo / rustc 1.100.1。下表取 `results` 中各模式的 `median_ms`，括号为次数。

| 工作流 | Blood 毫秒 | Cargo 毫秒 |
| --- | ---: | ---: |
| 末端包函数体编辑后检查 `body_edit_leaf_check` | 77.841（3） | 541.185（3） |
| 同类编辑后生成开发版程序 `body_edit_leaf_build_dev` | 9,480.451（2） | 742.873（3） |
| 冷构建发布版 `cold_build_release` | 62,462.213（2） | 41,804.727（2） |

上游把这些数字列为[暂定结果](https://github.com/anomalyco/blood-benchmarks/blob/3834e197aa3d716287d1f4e27a5f9e0a0bc3dbf5/README.md#L77-L100)。函数主要使用单态 `u64`，检查以批量命令为对照，开发构建的调试信息配置也有差异。样本不足以推断普遍优劣。主仓库的[约 0.2 秒](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/README.md#L25)指一次编译器函数单行修改后的检查。另一个 [Wasm 体积实验](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/bench/wasm/README.md#L131-L144)测的是 Blood 0.0.18 与 Rust 1.100.1 的六项负载合并模块，启用 SIMD 且无宿主导入，gzip 后小 25% 至 27%。两项都没有测原生程序的持续吞吐量。

原生执行可查同一批的[谱范数原始记录](https://github.com/anomalyco/blood-benchmarks/blob/3834e197aa3d716287d1f4e27a5f9e0a0bc3dbf5/results/v0.0.17/clbg-spectral-norm.json)。输入规模 2,500，3 次预热后按 ABBA 顺序采样，各 10 次，标准输出一致。`results[].stats.median_s` 换成毫秒后，`blood-release` 为 429.17，`blood-thin` 为 394.51，`c-o3` 为 329.41。[汇总表](https://github.com/anomalyco/blood-benchmarks/blob/3834e197aa3d716287d1f4e27a5f9e0a0bc3dbf5/README.md#L149-L150)列出的 394.5 毫秒对应 `blood-thin`。这些是特定命令的耗时，不能替代进程内稳态测量，也不足以给语言整体排名。

## 给 Vela 的分层建议

先用一条前端路径完成语法分析、名称解析和类型检查、控制流构造、借用与所有权检查，再把检查通过的函数交给执行器。每个基本块保留带类型的操作、唯一终结指令和源码位置，明确求值顺序、移动与释放、边界、整数运算和陷阱。所有函数都要显式写 `return 值;` 或 `return;`，拒绝尾表达式作为返回值。把 `if`、`while` 按语句降为分支和回边。借鉴 [rustc 的 MIR](https://rustc-dev-guide.rust-lang.org/mir/index.html) 和 [Blood 的 BIR](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/README.md#L5-L14)，不必一开始就实现多套优化 IR。

| 路径 | 建议的第一步 | 必须独立验收的代价或限制 |
| --- | --- | --- |
| 解释执行 | 直接遍历已检查的基本块，保留逐步跟踪，作为跨后端差分测试的一方。 | 测读入到首次结果和解释循环开销。与编译器共用前端会共享错误，需要手算样例及独立参考实现。[V8 对解释调度开销的分析](https://v8.dev/blog/sparkplug) |
| 原生 AOT | 先发布一个主机目标，生成机器码目标文件并链接。可从同一份 C 输出经系统编译器的低优化和高优化两条配置起步，也可直接生成 LLVM IR。 | 记录外部编译器、运行库和链接用时。对产物检查架构、导入和可执行性，移走编译器后再运行。若走 C 路径，报告必须写明对 C 工具链的依赖。[LLVM 目标代码](https://llvm.org/docs/CodeGenerator.html) |
| JIT | 将已检查的函数在运行期间编成机器码，单独记录首次编译和进入代码的证据。[Cranelift](https://cranelift.dev/) 可供 JIT 和 AOT 共用，[LLVM ORC](https://llvm.org/docs/ORCv2.html#lljit-and-lllazyjit) 支持即时或按需编译。 | 明确报告请求与实际执行的后端，关闭回退和历史产物复用。若通过 Wasm 引擎 JIT，标为宿主 JIT。只启动已有原生程序不能验收 JIT。 |
| Wasm | 先生成无宿主导入的 `wasm32` 纯计算模块，校验模块、检查导出签名、实例化并调用。再按需定义 WASI 或其他导入。 | 分开记录生成、下载体积、引擎编译、实例化、首次调用及后续调用。[Wasm 规范](https://webassembly.github.io/spec/core/intro/overview.html)区分校验、实例化和调用，[Wasmtime](https://docs.wasmtime.dev/examples-pre-compiling-wasm.html)也可提前编译，须单列。 |

**原生双向 C ABI 单独验收。** 每个目标单独编译 C 和 Vela 两侧，再分别链接运行两个程序。一边由 C 的 `main` 调用 Vela 导出函数，另一边由 Vela 的入口调用 C 库。先用固定宽度的有符号与无符号整数、负值、零、边界、超过寄存器数量的参数和无返回值函数。若声明支持指针、结构体或回调，再测 `sizeof`、对齐、字段偏移、按值返回和回调约定。核对头文件和符号可见性，禁用跨语言内联，保留两边目标文件及退出状态。内部调用约定、Wasm 导出和外部 C ABI 分别验收。参照 [LLVM 调用约定](https://llvm.org/docs/LangRef.html#calling-conventions)、[x86-64 psABI](https://gitlab.com/x86-psABIs/x86-64-ABI)、[AAPCS64](https://github.com/ARM-software/abi-aa/blob/main/aapcs64/aapcs64.rst) 和 [Wasm C ABI](https://github.com/WebAssembly/tool-conventions/blob/main/BasicCABI.md)。

**先明确错误语义。** 若 Vela 规定有符号除零或最小值除以负一必须报错，就在生成除法指令前显式分支。直接生成 [LLVM `sdiv`](https://llvm.org/docs/LangRef.html#sdiv-instruction) 会遇到未定义行为。还要测试短路表达式跳过错误分支、循环内提前返回、切片越界和移动后再使用。编译期错误核对错误类别与位置，运行期比较值、标准输出、退出状态、错误类别和可见副作用。缺少能力时记为未覆盖，禁止静默改用参考执行器。

## 可复验的测量协议

以下是 Vela 的实验方案。先冻结源码、输入、期望结果和完整命令，记录提交、依赖锁、编译器及链接器版本、主机与目标三元组、CPU 特性、内存、并发数、优化、调试信息、LTO、PGO、运行时检查和标准库预编译状态。依赖预先下载，网络与依赖解析另计。比较 C 或 Rust 时采用相同算法、工作量、整数语义、线程数和目标能力。若检查范围或库不同，把它列为应用级对照。

| 问题 | 操作和计时边界 |
| --- | --- |
| 冷检查和冷构建各需多久 | 每轮使用独立的空构建目录、语义缓存、目标文件缓存，关闭常驻编译服务。依次独立测检查、开发构建、发布构建和 Wasm 构建，每次从启动命令到进程退出，构建包含链接。未清空系统页缓存时标为工具链冷启动。 |
| 重建是否只做必要的工作 | 先建基线，然后分别做无修改、末端私有函数体修改、中间包公开签名及调用点同步改动、未修复调用点的错误改动。每次从同一基线开始，编辑用唯一常量。核对全新构建的结果和诊断，记录重新检查的函数、重新生成的目标文件及缓存命中数。 |
| 编辑后最耗时的是哪一阶段 | 单列解析、类型与所有权检查、生成 IR、代码生成、外部工具及链接。并行阶段可能重叠，总时间从墙钟独立测量。按规模跑单文件、链式依赖、多个包共用一个库和真实编译器源码。记录文件数、函数数、源码字节和包图。 |
| 原生执行是否快 | 分别测纯计算、分支密集的分词、集合及分配、编译器编译自身。每项让各执行器使用同一批输入。先从进程启动计至读到首个完整结果，另记退出时间，再在一个进程内多次调用同一入口。运行时输入变化，核对完整结果，记录每秒处理字节或操作数、峰值内存、产物字节数。 |
| JIT 何时值得 | 既测端到端一次性运行，也按调用次数记录同一进程累计时间，包含生成机器码、加载和首次调用。与解释器的曲线比较，报告首次持续领先的区间。未趋稳则只给时间序列，保留预热样本。[虚拟机预热实验](https://arxiv.org/abs/1602.00602) |

建议先做同版本对照以估计环境波动，再按固定种子随机选择 ABBA 或 BAAB 顺序分组测基线与候选。保存每次原始耗时、状态码、实际后端、输入与输出摘要、资源统计及失败原因。报告中位数和样本量，样本充足时附 p95。每组先算基线用时除以候选用时的比值，再按独立运行组重采样，给出比值中位数的 95% 置信区间。若区间跨过 1、同版本对照也显示类似差异，或正确性未通过，就不声称加速。同一进程内的重复调用不能充当独立启动样本。参考 [Kalibera 与 Jones 的实验分层](https://kar.kent.ac.uk/33611/45/p63-kaliber.pdf)、[rustc-perf](https://rustc-dev-guide.rust-lang.org/tests/perf.html) 和 [Blood 的配对测量规则](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/bench/README.md#L220-L270)。

先以全量编译建立基线。若编辑样本表明前端重复检查主导延迟，可按 [rustc 查询依赖图](https://rustc-dev-guide.rust-lang.org/query.html)逐步复用结果。缓存键须覆盖源内容、依赖接口、内联或泛型所需函数体、目标、编译器版本、检查规则和配置。每类编辑都与干净重建交叉核对。若瓶颈在链接或外部代码生成，先测模块拆分或轻量开发后端的收益。

## 自举固定点

参照 [Rust 的自举分代](https://rustc-dev-guide.rust-lang.org/building/bootstrapping/what-bootstrapping-does.html)、[GCC 的第二、三代比较](https://gcc.gnu.org/install/build.html) 和[可复现构建定义](https://reproducible-builds.org/docs/definition/)，建议 Vela 在每个实际支持的主机目标上使用以下条件。

1. 固定编译器源码 S、依赖锁、受信任的种子 B0、运行库和外部工具链。冻结时间戳、路径映射、随机种子和构建标识策略。为每代分配空输出和独立缓存，保存输入清单、命令行、进程记录、耗时、产物格式与摘要。
2. 真实执行 `B1 = B0(S)`、`B2 = B1(S)`、`B3 = B2(S)`。生成 B1 后，移除对 B0 的访问。检查实际编译的是完整 Vela 编译器源，记录仍依赖的汇编器、C 编译器、链接器与运行时。任何包装程序转调种子、复制自身、仅重现生成的 C 文本或 IR，都不足以验收原生自举。
3. 在未修改的 S 上，逐字节比较 B2 与 B3 的最终可执行文件，并核对声明纳入范围的库和资源。让两代分别跑正例、反例、跨后端和双向 ABI 套件。若只能比较去除调试信息后的产物，保留原始差异并把结果标为部分重现。
4. 另建对照，在 S 中修改一条必经的诊断文字，以 B2 编出 `B3_changed`。执行已知错误输入并核对文字真的改变，再复原源码重建并复查。这个试验能发现旧缓存和部分复制行为，不能证明编译器完全正确。独立机器复现需另做。

下列 Bash 只检查三个文件的关系，放在产物目录执行。生成过程、诊断变化与测试证据仍须单独提供。已用两个相同编译结果和一个改变返回码的本地 C 程序验证，且检验了空文件、共享文件、字节差异和对照未变化等失败路径。

```bash
set -eu
for f in B2 B3 B3_changed; do
  [[ -f "$f" && ! -L "$f" && -s "$f" && -x "$f" ]]
done
[[ ! B2 -ef B3 ]]
cmp B2 B3
if cmp -s B3 B3_changed; then exit 1; else [[ $? -eq 1 ]]; fi
```

## 现在就能运行的计时示例

把下段存为 `measure.py`，在 Linux 上执行 `python3 measure.py > samples.jsonl`。需要 Python 3、能生成 wasm32 对象的 Clang、原生 C 工具链、`wasm-ld` 和 Node.js，命令均在 PATH 中。示例使用 [Clang 的分阶段选项](https://clang.llvm.org/docs/CommandGuide/clang.html) 和 [Wasm 链接器](https://lld.llvm.org/WebAssembly.html)，无需 Vela。每组输入都用等差数列独立校验余数之和。

本次在 Linux x86-64、Python 3.14.4、Clang 21.1.8、LLD 23.1.1（Wasm）、Node.js 24.20.0 下验证。预期共 32 行，含 8 次检查及 24 次构建和启动，任何命令失败、超时、空文件或结果不符都应终止。仅接受进程正常完成的整份记录。将 `i % 97` 改成 `i % 98` 可验证错误检测。

`check_ns` 只含前端调用，`build_ns` 含链接，`run_ns` 从新进程启动计到退出。Wasm 一列含 Node 启动、加载和引擎工作，原生一列含 C 入口，两者不能直接表示纯计算速度。小样本只验证流程，不包含 Vela、增量构建、JIT 稳态或自举实测。

```python
import json, shutil, subprocess, tempfile, time
from pathlib import Path

source = r"""
unsigned sum(unsigned n) {
    unsigned s = 0;
    for (unsigned i = 0; i < n; ++i) s += i % 97;
    return s;
}
#ifndef __wasm__
#include <stdio.h>
#include <stdlib.h>
int main(int argc, char **argv) {
    if (argc != 2) return 1;
    printf("%u\n", sum(atoi(argv[1])));
    return 0;
}
#endif
"""
runner = """
const mod = new WebAssembly.Module(require("fs").readFileSync("app.wasm"));
console.log(new WebAssembly.Instance(mod).exports.sum(Number(process.argv[1])));
"""
def timed(args, root):
    t = time.perf_counter_ns()
    p = subprocess.run(args, cwd=root, stdout=subprocess.PIPE, check=True, timeout=30)
    return time.perf_counter_ns() - t, p.stdout

for block in range(4):
    n = 1_000_003 + block
    q, r = divmod(n, 97)
    expected = q * (96 * 97 // 2) + r * (r - 1) // 2
    for mode in ["check", "dev", "release", "wasm", "wasm", "release", "dev", "check"]:
        with tempfile.TemporaryDirectory() as root:
            Path(root, "sum.c").write_text(source)
            if mode == "check":
                check, _ = timed(["clang", "-fsyntax-only", "sum.c"], root)
                print(json.dumps(dict(mode=mode, n=n, check_ns=check)))
                continue
            wasm = mode == "wasm"
            name = "app.wasm" if wasm else "app"
            opts = ["-O0" if mode == "dev" else "-O3"]
            if wasm:
                opts += ["--target=wasm32-unknown-unknown", "-nostdlib",
                         "-fuse-ld=" + shutil.which("wasm-ld"), "-Wl,--no-entry,--export=sum"]
            build, _ = timed(["clang", *opts, "sum.c", "-o", name], root)
            size = Path(root, name).stat().st_size
            if size == 0:
                raise ValueError(f"empty artifact {name}")
            run = ["node", "-e", runner] if wasm else ["./app"]
            elapsed, out = timed([*run, str(n)], root)
            if out != f"{expected}\n".encode():
                raise ValueError(f"result mismatch {mode} {n} {out!r}")
            print(json.dumps(dict(mode=mode, n=n, build_ns=build, run_ns=elapsed,
                                  bytes=size, result=out.decode().strip())))
```
