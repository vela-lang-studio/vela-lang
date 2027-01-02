# 用自举工具生成和复核 AMD64 机器码

对应 [V09b、V09c、V09d、V10、V13、V15、V16、V17、V18](requirements.md)。独立的 `--certificate` 目标接受单文件源码、Linux AMD64 System V 的 ELF64 可重定位文件和手写 Lean 证明。它用 Xeno 生成候选对象，也能复核给定对象的布局与指令，生成可独立审阅的 Lean 文件。外部 Lean 4.19.0 按[同一套机器模型](certificates.md)复核，证明目标包含对象中的指令字节。手写证明路径不使用 Z3。自举版和种子的 `instructionBytes[…]` 都构造普通自然数列表，解码和重放使用相同的指令与定理。见[字节转换和重放成本](lean-replay-cost.md)。自动路径额外执行一次源级 SMT 总正确性验证。

已有[统一工具链](bootstrap-toolchain.md#从源码到可复验的机器码)时，可直接运行 `build --emit certified-obj` 与 `verify --object`。给 `verify --object` 增加 [`--linked IMAGE`](bootstrap-linked-function.md) 可在同一次复验中检查最终程序或共享库并报告文件摘要。以下保留独立流式程序的复验方法，便于比较两条调用路径。

## 从仓库根目录复验手写证明

下例需要已有二代编译器，构建方法见[自举验证器](bootstrap-verification.md)。已有证书工具时，只需要手写证明、源码、Lean 和脚本所用的宿主命令即可产生经过复核的可重定位文件。下面也使用 C 编译器链接示例。

```sh
set -eu
scripts/bootstrap-native-source.py --certificate > "$work/certificate.xeno"
PATH=/nonexistent "$work/stage2" < "$work/certificate.xeno" > "$work/certificate"
chmod +x "$work/certificate"
mkdir "$work/proved"
for src in proof/examples/*.xeno; do
    name=$(basename "$src" .xeno)
    hand="proof/examples/$name.lean"
    obj="$work/proved/$name.o"
    bootstrap/verification/certificate/build.sh "$work/certificate" "$hand" < "$src" > "$obj"
done
cc -std=c11 -O2 proof/examples/linked.c "$work/proved"/*.o -o "$work/linked"
"$work/linked"
```

[构建脚本](../bootstrap/verification/certificate/build.sh)保存一份源码，在临时目录内用 `certificate --object` 生成候选对象，从实际文件读取指令并验证，全部通过后才把字节写到标准输出。重定向 `>` 会在脚本启动前创建或截断文件。示例只使用新临时目录里的新路径，失败后可能留下空文件，调用方须先检查退出状态。单独的 `--object` 不执行任何外部证明检查。

若要复验已有对象或与种子独立比对，可在上述循环中构建后加入以下命令。

```sh
bootstrap/verification/certificate/check.sh "$work/certificate" "$obj" "$hand" < "$src"
PATH=/nonexistent "$work/certificate" "$obj" "$hand" < "$src" > "$work/$name.lean"
xeno build "$src" --emit certified-obj -o "$work/$name.seed" \
    --proof "$hand" --emit-lean "$work/$name.seed.lean"
cmp "$work/$name.seed" "$obj"
cmp "$work/$name.seed.lean" "$work/$name.lean"
```

单独运行 `certificate OBJECT PROOF` 只会生成证明材料。要得出验证结论，必须运行[重放脚本](../bootstrap/verification/certificate/check.sh)。它把输入源码固定为一份快照，在新目录内对生成的原文件执行 `lean -DwarningAsError=true`，超时、非零退出和错误流有内容都失败。脚本与种子都给 Lean 限时 30 秒，限制输出文件大小，再由 Xeno 按顺序检查每份定理的公理报告。允许无公理或使用 `propext`、`Classical.choice`、`Quot.sound`。仅运行 `certificate --check REPORT` 只报告比对的定理数量，不能验证报告的来源或对象。

## 自动验证路径

无手写证明时，可以分别验证源级安全与总正确性、目标指令对模型语义的保持。下面使用上一节生成的工具和一个新的临时目录。

```sh
set -eu
auto=$(mktemp -d)
src=proof/examples/successor.xeno
scripts/bootstrap-native-source.py --verify > "$auto/verify.xeno"
PATH=/nonexistent "$work/stage2" < "$auto/verify.xeno" > "$auto/verify"
chmod +x "$auto/verify"
bootstrap/verification/certificate/build.sh "$work/certificate" --auto "$auto/verify" \
    < "$src" > "$auto/successor.o"
bootstrap/verification/certificate/check.sh "$work/certificate" --auto "$auto/verify" \
    "$auto/successor.o" < "$src"
"$work/certificate" --translate "$auto/successor.o" < "$src" > "$auto/Translation.lean"
```

两条 `--auto` 命令都对同一快照执行[自举验证器](bootstrap-verification.md)的 `--total` 路径，并对实际对象按原有预算运行 Lean。自动路径的 `Preserves` 定理证明模型和指令间的语义保持，功能契约仍依赖 Z3。单独运行 `--translate` 只生成精化证明材料。手写路径的 `Certified` 定理还会链接用户提供的 `Meets` 证明。两者使用同一份受检程序结构和对象字节。

早期自动构建重放十六个示例时，十五个成功，输出对象与独立种子对应产物逐字节相同。[批量取余](../proof/examples/batch_remainder.xeno)在余数不变式收到 `unknown`，构建失败且标准输出为空。改用上一节的手写证明可通过。加一、多个循环局部、窄返回和有前置语句的调用四例的自动 Lean 文件也分别与种子逐字节对照通过。

架构复查发现进程成功退出不代表工具实际执行了检查。用空命令代替 SMT 验证器时，空脚本和空回复一度能通过。现在要求存在真实查询，按查询数核对最终摘要，且必须声明总正确性。Lean 重放也会拒绝空定理和空报告。此检查能发现误配置，无法认证工具身份。验证器、求解器与 Lean 可执行文件仍须来自受信环境。

## 证明范围

- [共享步骤](../bootstrap/verification/program.xeno)来自同一受检前端，记录每个表达式的类型、临时值、契约、局部槽和控制流。[反射](../bootstrap/verification/certificate/reflect.xeno)把操作数解析到先前的定义。只在全部步骤符合所选模型后才输出证明材料。手写项以原始字符串传入模型的 `inputProof`，分隔符长于证明中可能闭合引号的井号串。
- [ELF 检查](../bootstrap/backends/certified_amd64/elf.xeno)从固定尾部读取候选代码长度，检查范围，再取出偏移 64 开始的指令。用同一段指令、源码 SHA-256 和导出符号重新构造规范对象，逐字节比对头、节表、符号、字符串、摘要、对齐填充及完整长度。Lean 的 `translation subject text (by rfl)` 还须证明取出的实际指令正是模型规定的编码。源码摘要本身不证明这一点。
- [加一](../proof/examples/successor.xeno)和[批量取余](../proof/examples/batch_remainder.xeno)的重放文件分别与种子逐字节一致，均通过外部 Lean。批量取余的[手写证明](../proof/examples/batch_remainder.lean)处理了自动 SMT 不能在本次预算内解决的余数不变式。它还核对 `countCorrect`、`countBound`、`returnWithCount`、`countStable` 四条循环计数定理。一次并行回归在 30 秒时超时。仅为诊断将该次回归预算临时提高到 90 秒后约 31 秒通过，恢复 30 秒原限时后串行复验约 29.5 秒通过。
- 目前支持单个 C 导出和可选的一个本地辅助函数。每个函数接受至多六个整数形参，返回整数。支持[八种整数位宽与符号组合](../bootstrap/verification/certificate/expressions.xeno)、受检转换、布尔表达式、短路、局部声明、赋值、断言、提前返回和[分支汇合](../bootstrap/verification/certificate/block.xeno)。模型的参数与结果低位按签名正规化，局部值保持绑定时的类型。
- [循环](../bootstrap/verification/certificate/loop.xeno)仅支持先声明整数局部，再执行一个带不变式和度量的循环，随后返回。循环内允许整数赋值和条件更新。[调用](../bootstrap/verification/certificate/calls.xeno)只支持一次直接调用本地辅助函数。调用前可声明、改写和断言，结果可直接返回，也能绑定后继续。此时模型还给出调用全过程的栈字数上界。调用与循环不能组合。
- 每个函数体至多 256 个动作，包含循环不变式和分支内动作。函数级度量、`old`、按位取反、C 导入、递归、多包输入和未建模的控制流显式拒绝。
- 可信基包括受检前端、步骤与源码映射、反射、模型与实际硬件及调用约定的一致性、宿主文件与进程、打包及构建工具、Lean 和公理检查。Lean 定理核对到给定的可重定位对象。链接、通用后端、资源可用性以及验证器自身仍需额外证据。

## 架构复查与回归

按 improve-codebase-architecture 复查，独立解析源码会让两条验证路径各自解释短路、调用和循环。现共用记录步骤的前端适配，SMT 生成与 Lean 反射各有独立清单和遍历。另一个风险是只比对源摘要或检查进程状态。当前对象布局、指令对应关系和定理依赖分别由规范对象重建、Lean 翻译定理和[Xeno 公理清单](../bootstrap/verification/certificate/axioms.xeno)检查。

`cargo test --locked --test bootstrap_verify` 从二代自举编译器构建工具。[证书回归](../tests/bootstrap_verify/certificate.rs)对照完整的手写证明文件，修改源码空白、对象头、长度、节表、符号、指令、证明和公理报告，均须拒绝。另已实测二、三代编译器分别生成逐字节相同的证书工具。


### 扩展至十六个示例

将上面的复验循环用于仓库现有的十六组源码和手写证明，每个自举生成的 Lean 文件都与独立种子生成的文件逐字节相同。对给定对象执行十六次外部 Lean 重放，原有 30 秒单次限时下全部通过。三组循环各核对五条定理，其余十三组各核对一条定理，合计 28 份公理报告。对照对象生成曾在高并发时出现超时，降低并发后按原预算重新生成并复验。

再次复查发现，识别调用位置、分支汇合和局部槽的规则若嵌入 Lean 文本拼接，后续机器码编码就需要重新解释控制流。现用[表达式索引](../bootstrap/verification/certificate/index.xeno)在使用点固定操作数的定义位置，[程序结构](../bootstrap/verification/certificate/shape.xeno)记录循环头、调用、前置动作与后续语句。目标 ELF 细节集中于[专用 AMD64 后端](../bootstrap/backends/certified_amd64/)，宿主超时、文件和进程由入口与脚本负责。清单直接选择指定目标，当前仅覆盖 Linux AMD64 System V，不根据运行打包器的主机推断其他平台。


### 自举生成与真实链接

[专用编码器](../bootstrap/backends/certified_amd64/encode.xeno)在 Xeno 中独立生成标量运算、控制流和本地调用指令。临时压栈和对齐都占据实际槽位。进入有共享后续语句的分支时，用 R11 标记本分支是否提前返回，释放局部槽时保留该标记。循环回跳指向不变式检查，度量只进入证明。一次本地调用先保护六个输入寄存器，计算所有实参，再按逆序恢复到目标寄存器。辅助函数跟在调用者的返回指令之后，内部相对调用无需链接器重定位。

[真实对象回归](../tests/bootstrap_verify/artifacts.rs)把十六个候选对象交给 C 编译器和链接器，运行[调用者](../proof/examples/linked.c)。对每个函数，分别从 Lean 文件读取 `text`、用 `objdump` 取对象指令，再取链接后可执行文件的对应指令，三处各自取得的 6,235 个指令字节逐一相同。二、三代编译器构建的证书工具逐字节相同。二代工具经手写证明脚本生成全部十六个对象，三代工具从这些对象恢复 Lean 文件，两组文件均与独立种子对应产物逐字节一致。链接后比对和运行只覆盖这些样例。

架构复查将目标字节序、System V 寄存器顺序、操作码、栈偏移和相对跳转保留在专用 AMD64 后端。证明反射和指令编码共用受检索引与程序结构，复核已有对象时不会调用候选编码器。这样即使候选编码器写错跳转，Lean 仍直接检查交给它的实际字节。脚本负责宿主临时目录、进程限时和输出时机，验证失败时不发布候选字节。

### 跨包调用

[证书入口](../bootstrap/verification/certificate/entry.xeno)有三个按字节传递的包内函数。可以用公开包装函数从另一个 Xeno 包调用。独立命令另选[流入口](../bootstrap/verification/certificate/stream.xeno)读写宿主文件、参数与标准流。

| 函数 | 返回结果 | 调用者仍要做的检查 |
| --- | --- | --- |
| `certificate_object(input: Vec<i64>) -> Vec<u8>` | AMD64 ELF 候选对象 | 在发布前把同一份对象交给定理生成和外部重放 |
| `certificate_theorem(input: Vec<i64>, object: &Vec<u8>, proof: &Vec<u8>, automatic: bool) -> Vec<i64>` | 含所给对象实际指令的完整 Lean 文件 | 手写模式运行 Lean。自动模式还须对同一源码执行 `--total` |
| `certificate_report(input: Vec<i64>, report: &Vec<u8>) -> Vec<i64>` | 检查通过后的公理报告摘要，含末尾换行 | 确保报告来自本次对同一定理文件的 Lean 重放，核对时间预算、退出状态及错误流 |

每次传入同一份单文件源码的副本。`Vec<i64>` 中每个元素表示一个字节，证明和报告都须为 UTF-8。手写模式接收原始证明文本，自动模式要求传空的 `Vec<u8>`。失败沿用受检前端的诊断和退出行为。仅有这些函数的返回值无法替代外部重放。本次改动把 Lean 文件完整保存在内存中，所需空间随文件大小增长。

架构复查确认三个入口共用受检反射，公理检查也会拒绝模型之外的程序。只有构造候选对象会调用机器码编码器。定理直接借用调用方传入的对象，目标字节序和对象检查留在专用后端。自动模式曾能悄悄忽略手写证明，现在会明确拒绝这种输入。

[两包测试](../tests/bootstrap_verify/certificate_api.rs)在同一进程中依次调用三个入口，对十六个示例逐字节核对候选对象、手写和自动两种 Lean 文本，另用构造的报告验证一条或五条定理的检查顺序。改动首条指令后，两种文本都会包含变更后的字节，[外部 Lean 回归](../tests/bootstrap_verify/certificate.rs)拒绝该对象。另实测 16 份候选对象、16 份手写 Lean 文件以及四份自动 Lean 文件均与原种子产物逐字节相同。

### 统一的六包驱动

对 `889302a` 的三代工具用 `build --emit certified-obj --proof` 和 `--emit-lean` 重放全部 16 组手证，对象与定理文件逐字节等于独立工具的既有结果。GCC 和 Clang 各自链接[真实 C 调用者](../proof/examples/linked.c)并运行通过。再用 `verify --object` 对同一批原始对象独立执行自动路径。15 组通过，`batch_remainder` 在 5 秒单次预算内未得到解。复询核对相同前缀后求解器明确返回超时，命令失败且未发布自动证明文件。工程组织和宿主适配的变化没有扩大模型范围。

在 `8343a31` 上，[有符号余数的循环证明](remainder-proof.md)让同一份 `batch_remainder` 的 24 条义务通过。16 个自举自动对象均与手证对象一致，重放得到 28 份公理报告。`f2ef465` 合入七包工具链后再次对照两端的全部 64 份 SMT 文件、批量取余的两种 Lean 文件及 1,080 字节对象，均与此前相应结果一致。自动路径依然信任 Z3。
