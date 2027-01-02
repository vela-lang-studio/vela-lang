# 用自举验证器重放机器码手写证明

对应 [V09b、V09c、V09d、V10、V16](requirements.md)。独立的 `--certificate` 目标接受单文件源码、Linux AMD64 System V 的 ELF64 可重定位文件和手写 Lean 证明。它用 Xeno 检查对象布局并生成可独立审阅的 Lean 文件。外部 Lean 4.19.0 按[同一套机器模型](certificates.md)复核，证明目标包含对象中的指令字节。此路径不使用 Z3。

## 从仓库根目录复验

下例需要已有二代编译器，构建方法见[自举验证器](bootstrap-verification.md)。示例中用种子生成独立的对照文件。复核给定对象时只需要已构建的证书工具、手写证明、源码、Lean 和脚本所用的宿主命令。

```sh
set -eu
scripts/bootstrap-native-source.py --certificate > "$work/certificate.xeno"
PATH=/nonexistent "$work/stage2" < "$work/certificate.xeno" > "$work/certificate"
chmod +x "$work/certificate"
for name in successor batch_remainder; do
    src="proof/examples/$name.xeno"
    hand="proof/examples/$name.lean"
    obj="$work/$name.o"
    xeno build "$src" --emit certified-obj -o "$obj" \
        --proof "$hand" --emit-lean "$work/$name.seed.lean"
    PATH=/nonexistent "$work/certificate" "$obj" "$hand" < "$src" > "$work/$name.lean"
    cmp "$work/$name.seed.lean" "$work/$name.lean"
    bootstrap/verification/certificate/check.sh "$work/certificate" "$obj" "$hand" < "$src"
done
```

单独运行 `certificate OBJECT PROOF` 只会生成证明材料。要得出验证结论，必须运行[重放脚本](../bootstrap/verification/certificate/check.sh)。它把输入源码固定为一份快照，在新目录内对生成的原文件执行 `lean -DwarningAsError=true`，超时、非零退出和错误流有内容都失败。脚本与种子都给 Lean 限时 30 秒，限制输出文件大小，再由 Xeno 按顺序检查每份定理的公理报告。允许无公理或使用 `propext`、`Classical.choice`、`Quot.sound`。仅运行 `certificate --check REPORT` 不能验证报告的来源或对象。

## 证明范围

- [共享步骤](../bootstrap/verification/program.xeno)来自同一受检前端，记录每个表达式的类型、临时值、契约、局部槽和控制流。[反射](../bootstrap/verification/certificate/reflect.xeno)把操作数解析到先前的定义。只在全部步骤符合所选模型后才输出证明材料。手写项以原始字符串传入模型的 `inputProof`，分隔符长于证明中可能闭合引号的井号串。
- [ELF 检查](../bootstrap/verification/certificate/elf.xeno)从固定尾部读取候选代码长度，检查范围，再取出偏移 64 开始的指令。用同一段指令、源码 SHA-256 和导出符号重新构造规范对象，逐字节比对头、节表、符号、字符串、摘要、对齐填充及完整长度。Lean 的 `translation subject text (by rfl)` 还须证明取出的实际指令正是模型规定的编码。源码摘要本身不证明这一点。
- [加一](../proof/examples/successor.xeno)和[批量取余](../proof/examples/batch_remainder.xeno)的重放文件分别与种子逐字节一致，均通过外部 Lean。批量取余的[手写证明](../proof/examples/batch_remainder.lean)处理了自动 SMT 不能在本次预算内解决的余数不变式。它还核对 `countCorrect`、`countBound`、`returnWithCount`、`countStable` 四条循环计数定理。一次并行回归在 30 秒时超时。仅为诊断将该次回归预算临时提高到 90 秒后约 31 秒通过，恢复 30 秒原限时后串行复验约 29.5 秒通过。
- 当前支持单个 C 导出、至多六个整数形参、直接返回，以及若干整数局部初始化、单层带不变式与度量的循环、局部赋值再返回。表达式限于已实现的有符号 64 位操作。其他形状显式拒绝。函数级度量、`old`、C 导入和多包输入尚不支持。
- 可信基包括受检前端、步骤与源码映射、反射、模型与实际硬件及调用约定的一致性、宿主文件与进程、打包及构建工具、Lean 和公理检查。这里只检查给定的可重定位对象，链接后的代码、通用后端、资源可用性以及验证器自身仍需额外证据。

## 架构复查与回归

按 improve-codebase-architecture 复查，独立解析源码会让两条验证路径各自解释短路、调用和循环。现共用记录步骤的前端适配，SMT 生成与 Lean 反射各有独立清单和遍历。另一个风险是只比对源摘要或检查进程状态。当前对象布局、指令对应关系和定理依赖分别由规范对象重建、Lean 翻译定理和[Xeno 公理清单](../bootstrap/verification/certificate/axioms.xeno)检查。

`cargo test --locked --test bootstrap_verify` 从二代自举编译器构建工具。[证书回归](../tests/bootstrap_verify/certificate.rs)对照完整的手写证明文件，修改源码空白、对象头、长度、节表、符号、指令、证明和公理报告，均须拒绝。另已实测二、三代编译器分别生成逐字节相同的证书工具。
