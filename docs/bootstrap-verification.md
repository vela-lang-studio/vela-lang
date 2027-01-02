# 用 Xeno 生成并重放源程序证明义务

这一步覆盖 [V09a、V09b、V09d、V10 和 V16](requirements.md)。二代自举编译器能构建独立的 Xeno 验证器。验证器从受检前端读取参数、临时值、契约和源码字节位置，对标量生成 QF_BV 查询，涉及序列时生成 QF_AUFBV 查询并逐条比对外部 Z3 的响应。它不执行待验证的函数。需要将手写证明与对象字节关联时，另见[自举机器码证书](bootstrap-certificates.md)和[机器码模型](certificates.md)。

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

## 语义和证据

- 输入须有 `main` 或根包的 `pub extern "C"` 导出。所有函数都要检查，包括从未调用的函数。参数与结果支持八种定宽整数、`bool`、`str`、整数向量和无值返回。参数还可借用向量。支持全部整数运算和转换、布尔运算、短路求值、局部变量、赋值、`old`、前后置、断言、`if`、`else` 和显式返回。
- 一般函数的前置条件逐条安全求值并成为假设，合取必须有解。`main` 还须从无条件入口满足前置。先捕获入口值，再对任意候选返回值检查后置的安全性，最后证明函数体的实际结果满足后置。断言先证明再用于后续推理。逻辑短路只在确实会求值的路径检查右侧，每个提前返回都独立检查后置。分支汇合只保留仍可继续的路径，用 `ite` 合并进入分支前已存在的局部变量。
- [定宽整数](../bootstrap/verification/scalar.xeno)遵循受检临时值的位宽和符号。加减按符号变化或无符号进借位判断溢出，乘法检查双倍位宽的精确积。除余排除零除和有符号最小值遇到负一。移位先检查完整的 64 位计数，再按操作数宽度编码。转换用 65 位比较源值与目标值，区分符号不同但比特相同的整数。
- [加一](../proof/examples/successor.xeno)实测返回 `sat`、`unsat`、`unsat`。第一条表示输入存在，后两条排除溢出与违反后置的输入。去掉上界会在加号处报告溢出反例。另有[交换局部变量](../proof/examples/swap.xeno)的验证。Z3 遇到极小资源预算返回 `unknown` 时，验证器单独报告。显式 `timeout`、缺失、多余或畸形响应都失败。仅返回 `unknown` 时不猜测原因。
- 默认验证部分正确性，允许没有度量的循环、拒绝递归，仅对 `decreases` 做前端检查。`--total` 增加终止义务，允许直接递归和互递归。C 导入、运行时数组、切片、结构体和 I/O 会被拒绝。尚未从模型提取反例参数。验证依赖前端、步骤与源码对应关系、SMT 编码、Z3、响应检查和进程脚本，未证明资源可用性、验证器本身和目标机器码。普通构建没有自动启用此验证器。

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

[终止示例](../examples/verified/termination.xeno)的 28 条义务全部通过。以 `--total` 重放十六个手写机器码证书示例的源程序，其中十五个通过。[批量取余](../proof/examples/batch_remainder.xeno)的余数不变式在本机上述预算下收到 `unknown`，验证器报错且不给出结论。这次源级重放没有使用手写证明。

架构复查发现两个容易遗漏的边界。仅检查深度优先遍历发现的回边会漏掉同一分量内的其他调用，当前先完整分组再检查每条内边。度量如果沿用普通表达式发射，会让未执行的证明条件影响程序运行。前端现在始终检查度量的语法和类型，只有请求总正确性的证明层记录表达式，直接原生与 C 后端仍擦除度量。自举和分包回归覆盖运行时擦除与跨代固定点，另有[自举验证测试](../tests/bootstrap_verify.rs)覆盖停滞的内外层循环、遗漏度量和互递归参数顺序。

### 文本和向量

[序列验证](../bootstrap/verification/sequences.xeno)与种子共享[UTF-8 模型](../src/verification/utf8.smt2)。它对所有合法字符串保留原字节，检查文本访问的负下标和上界。对长度为 1 的任意文本要求首字节等于 255，会在入口得到不一致诊断。只有使用文本的程序才附加这个模型。

[向量](../bootstrap/verification/vectors.xeno)支持八种定宽整数，按元素位宽读取。构造、移动、返回、共享和独占借用都沿用前端的所有权检查。追加要证明长度不溢出，弹出要证明非空，读写要证明下标有效。独占调用先保存 `old` 与度量，再用独立的新向量替代原值，调用者只能使用公开后置。后置表达式还要对任意合法输出按次序检查求值安全。

架构复查定位了两处影响证明的状态更新。短路的右侧可以弹出元素，跳过该表达式的路径必须保留入口状态。循环中的向量可能仅通过条件、内层循环或独占调用写入，归纳入口须同时考虑这些路径。现在独占操作先解析到原绑定，供调用、循环与短路汇合共同使用。修改元素保留长度，追加和弹出可改变长度。机器码证书继续显式拒绝序列，源级验证不覆盖分配器和内存实现。

[回归](../tests/bootstrap_verify/sequences.rs)覆盖嵌套短路、循环后续迭代、八种元素和缺少长度保证的后置。[递归清空](../examples/verified/drain.xeno)、[逐字节读取](../examples/verified/text_bytes.xeno)和[返回向量](../examples/verified/returned.xeno)分别通过 24、27、10 条总正确性查询。删掉清空函数的弹出操作会在递归调用处给出度量未下降的反例。脚本根据 SMT 逻辑核对 `scalar obligations` 或 `sequence obligations` 摘要。

### 受限向量写入

自举验证器检查[写入范围](write-ranges.md)。前端从同一入口处理边界的类型和纯度，[证明层](../bootstrap/verification/ranges.xeno)再检查边界表达式可求值且满足 `0 <= first <= stop <= len`。两端的值在函数入口保存。受限向量只能在可写区间执行 `set`，也不能执行 `push` 或 `pop`。普通生成目标选用[擦除回调](../bootstrap/ir/erase_ranges.xeno)，无需在运行时保存这些值。

调用和循环归纳都保留受限向量的长度以及半开区间之外的元素。区间内取任意值，调用者还可使用已验证的公开后置。向独占参数转交时，证明被调者允许的写入集合是本次获准写入集合的子集。空集合总是满足包含关系。受限向量不能转交给没有范围的独占向量形参。即使显式限制了写入范围，`ensures` 自身的求值安全仍要对任意合法输出检查。

架构复查把[向量长度与一元读函数](../bootstrap/verification/elements.xeno)分开。下标界限只依赖长度，连续改写 40 个元素后查询长度无需穿过全部更新。归纳入口按绑定合并写入效果，每个可能被写入的向量只引入一个新读函数，每次具体写入仍须履行义务。

[独立测试](../tests/bootstrap_verify/ranges.rs)穷举长度为 3 的向量上 10 个合法区间，各试 3 个写入下标和 10 个转交区间。真实 Z3 对 130 种情况的结果都与具体下标集合一致。[报文清空](../examples/verified/write_range.xeno)实测通过 92 条总正确性查询，把清空范围扩大到结束标记会触发断言反例。
