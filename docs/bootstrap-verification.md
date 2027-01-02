# 用 Xeno 生成并重放标量证明义务

这一步覆盖 [V09a、V09b、V09d、V10 和 V16](requirements.md)。二代自举编译器能构建独立的 Xeno 验证器。验证器从受检前端读取参数、临时值、契约和源码字节位置，独立生成 QF_BV 查询并逐条比对外部 Z3 的响应。它不执行待验证的函数。机器码精化与手写证明的现有入口见[机器码证书](certificates.md)。

## 复验

在 Linux x86-64 上从仓库根目录运行。需要种子编译器、Python 3、GNU binutils 和 Z3。若已保留二代编译器，可直接打包并编译验证器。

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
```

[进程脚本](../bootstrap/verification/check.sh)把输入只保存一次。它用这份快照先生成 SMT，再运行 Z3，成功退出且错误流为空后用同一快照和响应文件重放。求解器每个查询的预算为 5 秒，整个进程的预算为 30 秒。只有脚本成功才表示本次外部求解及检查均通过。

要检查实际交给 Z3 的内容，可分步运行。

```sh
"$work/verify" < proof/examples/successor.xeno > "$work/goals.smt2"
z3 -t:5000 -T:30 "$work/goals.smt2" > "$work/answers"
"$work/verify" --check "$work/answers" < proof/examples/successor.xeno
```

独立使用 `--check` 只比较响应序列，无法鉴别响应文件的来源或时效。不要从已有文件推断新程序通过了验证。

## 语义和证据

- 输入须有 `main` 或根包的 `pub extern "C"` 导出。所有函数都要检查，包括从未调用的函数。参数与结果支持八种定宽整数、`bool` 和无值返回。支持全部整数运算和转换、布尔运算、短路求值、局部变量、赋值、`old`、前后置、断言、`if`、`else` 和显式返回。
- 一般函数的前置条件逐条安全求值并成为假设，合取必须有解。`main` 还须从无条件入口满足前置。先捕获入口值，再对任意候选返回值检查后置的安全性，最后证明函数体的实际结果满足后置。断言先证明再用于后续推理。逻辑短路只在确实会求值的路径检查右侧，每个提前返回都独立检查后置。分支汇合只保留仍可继续的路径，用 `ite` 合并进入分支前已存在的局部变量。
- [定宽整数](../bootstrap/verification/scalar.xeno)遵循受检临时值的位宽和符号。加减按符号变化或无符号进借位判断溢出，乘法检查双倍位宽的精确积。除余排除零除和有符号最小值遇到负一。移位先检查完整的 64 位计数，再按操作数宽度编码。转换用 65 位比较源值与目标值，区分符号不同但比特相同的整数。
- [加一](../proof/examples/successor.xeno)实测返回 `sat`、`unsat`、`unsat`。第一条表示输入存在，后两条排除溢出与违反后置的输入。去掉上界会在加号处报告溢出反例。另有[交换局部变量](../proof/examples/swap.xeno)的验证。Z3 遇到极小资源预算返回 `unknown` 时，验证器单独报告。显式 `timeout`、缺失、多余或畸形响应都失败。仅返回 `unknown` 时不猜测原因。
- 目前只证明部分正确性。函数级 `decreases` 由前端检查类型，不产生终止证明。循环、递归、C 导入、运行时聚合值、借用和 I/O 会被拒绝。尚未从模型提取反例参数。验证依赖前端、步骤与源码对应关系、SMT 编码、Z3、响应检查和进程脚本，未证明资源可用性、验证器本身和目标机器码。普通构建没有自动启用此验证器。

[独立测试](../tests/bootstrap_verify.rs)可用 `cargo test --locked --test bootstrap_verify` 运行。实测第二、第三代编译器在无命令搜索路径的环境下分别生成逐字节相同的验证器，均通过加一函数。原有自举与分包测试同时通过。

## 架构复查

按 improve-codebase-architecture 复查了两个风险。第一，流式输出可能在后续函数出错前发布部分查询。[前端适配](../bootstrap/verification/program.xeno)按函数记录受检步骤，[证明遍历](../bootstrap/verification/proof.xeno)等所有函数成功后才输出。第二，分离的回复文件可能过期。进程脚本只消费一次源码，[重放](../bootstrap/verification/replay.xeno)与生成共用查询顺序和目标位置。`--verify` 读取独立清单，不打包 C 或 AMD64 发射器，也无需汇编运行时。后续仍须为尚未建模的语法扩充证明规则。

### 标量和分支复验

[缩窄](../proof/examples/checked_octet.xeno)、[大端组合](../proof/examples/be16.xeno)、[字段求和](../proof/examples/field_sum.xeno)、[窗口终点](../proof/examples/window_end.xeno)、[取大](../proof/examples/maximum.xeno)、[绝对值](../proof/examples/magnitude.xeno)和[容量上限](../proof/examples/cap_size.xeno)均通过外部求解。将缩窄的上界从 255 改为 256，或改错任一分支示例的结果，验证都会失败。

架构复查把定宽编码与[路径合并](../bootstrap/verification/flow.xeno)分开。字段求和示例的旧加法检查会让求解器在两个位宽上重复处理整个和式，本机出现过单次查询超时。改为符号或进借位检查后整例通过。[回归测试](../tests/bootstrap_verify.rs)逐项读取发射的加减反例谓词，让 Z3 在原位宽加一位后独立计算精确结果。八种整数分别检查加减，共 16 项等价性查询均返回 `unsat`。

### 调用与标准库

[调用验证](../bootstrap/verification/calls.xeno)按前端的临时值顺序绑定实参，再证明每条调用前置，捕获 `old`，最后为返回值引入独立的新符号并假设后置。没有公开后置时，调用者只能依赖返回类型。调用图先用显式栈排除递归，未选中的分支也参加检查。

[区间限制](../examples/verified/clamp.xeno)、[字节替换](../examples/verified/bitfield.xeno)和[跨标准库调用](../examples/verified/alignment.xeno)分别通过 21、27、68 条查询。四个本地辅助函数示例也已通过，含[定宽调用](../proof/examples/wide_echo.xeno)、[直接返回](../proof/examples/tail_room.xeno)、[调用后继续](../proof/examples/remaining.xeno)和[保留局部](../proof/examples/framed_size.xeno)。这里验证它们的源级契约。

架构复查发现原调用回调只有目标编号，导致所有错误都指向同一条前置。前端现在传入调用表达式的位置，原来的 C 和直接原生发射器仍生成原有调用。把最后一次调用改成 `clamp(42, 100, 0)` 时，测试要求报错位置恰好是这次调用的首字节。
