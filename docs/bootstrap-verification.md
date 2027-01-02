# 用 Xeno 生成并重放源程序证明义务

这一步覆盖 [V09a、V09b、V09d、V10 和 V16](requirements.md)。二代自举编译器能构建独立的 Xeno 验证器。验证器从受检前端读取参数、临时值、契约和源码字节位置，对标量生成 QF_BV 查询，涉及序列或结构体时生成 QF_AUFBV 查询并逐条比对外部 Z3 的响应。它不执行待验证的函数。需要将手写证明与对象字节关联时，另见[自举机器码证书](bootstrap-certificates.md)和[机器码模型](certificates.md)。

## 复验

在 Linux x86-64 上从仓库根目录运行。需要种子编译器、Python 3、GNU binutils 和 Z3。若已保留带命令行的二代编译器，可[直接打包并编译验证器](bootstrap-pack.md)，无需 Python 和 GNU binutils。

```sh
set -eu
work=$(mktemp -d)
scripts/bootstrap-native-source.py > "$work/compiler.xeno"
xeno build "$work/compiler.xeno" -o "$work/stage1"
PATH=/nonexistent "$work/stage1" < "$work/compiler.xeno" > "$work/stage2"
chmod +x "$work/stage2"
scripts/bootstrap-native-source.py --verify > "$work/verify.xeno"
PATH=/nonexistent "$work/stage2" < "$work/verify.xeno" > "$work/verify"
chmod +x "$work/verify"
bootstrap/verification/check.sh "$work/verify" < proof/examples/successor.xeno
bootstrap/verification/check.sh "$work/verify" --total < examples/verified/termination.xeno
bootstrap/verification/check.sh "$work/verify" --total < examples/verified/drain.xeno
```

[进程脚本](../bootstrap/verification/check.sh)把输入只保存一次。它用这份快照先生成 SMT 并统计查询数，拒绝空查询集，再运行 Z3。成功退出且错误流为空后用同一快照和响应文件重放，核对响应数量和验证模式。求解器每个查询的预算为 5 秒，整个进程的预算为 30 秒。只有脚本成功才表示本次外部求解及检查均通过。

要检查实际交给 Z3 的内容，可分步运行。

```sh
"$work/verify" < proof/examples/successor.xeno > "$work/goals.smt2"
z3 -t:5000 -T:30 "$work/goals.smt2" > "$work/answers"
"$work/verify" --check "$work/answers" < proof/examples/successor.xeno
```

要同时验证终止性，可在生成与检查命令上都加 `--total`，检查时写成 `--total --check FILE`。独立使用 `--check` 只比较响应序列，无法鉴别响应文件的来源或时效。不要从已有文件推断新程序通过了验证。

## 从另一个 Xeno 包调用

[验证清单](../bootstrap/verification/sources)与共享前端、标准库源码和 `utf8_model()` 一起组成验证包。包内可使用两个[缓冲入口](../bootstrap/verification/buffer.xeno)，再由调用者所需的公开函数包装。独立命令另选[参数读取](../bootstrap/verification/options.xeno)和[流入口](../bootstrap/verification/stream.xeno)。

```xeno
pub fn generate(input: Vec<i64>, total: bool) -> Vec<i64> {
    return solver_query(input, total);
}
pub fn replay(input: Vec<i64>, total: bool, responses: &Vec<u8>) -> Vec<i64> {
    return solver_check(input, total, responses);
}
```

两次传入同一份源码的副本，`total` 也须一致。前者返回原始 SMT-LIB 字节，后者核对未加工的求解器响应并返回带换行的摘要。每个 `i64` 元素表示一个字节。失败沿用自举前端的诊断与退出行为。宿主仍须独立执行求解、设置超时并核对退出状态与错误流。查询文本现在完整保存在内存中，内存需求随查询长度增长。

输入可用[多包流](bootstrap-modules.md)。`#!xeno-library-v1` 由前端检查库入口，允许无 C 导出的纯 Xeno 库，禁止 `main`。没有函数体供验证的库会失败。`#!xeno-project-v1` 仍要求应用根包提供 `main`。未建模的内建操作和 C 导入即使出现在未使用的依赖中也会被拒绝。

架构复查发现逐项发射曾反复读取宿主命令参数，难以在一个进程中采用两种模式。现在完全由调用参数传入模式，重放与生成共用证明遍历，每次调用独立初始化符号编号和响应游标。[两包测试](../tests/bootstrap_verify/buffer.rs)让一个包公开验证函数，另一个包在带无关命令参数的同一进程中先检查真实响应，再生成部分与总正确性查询，逐字节对照独立命令的结果。迁移时另对照旧验证器的 76 组输入，其中 64 份有效 SMT 文本与 12 组拒绝结果相同，8 组真实响应的摘要相同。


### 复询失败的义务

执行脚本会保留第一次求解的响应。验证失败时，用同一份输入的 `--inspect FILE` 请求复询。它在全部响应通过时返回与 `--check FILE` 相同的摘要。首次意外的 `sat` 或 `unknown` 则返回以 `(` 开头的 SMT 脚本。两种返回值必须区分，只有摘要表示检查通过。原有的 `--check` 仍直接拒绝反例和未知。

```sh
sed '/requires x </d' proof/examples/successor.xeno > "$work/overflow.xeno"
"$work/verify" < "$work/overflow.xeno" > "$work/overflow.smt2"
z3 -t:5000 -T:30 "$work/overflow.smt2" > "$work/replies"
"$work/verify" --inspect "$work/replies" < "$work/overflow.xeno" > "$work/prefix.smt2"
z3 -t:5000 -T:30 "$work/prefix.smt2" > "$work/model"
if "$work/verify" --diagnose "$work/replies" "$work/model" < "$work/overflow.xeno"; then exit 1; fi
```

最后一条命令按预期失败，给出加号的位置和 `successor(x=9223372036854775807)`。复询仍限制为每条 5 秒、进程 30 秒，重放到失败查询时保留断言，逐个请求参数值。只有两次输出的前缀逐字节相同，才会解码参数或把明确的超时原因报告为超时。请求的项名、位宽、真假值、数值和输出终止符都会核对。参数是违反该证明义务的候选值，循环归纳状态和调用结果可能无法从具体执行到达。

[包入口](../bootstrap/verification/library.xeno)提供 `inspect(input, total, responses)` 和 `diagnose(input, total, responses, replay)`。后者负责报告错误并始终失败。架构复查将脚本生成和前缀重放复用同一遍历，避免从注释反推目标或由脚本解释求解器的模型。[回归](../tests/bootstrap_verify/witness.rs)验证 64 位有符号下界、无符号上界、负的小整数、布尔值、截断、前缀不一致和未知原因。诊断只读模型，不能把任何失败更改为成功。

## 语义和证据

- 单文件输入须有 `main` 或 `pub extern "C"` 导出。多包应用须有根包的 `main`，库可直接验证纯 Xeno 函数。所有函数都要检查，包括从未调用的函数。参数与结果支持八种定宽整数、`bool`、`str`、整数向量和无值返回。支持按值定长整数数组、结构体和嵌套字段，参数还可以借用向量或切片。支持全部整数运算和转换、布尔运算、短路求值、局部变量、赋值、`old`、前后置、断言、`if`、`else` 和显式返回。
- 一般函数的前置条件逐条安全求值并成为假设，合取必须有解。`main` 还须从无条件入口满足前置。先捕获入口值，再对任意候选返回值检查后置的安全性，最后证明函数体的实际结果满足后置。断言先证明再用于后续推理。逻辑短路只在确实会求值的路径检查右侧，每个提前返回都独立检查后置。分支汇合只保留仍可继续的路径，用 `ite` 合并进入分支前已存在的局部变量。
- [定宽整数](../bootstrap/verification/scalar.xeno)遵循受检临时值的位宽和符号。加减按符号变化或无符号进借位判断溢出，乘法检查双倍位宽的精确积。除余排除零除和有符号最小值遇到负一。移位先检查完整的 64 位计数，再按操作数宽度编码。转换用 65 位比较源值与目标值，区分符号不同但比特相同的整数。
- [加一](../proof/examples/successor.xeno)实测返回 `sat`、`unsat`、`unsat`。第一条表示输入存在，后两条排除溢出与违反后置的输入。去掉上界会在加号处报告溢出反例。另有[交换局部变量](../proof/examples/swap.xeno)的验证。Z3 遇到极小资源预算返回 `unknown` 时，验证器单独报告。显式 `timeout`、缺失、多余或畸形响应都失败。仅返回 `unknown` 时不猜测原因。
- 默认验证部分正确性，允许没有度量的循环、拒绝递归，仅对 `decreases` 做前端检查。`--total` 增加终止义务，允许直接递归和互递归。C 导入、文件、进程操作和 I/O 会被拒绝。复询可提取标量、[嵌套结构体和定长整数数组](bootstrap-counterexamples.md)的候选反例参数。文本、切片与向量显示[入口长度及至多前四项](bootstrap-counterexamples.md#动态序列的入口值)，首个下标越界义务另报访问处的下标和长度。验证依赖前端、步骤与源码对应关系、SMT 编码、Z3、响应检查和进程脚本，未证明资源可用性、验证器本身和目标机器码。普通构建没有自动启用此验证器。

[独立测试](../tests/bootstrap_verify.rs)可用 `cargo test --locked --test bootstrap_verify` 运行。实测第二、第三代编译器在无命令搜索路径的环境下分别生成逐字节相同的验证器，均通过加一函数。原有自举与分包测试同时通过。

## 架构复查

按 improve-codebase-architecture 复查了两个风险。第一，流式输出可能在后续函数出错前发布部分查询。[前端适配](../bootstrap/verification/program.xeno)按函数记录受检步骤，[证明遍历](../bootstrap/verification/proof.xeno)等所有函数成功后才输出。第二，分离的回复文件可能过期。进程脚本只消费一次源码，[重放](../bootstrap/verification/replay.xeno)与生成共用查询顺序和目标位置。`--verify` 读取独立清单，不打包 C 或 AMD64 发射器，也无需汇编运行时。后续仍须为尚未建模的语法扩充证明规则。

### 标量和分支复验

[缩窄](../proof/examples/checked_octet.xeno)、[大端组合](../proof/examples/be16.xeno)、[字段求和](../proof/examples/field_sum.xeno)、[窗口终点](../proof/examples/window_end.xeno)、[取大](../proof/examples/maximum.xeno)、[绝对值](../proof/examples/magnitude.xeno)和[容量上限](../proof/examples/cap_size.xeno)均通过外部求解。将缩窄的上界从 255 改为 256，或改错任一分支示例的结果，验证都会失败。

架构复查把定宽编码与[路径合并](../bootstrap/verification/flow.xeno)分开。字段求和示例的旧加法检查会让求解器在两个位宽上重复处理整个和式，本机出现过单次查询超时。改为符号或进借位检查后整例通过。[回归测试](../tests/bootstrap_verify.rs)逐项读取发射的加减反例谓词，让 Z3 在原位宽加一位后独立计算精确结果。八种整数分别检查加减，共 16 项等价性查询均返回 `unsat`。

### 调用与标准库

[调用验证](../bootstrap/verification/calls.xeno)按前端的临时值顺序绑定实参，再证明每条调用前置，捕获 `old`，最后为返回值引入独立的新符号并假设后置。没有公开后置时，调用者只能依赖返回类型。调用图按所有函数体构建，未选中的分支也参加递归分组。

[区间限制](../examples/verified/clamp.xeno)、[字节替换](../examples/verified/bitfield.xeno)和[跨标准库调用](../examples/verified/alignment.xeno)分别通过 21、27、68 条查询。四个本地辅助函数示例也已通过，含[定宽调用](../proof/examples/wide_echo.xeno)、[直接返回](../proof/examples/tail_room.xeno)、[调用后继续](../proof/examples/remaining.xeno)和[保留局部](../proof/examples/framed_size.xeno)。这里验证它们的源级契约。

架构复查发现原调用回调只有目标编号，导致所有错误都指向同一条前置。前端现在传入调用表达式的位置，原来的 C 和直接原生发射器仍生成原有调用。把最后一次调用改成 `clamp(42, 100, 0)` 时，测试要求报错位置恰好是这次调用的首字节。

### 循环与递归

[循环](../bootstrap/verification/loops.xeno)先在入口证明不变式，再把循环体可能改写的外部局部变量换成任意同类型值，保留其余绑定。在满足不变式的任意循环头检查条件，进入循环体的路径在每条能回到循环头的边上都须重新证明不变式。条件不成立的路径进入后续语句，提前返回的路径检查函数后置。`--total` 还要求每个循环给出 `decreases`。在入口和每次回到循环头时检查度量可求值且非负，回到循环头时必须比本轮开始时严格小。最后一次条件测试也受非负约束。

[递归](../bootstrap/verification/calls.xeno)以显式栈实现 Tarjan 算法。总正确性要求同一强连通分量内有调用关系的每个函数提供度量。函数入口先证明度量可求值且非负。在同分量调用处，用本次实参计算目标度量，证明它严格小于调用者入口度量，之后才使用目标函数的后置。调用者所在路径包含短路求值条件。

[终止示例](../examples/verified/termination.xeno)的 28 条义务全部通过。在 `889302a` 以 `--total` 重放十六个手写机器码证书示例的源程序，其中十五个通过。[批量取余](../proof/examples/batch_remainder.xeno)的余数不变式在本机上述预算下收到 `unknown`，验证器报错且不给出结论。这次源级重放没有使用手写证明。引入[有符号余数等价式](remainder-proof.md)后，十六份原始程序的 175 条义务均通过。未匹配的余数继续采用原编码。

架构复查发现两个容易遗漏的边界。仅检查深度优先遍历发现的回边会漏掉同一分量内的其他调用，当前先完整分组再检查每条内边。度量如果沿用普通表达式发射，会让未执行的证明条件影响程序运行。前端现在始终检查度量的语法和类型，只有请求总正确性的证明层记录表达式，直接原生与 C 后端仍擦除度量。自举和分包回归覆盖运行时擦除与跨代固定点，另有[自举验证测试](../tests/bootstrap_verify.rs)覆盖停滞的内外层循环、遗漏度量和互递归参数顺序。

### 序列、结构体与写入范围

[序列验证专题](bootstrap-sequences.md)给出 16 份源程序、24 个标准库字节序函数的实际查询数和重放命令，另含反例、130 项区间穷举、架构复查和限制。向量与文本使用独立的逻辑模型，机器码证书仍限于受证子集。
