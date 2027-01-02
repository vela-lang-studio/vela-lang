# 用自举验证器重放机器码手写证明

对应 [V09b、V09c、V09d、V10、V16、V17、V18](requirements.md)。独立的 `--certificate` 目标接受单文件源码、Linux AMD64 System V 的 ELF64 可重定位文件和手写 Lean 证明。它用 Xeno 检查对象布局并生成可独立审阅的 Lean 文件。外部 Lean 4.19.0 按[同一套机器模型](certificates.md)复核，证明目标包含对象中的指令字节。此路径不使用 Z3。

## 从仓库根目录复验

下例需要已有二代编译器，构建方法见[自举验证器](bootstrap-verification.md)。示例中用种子生成独立的对照文件。复核给定对象时只需要已构建的证书工具、手写证明、源码、Lean 和脚本所用的宿主命令。

```sh
set -eu
scripts/bootstrap-native-source.py --certificate > "$work/certificate.xeno"
PATH=/nonexistent "$work/stage2" < "$work/certificate.xeno" > "$work/certificate"
chmod +x "$work/certificate"
for src in proof/examples/*.xeno; do
    name=$(basename "$src" .xeno)
    hand="proof/examples/$name.lean"
    obj="$work/$name.o"
    xeno build "$src" --emit certified-obj -o "$obj" \
        --proof "$hand" --emit-lean "$work/$name.seed.lean"
    PATH=/nonexistent "$work/certificate" "$obj" "$hand" < "$src" > "$work/$name.lean"
    cmp "$work/$name.seed.lean" "$work/$name.lean"
    bootstrap/verification/certificate/check.sh "$work/certificate" "$obj" "$hand" < "$src"
done
```

单独运行 `certificate OBJECT PROOF` 只会生成证明材料。要得出验证结论，必须运行[重放脚本](../bootstrap/verification/certificate/check.sh)。它把输入源码固定为一份快照，在新目录内对生成的原文件执行 `lean -DwarningAsError=true`，超时、非零退出和错误流有内容都失败。脚本与种子都给 Lean 限时 30 秒，限制输出文件大小，再由 Xeno 按顺序检查每份定理的公理报告。允许无公理或使用 `propext`、`Classical.choice`、`Quot.sound`。仅运行 `certificate --check REPORT` 只报告比对的定理数量，不能验证报告的来源或对象。

## 证明范围

- [共享步骤](../bootstrap/verification/program.xeno)来自同一受检前端，记录每个表达式的类型、临时值、契约、局部槽和控制流。[反射](../bootstrap/verification/certificate/reflect.xeno)把操作数解析到先前的定义。只在全部步骤符合所选模型后才输出证明材料。手写项以原始字符串传入模型的 `inputProof`，分隔符长于证明中可能闭合引号的井号串。
- [ELF 检查](../bootstrap/backends/certified_amd64/elf.xeno)从固定尾部读取候选代码长度，检查范围，再取出偏移 64 开始的指令。用同一段指令、源码 SHA-256 和导出符号重新构造规范对象，逐字节比对头、节表、符号、字符串、摘要、对齐填充及完整长度。Lean 的 `translation subject text (by rfl)` 还须证明取出的实际指令正是模型规定的编码。源码摘要本身不证明这一点。
- [加一](../proof/examples/successor.xeno)和[批量取余](../proof/examples/batch_remainder.xeno)的重放文件分别与种子逐字节一致，均通过外部 Lean。批量取余的[手写证明](../proof/examples/batch_remainder.lean)处理了自动 SMT 不能在本次预算内解决的余数不变式。它还核对 `countCorrect`、`countBound`、`returnWithCount`、`countStable` 四条循环计数定理。一次并行回归在 30 秒时超时。仅为诊断将该次回归预算临时提高到 90 秒后约 31 秒通过，恢复 30 秒原限时后串行复验约 29.5 秒通过。
- 目前支持单个 C 导出和可选的一个本地辅助函数。每个函数接受至多六个整数形参，返回整数。支持[八种整数位宽与符号组合](../bootstrap/verification/certificate/expressions.xeno)、受检转换、布尔表达式、短路、局部声明、赋值、断言、提前返回和[分支汇合](../bootstrap/verification/certificate/block.xeno)。模型的参数与结果低位按签名正规化，局部值保持绑定时的类型。
- [循环](../bootstrap/verification/certificate/loop.xeno)仅支持先声明整数局部，再执行一个带不变式和度量的循环，随后返回。循环内允许整数赋值和条件更新。[调用](../bootstrap/verification/certificate/calls.xeno)只支持一次直接调用本地辅助函数。调用前可声明、改写和断言，结果可直接返回，也能绑定后继续。此时模型还给出调用全过程的栈字数上界。调用与循环不能组合。
- 每个函数体至多 256 个动作，包含循环不变式和分支内动作。函数级度量、`old`、按位取反、C 导入、递归、多包输入和未建模的控制流显式拒绝。
- 可信基包括受检前端、步骤与源码映射、反射、模型与实际硬件及调用约定的一致性、宿主文件与进程、打包及构建工具、Lean 和公理检查。这里只检查给定的可重定位对象，链接后的代码、通用后端、资源可用性以及验证器自身仍需额外证据。

## 架构复查与回归

按 improve-codebase-architecture 复查，独立解析源码会让两条验证路径各自解释短路、调用和循环。现共用记录步骤的前端适配，SMT 生成与 Lean 反射各有独立清单和遍历。另一个风险是只比对源摘要或检查进程状态。当前对象布局、指令对应关系和定理依赖分别由规范对象重建、Lean 翻译定理和[Xeno 公理清单](../bootstrap/verification/certificate/axioms.xeno)检查。

`cargo test --locked --test bootstrap_verify` 从二代自举编译器构建工具。[证书回归](../tests/bootstrap_verify/certificate.rs)对照完整的手写证明文件，修改源码空白、对象头、长度、节表、符号、指令、证明和公理报告，均须拒绝。另已实测二、三代编译器分别生成逐字节相同的证书工具。


### 扩展至十六个示例

将上面的复验循环用于仓库现有的十六组源码和手写证明，每个自举生成的 Lean 文件都与独立种子生成的文件逐字节相同。对给定对象执行十六次外部 Lean 重放，原有 30 秒单次限时下全部通过。三组循环各核对五条定理，其余十三组各核对一条定理，合计 28 份公理报告。对照对象生成曾在高并发时出现超时，降低并发后按原预算重新生成并复验。

再次复查发现，识别调用位置、分支汇合和局部槽的规则若嵌入 Lean 文本拼接，后续机器码编码就需要重新解释控制流。现用[表达式索引](../bootstrap/verification/certificate/index.xeno)在使用点固定操作数的定义位置，[程序结构](../bootstrap/verification/certificate/shape.xeno)记录循环头、调用、前置动作与后续语句。目标 ELF 细节集中于[专用 AMD64 后端](../bootstrap/backends/certified_amd64/)，宿主超时、文件和进程由入口与脚本负责。清单直接选择指定目标，当前仅覆盖 Linux AMD64 System V，不根据运行打包器的主机推断其他平台。
