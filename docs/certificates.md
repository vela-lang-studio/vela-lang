# 用 Lean 复核 Xeno 导出函数的机器码

`--emit certified-obj` 为 Linux AMD64 System V 生成一个可由 C 链接的 ELF64 目标文件。证书把源码对应的表达式、对象里的实际指令字节和 Lean 定理放在同一个可重放文件里。这里落实了 [Rattle 的手写证明](https://github.com/anthropics/rattle/blob/main/rattle/docs/BY_HAND.md)和[产物精化](https://github.com/anthropics/rattle/blob/main/rattle/compiler/backend/refinement/README.md)思路，范围限于下面列出的独立后端。

## 重放一个完整示例

证书检查器需要 Unix 宿主和 Lean 4.19.0 自带的库。把 `xeno`、`lean`、`cc` 放进 `PATH`，在仓库根目录运行。证据使用新路径。

```sh
out=$(mktemp -d)
src=proof/examples/successor.xeno
term=proof/examples/successor.lean
xeno build "$src" --emit certified-obj -o "$out/successor.o" \
  --proof "$term" --emit-lean "$out/Replay.lean"
xeno verify "$src" --object "$out/successor.o" --proof "$term"
lean -DwarningAsError=true "$out/Replay.lean"
cc -std=c11 -O2 proof/examples/caller.c "$out/successor.o" -o "$out/caller"
xeno verify "$src" --object "$out/successor.o" --linked "$out/caller" --proof "$term"
"$out/caller"
```

也可运行 `python3 scripts/check-certificates.py target/debug/xeno`。脚本逐个构建、复核并在独立的 Lean 进程里重放十六个例子，再用[同一个 C 调用者](../proof/examples/linked.c)把它们链接到一个可执行文件。GNU `objdump` 按符号取出链接前后的指令，逐一核对 Lean 中的 `text`。每个例子的三处字节都要精确相同。脚本还运行[链接后函数复验](bootstrap-linked-function.md)。可以追加自举编译器路径，让两个实现读取同一批对象与可执行文件，分别核对报告、证明和改动指令的反例。

| 证明范围 | 函数及指令字节数 |
| --- | --- |
| 表达式、局部和[分支](certificate-joins.md) | `successor` 121、`maximum` 242、`swap` 166、`magnitude` 365 |
| 循环 | [`batch_remainder`](certificate-loops.md) 484、[`advance_by`](certificate-state.md) 547、[`quota_grant`](certificate-branches.md) 855 |
| 本地调用 | [`tail_room`](certificate-calls.md) 416、[`remaining`](certificate-resume.md) 757、[`framed_size`](certificate-prefix.md) 776 |
| [无符号整数](certificate-unsigned.md) | `cap_size` 300、`window_end` 342 |
| [定宽转换与窄返回](certificate-widths.md) | `be16` 279、`checked_octet` 157、`field_sum` 238、`wide_echo` 190 |

脚本还会改写源码、用 `by sorry` 替换证明，并篡改指令、栈写入偏移、汇合跳转、循环回跳、调用位移和整数扩展宽度，核对每种失败的退出状态和诊断。

导出证书时，`--emit-lean` 必须使用新文件。对象和证书不能指向同一路径或替换输入。对象通过同目录临时文件发布，若最后的重命名失败，将撤回本次创建的证书。进程被强制终止或文件系统故障仍可能打断两个文件的发布，使用前可用 `verify --object` 重新核对。`--verified` 用于普通构建。`certified-obj` 自带契约检查，拒绝叠加 `--verified` 或 `--allow-ffi`。

## 两种证明路径

| 使用方式 | 功能契约和算术安全 | 独立 Lean 文件中的结论 |
| --- | --- | --- |
| 不提供 `--proof` | [IR 验证器](verification.md)和 Z3 检查全部义务 | `Preserves subject text` 证明函数指令长度、执行途中栈增长的上界和语义保持，含陷阱 |
| 提供 `--proof` | Lean 检查手写的 `Meets subject`，无需调用 Z3 | `Certified subject text` 还证明满足前置条件时真实字节在模型中返回，且结果满足后置条件 |

两种模式都需要 Lean。自动模式统一使用 `verify_total()`，可以用 `xeno verify "$src" --total --emit-smt "$out/check.smt2"` 导出 SMT 查询。只有手写循环证明把度量下降及有限步返回也纳入 Lean 定理，自动模式由 Z3 检查终止义务。库接口为 `certify(source, proof)` 和 `check_certificate(source, object, proof)`，成功返回 `Certificate { object, lean, symbol }`。

[示例源码](../proof/examples/successor.xeno)要求 `x < 9223372036854775807`，承诺 `result > x`，函数体为 `return x + 1;`。[手写证明](../proof/examples/successor.lean)是一个以 `by` 开头的 Lean 证明项。按以下顺序构造 `Meets`。

1. 给出一组满足全部前置条件的参数。示例把各参数寄存器设为零，防止从矛盾前提得到空泛结论。
2. 对任意输入证明各前置条件依次求值不会陷阱。先前条款不成立时，后续条款不再求值。
3. 在所有前置成立时，证明对任意候选返回值，后置条件的求值同样安全。
4. 给出实际返回值，证明函数体安全地产生该值，且后置条件全部为真。示例用 `BitVec.le_toInt` 和已知上界配合 `omega` 证明加一后的数学整数仍在范围内，再用 `signFits` 将位向量转换回该整数。

另一个[两数取大示例](../proof/examples/maximum.xeno)先判断 `x >= y`，成立就提前返回 `x`，否则返回 `y`。[它的证明](../proof/examples/maximum.lean)同时证明结果不小于两个输入、结果就是其中一个输入，并处理短路条件的安全性。在上面的命令里把 `src` 和 `term` 分别指向这两个文件即可检查。匹配的 C 调用和反向比较的拒绝测试见[证书测试](../tests/certificate.rs)。

[交换局部变量的例子](../proof/examples/swap.xeno)保存旧值、为两个可变变量重新赋值，断言左侧是原来的第二个参数，并返回交换后的右侧。[手写证明](../proof/examples/swap.lean)用 `update` 展开每次赋值。把右侧赋值改成读取已改写的左侧会破坏契约。即使源程序保持不变，只把某条栈读取的位移从 8 改成 0，独立重放也会在字节解码等式处失败。

[取绝对值的程序](../proof/examples/magnitude.xeno)让两个分支写回同一个局部变量，再共同执行一次 `return`。[手写证明](../proof/examples/magnitude.lean)先排除无法安全取负的最小整数，对任意候选结果检查后置条件的求值安全，再分别证明两个分支留下的值。把负数分支中的 `value = -x;` 改成 `value = x;` 时，原证明无法通过。[分支测试](../tests/certificate_joins.rs)还用真实 C 调用检查边界和连续输入。

`--proof` 接受单个证明项，不能在文件中声明函数、替换待证命题或自行提供机器码。[证明模型末尾](../proof/Compiler.lean)列出了允许的策略。编译器把原文封入独立的字符串，由 Lean 解析并按固定的 `Meets subject` 检查，拒绝额外命令、空洞和不支持的策略。生成文件末尾是固定的 `Xeno.object_correct`。编译器要求 Lean 成功退出、错误流为空，并按 [Lean 的复核方法](https://lean-lang.org/doc/reference/latest/ValidatingProofs/)核对 `#print axioms`，只允许 `propext`、`Classical.choice`、`Quot.sound`，不允许 `sorryAx` 或新增公理。循环程序同时复核[计数、上界和停止稳定性](certificate-steps.md)的四项定理，逐项匹配报告。为便于内核归约较长的机器码，最终定理局部使用 `maxRecDepth 16384`。证书路径最多嵌套 256 个语句节点，连续断言和提前返回也占用该预算。[Lean 调用器](../src/verification/lean.rs)在独立进程组内运行检查，等待上限为 30 秒，标准输出和标准错误各限 64 KiB。超时、输出过量、工具不可用、超出语句预算或 Lean 的计算与递归预算都会拒绝证书。单独调用 `lean` 重放文件时使用该工具自身的资源限制。

## 证明怎样绑定实际产物

两端生成的 Lean 源文件用 `instructionBytes[…]` 表达 `text`。数字构造器只接受 0 至 255，生成原序的 `List Nat`，解码器仍独立检查范围。旧版自包含的证书使用普通列表，重放它时按文件中自带的模型判断。两版的指令和定理相同时，文件文本仍有区别。见[语句上限实测与复现](lean-replay-cost.md)。

1. [前端与证书入口](../src/backends/certified_amd64/mod.rs)先检查 Xeno 源码。由有类型的 IR 分别生成 Lean 的 `subject` 和 [AMD64 字节序列](../src/backends/certified_amd64/amd64.rs)。
2. [目标文件写入器](../src/backends/certified_amd64/elf.rs)生成一个全局函数、一个无重定位的 `.text` 和空的 `.note.GNU-stack`，遵循 ELF [节表](https://gabi.xinuos.com/elf/03-sheader.html)和[符号表](https://gabi.xinuos.com/elf/05-symtab.html)格式。非装载节 `.xeno.source` 保存原始源码的 SHA-256，注释变更也会使原件过期。核验时重新生成规范布局，逐字节比较整个输入对象，包括 ELF 头和符号信息，再从传入对象中读取函数字节。摘要只用于标识来源，不证明作者身份。
3. [Lean 模型](../proof/Compiler.lean)独立地将 `subject` 降为指令列表，先检查 `text` 的每项均为 0 到 255 的自然数，再按小端格式解码。每个解码分支都要给出所消耗字节数等于指令宽度的证明，`skipping` 再证明前向跳转跨越整段代码时寄存器与栈不变。证明 `decode text = some (compile subject)` 必须由内核归约通过。错误寄存器、错误立即数或不支持的编码都会使核验失败。
4. `expressionWith` 对表达式结构归纳。局部变量使用前端的唯一编号。高层模型独立保存变量值，机器按距离栈顶的字节偏移读取。声明变量时压入初值，赋值先求出右侧，再按偏移写回原位置。Lean 的 `Located` 关系要求每个有效位置都存在并持有当前值，`Distinct` 要求不同变量占用不同位置。`Located.write` 和 `writeWithinLocals` 证明写入不改变其他变量和调用者栈。模型要求从栈读取的偏移按 8 字节对齐，拒绝读出栈外。入口局部表为空，调用者的栈和返回地址不能被当作局部变量读取。
5. `executeBlock` 区分陷阱、返回和继续执行。`blocks` 对语句块归纳，证明 `lowerBlock` 生成的指令保留这三种结果。分支后还有共同语句时，`R11` 在正常继续时为 0，在提前返回时为 1。局部作用域结束时保留这个标记并弹栈。`TEST` 和 `JNZ` 根据标记进入或跳过共享后续指令，提前返回也要检查后置条件。
6. `byteBound` 使用解码器给出的确切指令宽度，证明 `text.length ≤ 7 + 28 × N`。这里的 `N` 是 `subject` 的语句、表达式和契约条款的节点总数，顺序组合的后续语句只出现一次。上界只计算函数的机器指令，不含 ELF 元数据、证明文件和检查耗时。
7. [`stackBound` 的证明](certificate-joins.md#执行途中栈空间上界)覆盖实际解码出的任意指令前缀。执行过程中额外占用的栈空间至多为 `8 × subject.stackWords` 字节。该值计入全部压栈指令，包括跳过的分支。内核同时检查 `subject.stackWords ≤ text.length`。
8. `bodyCorrect` 将上述证明应用于空局部环境，`predicates` 处理条件列表，`translation` 把它们与返回指令组合。对任意参数寄存器、初始临时寄存器、返回地址和调用者栈，执行结果与 `meaning` 一致。正常返回时要同时匹配 `RAX`、返回地址和弹出该地址后的栈。若模型语义失败，则观察到陷阱。手写模式再由 `link` 把该结论和 `Meets` 组合。

单独重跑已导出的 Lean 文件只验证其中的定义和命题。重新绑定当前源码和当前对象时必须使用 `verify --object`，核验会重新生成并检查证明，不采信已有报告。

## 支持范围与可信基

- 源文件包含一个 `pub extern "C" fn` 入口，接收零至六个整数并返回一个整数。参数、结果、局部和契约允许全部[八种定宽整数](integers.md)和[受检整数转换](certificate-widths.md)。整数运算遵循各表达式的类型。签名中的类型逐项检查，布尔、聚合值和无返回值的签名不在范围内。证书拒绝函数级 `decreases`、[入口值](entry-values.md)和 `modifies`。函数体支持整数和 `bool` 的 `let`、`let mut`、赋值、显式 `return`、`assert` 和嵌套 `if`。[分支](certificate-joins.md)可以提前返回，也可以修改外层变量并继续执行后续语句。允许省略 `else`。函数的每条完整路径都必须显式返回。支持整数和布尔常量、取负、逻辑取反、短路 `&&` 和 `||`、比较、四则、余数、按位操作及移位。分支会跳过未选中的代码，断言失败进入 `UD2`。超出模型的语法返回诊断。
- 另一种允许的函数体为[单个顶层循环](certificate-loops.md)，先声明一个或多个整数局部，再写带至少一个不变式和显式 `i64` 类型 `decreases` 的 `while`，随后显式 `return`。循环体支持[按顺序更新可变局部](certificate-state.md)，后续读取看到刚写入的值。允许[嵌套分支和两臂共享的后续语句](certificate-branches.md)。循环定理使用 `Loop` 命名空间。嵌套循环、循环中的提前返回和函数调用尚未建模。
- 还允许一个[同文件的标量辅助函数](certificate-calls.md)。入口可先[声明局部、赋值或断言](certificate-prefix.md)，然后直接 `return helper(...);`，也可[将辅助函数结果绑定为局部](certificate-resume.md)，接着使用局部声明、更新、断言、分支并显式返回。两个函数的机器码包含在同一个全局符号内。`Calls` 模型核对 `CALL` 的目标、返回地址、实参、辅助契约、窄整数返回值的扩展、寄存器恢复、对齐和额外栈空间。当前不允许在这个模型中混用循环、递归、嵌套调用或外部导入。
- [AMD64 ABI](https://gitlab.com/x86-psABIs/x86-64-ABI/-/blob/master/x86-64-ABI/low-level-sys-info.tex)约定前六个参数依次来自 `RDI, RSI, RDX, RCX, R8, R9`。模型依据 [AMD64 指令手册](https://docs.amd.com/api/khub/documents/j44LvPXzuuXgM0WyHKQfeQ/content#page=23)跟踪指令读取的寄存器、栈和标志。有符号运算检查溢出和有符号比较条件。`u64` 运算按[无符号规则](certificate-unsigned.md)检查进位、借位和乘积高字。窄整数先按声明类型解释低位，再检查算术结果能否装入该类型。移位先把整个计数作为无符号数与实际位宽比较，再临时使用并恢复 `RCX`。除余先保存 `RDX`，有符号时用 `CQO` 与 `IDIV`，无符号时清零高字后用 `DIV`，正常返回前恢复 `RDX`。除数零及有符号最小值除以负一均陷阱，求余同样适用。
- 信任前端、IR 到 `subject` 的对应、ELF 构造与提取、Lean 工具链和标准逻辑公理，以及机器模型和真实 ISA 的对应。自动契约路径还信任 IR 验证器和 Z3。证明项来自受信任的本地项目。语法过滤和依赖检查不能隔离恶意 Lean 代码，重放应使用可信工具链和输入。
- 假设 C 调用方遵循 ABI，返回地址有效，栈有足够可读写空间，代码未被替换，运行中没有异步干扰。模型仅观察正常返回与陷阱，不区分操作系统信号，未证明实际机器提供足够栈空间，也没有给出运行时间上界。`--linked` 另行核对链接后的指令并记录完整文件摘要。映像匹配、整个链接器、装载器、调用者和硬件均在定理范围之外。普通原生、Wasm、JIT、外部调用、堆与其他循环形态不在该证书覆盖范围内。证书拒绝尚未建模的 `decreases` 条款。
