# Vela 怎样验证程序与最终产物

[议题 #2](https://github.com/vela-lang-studio/vela-lang/issues/2) 的设计建议。下文的 Vela 规则属于提案，实测仅覆盖文末给出的 SMT-LIB 查询。

**每个函数都要证明安全，调用者可凭公开规格推理，程序员可补交机器检查的证明。** 先在有类型的中间表示（IR）上落实这些要求。只在给出从该 IR 到具体目标字节的语义保持证明后，才把结论扩展到产物。报告分列安全性、功能正确性、终止性和目标覆盖范围。

## Rattle 的保证和边界

以下按 [anthropics/rattle 版本 3237c14][rattle] 核对。

| 问题 | Rattle 的做法 | Vela 的取舍 |
| --- | --- | --- |
| 无注解时能断言什么 | 普通方言默认要求无未定义行为，仍可能 panic 或不返回。普通整数运算、索引等产生证明义务。Rust 方言允许溢出和越界触发 panic。[契约表][reference]、[运算符规则][guide] | 即使没有用户契约，验证构建也检查每个受支持函数的安全义务。仅检查到整数与控制流时明示范围，不能据此宣称整个语言已证明内存安全。 |
| 功能与终止 | `requires` 约束调用者，`ensures` 约束正常返回。`#[never_panics]`、`#[total]` 进一步限制 panic 和终止。全程序结论受资源、调度、IO 假设约束。[参考手册][reference]、[威胁模型][trust] | 先支持标量纯函数的部分正确性和无算术陷阱，另列终止义务。入口不得凭无来源的假设缩小输入。 |
| 谁来证明 | 借用检查结果辅助自动构造证明。编译器给出具名目标与已知事实，策略或程序员都可构造 AnTT 证明。裸指针操作可用分离逻辑逐步证明 MIR 上的内存所有权。[编译器说明][compiler]、[证明指南][guide]、[手工证明][hand] | 第一阶段允许用断言和循环不变式拆解证明。后续让自动、手写证明均交由独立检查器核验。裸指针等缺少语义的操作阻止全程序通过。 |
| 证明指向何物 | 函数证明对象是 MIR。无外部代码、MIR 无故障时，后端的 `IsCompiledFrom` 把目标模型中的公平运行对应到 MIR 运行，含可观察系统调用和结束行为，并列出进程被杀、栈耗尽等例外。[后端定理][refine] | 源码到 IR 的翻译、IR 的性质、各后端保语义须分别交代。原生证明不自动覆盖 Wasm、JIT 或链接器。 |

Rattle 的 [exprc 示例][exprc] 把目标具体到生成的可执行文件。在给定初始进程状态、标准输出写入成功且无干扰的环境下，输出与解释器结果一致，状态为正常退出。解释器与编译器分别对同一个数学定义给出证明。命令行读取、解析和写文件的驱动只给出内存安全保证。该示例说明应把每项声明绑定到明确的入口和输出。

## 标量语义与编码

推荐首个可验证范围包括 `bool`、二补码 `i64`、局部赋值、分支、直接调用和带不变式的循环。`MIN = −2⁶³`，`MAX = 2⁶³−1`。解析有符号字面量时允许 `−9223372036854775808`，超界常量拒绝。对变量求负则要检查溢出。调试、优化、编译期求值及各执行后端采用相同的陷阱语义。保留动态检查，验证构建还需证明不会触发。将来若提供显式回绕，须有独立操作，结果按模 `2⁶⁴` 取低位。

选择的依据有三点。

- [Rust 对溢出的说明](https://doc.rust-lang.org/reference/behavior-not-considered-unsafe.html#integer-overflow) 允许不同构建设置影响普通溢出行为。Vela 固定一种行为，防止编译选项改变已证命题。[Rust 运算符规则](https://doc.rust-lang.org/reference/expressions/operator-expr.html) 与 [Rattle 普通方言][guide] 都特别处理最小值与 `−1` 的除法、取余。
- [Verus](https://verus-lang.github.io/verus/guide/integers.html) 在执行代码中要求无溢出，在规格中常把算术扩展到数学整数，且采用欧几里得除法。[Dafny §5.2.3](https://dafny.org/latest/DafnyRef/DafnyRef.html#sec-bit-vector-types) 的位向量则作无符号模运算。Vela 首先让契约和执行共用有符号规则。若以后加入数学整数，转换要显式。
- [SMT-LIB 的整数理论](https://smt-lib.org/theories-Ints.shtml) 也使用欧几里得除法。`−7 / 3` 和 `−7 % 3` 在 Vela 中应得到 `−2` 和 `−1`。采用 [QF_BV](https://smt-lib.org/logics-all.shtml#QF_BV) 的无量词位向量公式，`i64` 对应 `(_ BitVec 64)`，比较用 `bvslt` 等有符号谓词。[Z3 位向量说明](https://microsoft.github.io/z3guide/docs/theories/Bitvectors/) 解释了同一位串的不同解释。

每个运算产生结果和独立安全条件。下表的位向量操作依 [SMT-LIB 位向量理论](https://smt-lib.org/theories-FixedSizeBitVectors.shtml) 及 [QF_BV 扩展](https://smt-lib.org/logics-all.shtml#QF_BV) 定义，宽位比较给出无需专用溢出谓词的编码。

| 操作 | 64 位结果 | 安全条件 |
| --- | --- | --- |
| `a + b`、`a - b` | `bvadd`、`bvsub` | 操作数各符号扩展到 65 位再运算，等于结果符号扩展到 65 位 |
| `a * b` | `bvmul` | 同上，宽度用 128 位，足以容纳精确乘积 |
| `-a` | `bvneg` | `a ≠ MIN` |
| `a / b`、`a % b` | `bvsdiv`、`bvsrem`，商向零截断，非零余数随被除数 | `b ≠ 0 ∧ ¬(a = MIN ∧ b = −1)`，两者都要求商可表示 |

每个中间结果均要检查，包括 `(x + 1) - 1` 的加法。求解器对除零也有位向量结果，不能靠计算结果排除陷阱。[WebAssembly 数值规范](https://webassembly.github.io/spec/core/exec/numerics.html#op-irem) 规定加减乘按位宽回绕，`i64.rem_s(MIN, −1)` 得零。Wasm 后端须补相应检查，并向各后端的对照测试加入这些输入。

## 从程序生成证明义务

[Why3 验证条件生成器](https://why3.gitlabpages.inria.fr/why3/vcgen.html) 把函数正确性写成前置条件蕴含函数体对后置条件的最弱前置条件，并讨论分支造成的公式膨胀。Vela 可用等价的前向符号执行组织局部义务。每条路径保存条件 `P` 和从局部变量到静态单赋值（SSA）版本的映射。对每项待证性质 `G`，查询 `P ∧ ¬G`，输入和新变量用任意常量表示。只有证明 `G` 后才可在该路径继续使用它。必须收集所有可达路径的义务。

1. **函数入口。** `requires` 和 `ensures` 缺省为 `true`。只允许无副作用的布尔契约。前置只引用形参，后置引用入参快照与 `result`。依次证明每条前置在之前各条成立时可求值，再假设其为真。单独要求前置合取有解，矛盾时诊断空契约。对满足前置的任意输入和任意类型正确的返回值检查后置可求值性，后续条款可利用前面的条款。例子是用 `requires x < MAX` 保护 `ensures result == x + 1`，将 `x + 1 > x` 当作第一条前置本身就有溢出风险。[Dafny 手册的契约良构性与断言规则](https://dafny.org/latest/DafnyRef/DafnyRef.html#sec-well-formedness-specifications)
2. **赋值与断言。** 按求值顺序检查每个子表达式的安全条件。`x = x + 1;` 先用 `x₀` 证明无溢出，再引入 `x₁ = bvadd(x₀, 1)`。`assert B;` 先证可求值，再证为真，成功后可作为下一个目标的辅助事实。拒绝任意 `assume`、证明空洞和未经核验的引理。[Verus 对断言与假设的说明](https://verus-lang.github.io/verus/guide/requires_ensures.html)
3. **分支与返回。** `if c` 先证条件安全，分别在 `P ∧ c` 和 `P ∧ ¬c` 下验证。`a && b` 只在 `a` 成立时检查 `b`，逻辑或只在 `a` 为假时检查右侧。`if` 和 `while` 均为语句。有值函数的每个 `return e;` 先证 `e` 可求值，再把结果代入后置。无值函数的每个 `return;` 同样检查后置，后置不可引用 `result`。拒绝尾表达式代替返回及可达的末尾落空。已返回边不再进入后续语句。先保留各路径，优化时可用带守卫的等式合并，例如两支都落回时用 `x₃ = ite(c, x₁, x₂)`。不得无条件合取互斥分支上的事实。[Dafny 的短路与返回规则](https://dafny.org/latest/DafnyRef/DafnyRef.html#sec-assertion-batches)、[Why3 分支合并](https://why3.gitlabpages.inria.fr/why3/vcgen.html)
4. **调用。** 首版按无环调用图先验证被调函数。求值实参并保存快照，证明 `P ⇒ requires_g(args)`。每次调用引入全新结果 `r`，按 `P ∧ ensures_g(args,r)` 验证正常返回的后继。无后置时返回值只受类型约束。不得用调用者想得到的结论作为被调者前提。被调者未证明、递归环、未知副作用或外部函数均阻止给出无条件的整体验证结论。未来加入可变引用时须描述读写范围、调用前后状态和所有权转移。[Verus 模块化验证](https://verus-lang.github.io/verus/guide/requires_ensures.html)、[Rattle 可变参数契约][reference]
5. **循环。** 对 `while c`，先证进入时不变式 `I` 可求值且成立。把循环可能写入的所有局部量替换为新符号，保留未写变量的约束和入口快照，在任意满足 `I` 的循环头证明 `c` 可求值。在 `I ∧ c` 下走一次循环体，每条回边包括 `continue` 都要重证 `I` 的可求值性与真值。自然退出仅用 `I ∧ ¬c` 和未改动的事实。`break` 携带自身路径状态直接退出，`return` 单独证函数后置。缺少不变式可尝试 `true`，失败须报告未证明。固定次数的展开只能支持有界结论。[Dafny 循环不变式与跳转规则](https://dafny.org/latest/DafnyRef/DafnyRef.html#sec-loop-invariants)
6. **终止。** 若请求全正确性，要求各被调函数也有终止证明。对每个循环给出 `decreases d`，证明进入循环体时 `d` 有定义且非负，在每条回边新值有定义、非负并严格小于旧值。初版用有符号非负整数作度量，照常验证度量自身的运算安全。未证终止时，部分正确性仍允许无限运行。[Why3 的终止义务](https://why3.gitlabpages.inria.fr/why3/vcgen.html)、[Rattle 的度量][guide]

### 可手工补充的证明

设 `n ≥ 0`，`i` 从零开始，`while i < n` 每次加一，最后写 `return i;`。要证结果等于 `n`，作者可给不变式 `0 ≤ i ∧ i ≤ n`，给度量 `n − i`，并在加一前写出辅助断言 `i < MAX`。入口由 `n ≥ 0` 成立，循环体中 `i < n ≤ MAX` 保证加一安全且仍不大于 `n`，度量从正数减一，自然退出时 `i ≥ n`，合起来得到 `i = n`。

若只给 `i ≥ 0`，模型可取 `n = 0, i = 1` 反驳退出时的推论。真实执行在 `n = 0` 时根本不进循环。应提示加强不变式。若验证器错误保留 `i = 0` 作为任意循环头的条件，则还可能漏掉第二次迭代才出现的错误。

首步的手工贡献是中间命题，仍由求解器检查。要达到 [Rattle 的手证能力][hand]，还需导出绑定 IR 版本、位置、环境和目标的命名义务，使独立证明文件能逐分支构造证明项。策略和手写项必须经过同一个检查器。拒绝未填目标、目标变化后的旧证明、未声明公理和规格对私有证明的反向依赖。

## 双向 C ABI 的证明边界

[Rattle 的互调规则][ffi] 允许导入、导出和回调，但其 [参考手册][reference] 与 [威胁模型][trust] 对证明范围另有限制。调用外部函数时，外部契约作为公理，结论只到 MIR。由外部代码调用的程序在该版本需要跳过证明构建。Vela 应在互调能力与证明报告中分别记录两个方向。

- **Vela 调 C。** 默认把未知外部行为报告为未证明。显式启用外部假设后，在调用点证明前置，只按声明的后置和副作用范围推理。报告逐项列出目标 ABI、符号、签名、返回值约束、内存读写与所有权、终止及回调假设。对声明可写的位置，调用后清除旧事实，除非后置保证保留。缺少内存模型时仅接受明确约定无副作用的标量调用，结论标为依赖这些假设。
- **C 调 Vela。** 把每个导出函数和回调当作独立入口。若要覆盖所有类型正确的实参，在边界验证可能失败的前置条件，失败走有定义的错误返回或陷阱路径。否则明确写出 C 调用方承担的输入限制。指针有效性、对齐、别名、存活时间及跨帧跳转等无法只靠数值检查保证。未建模的行为必须排除在证明范围外。
- **验收。** 分别用真实 C 调用方和被调方测试边界值、错误路径、链接及符号约定。还要用缺失契约的导入、失效的导出前置和未知内存写入验证报告不会给出无条件通过。产物证明另需覆盖适配代码、链接和外部环境。

## 结果与反例

[SMT-LIB 2.7 的检查命令](https://smt-lib.org/papers/smt-lib-reference-v2.7-r2026-09-09.pdf#page=73) 区分 `sat`、`unsat` 和 `unknown`。[Why3 的反例验证](https://why3.gitlabpages.inria.fr/why3/manpages.html#generating-validated-and-categorized-counterexamples) 区分真实执行和只按契约替代调用或循环的抽象执行。建议按以下规则报告。

| 查询与结果 | 可得结论 |
| --- | --- |
| `P ∧ ¬G` 为 `unsat` | 此义务成立。若 `P` 不可满足，只说明该路径不可达。入口前置的独立可满足性检查需要 `sat`。 |
| `P ∧ ¬G` 为 `sat` | 此义务不成立。记录函数、源位置、失败种类、入参、有符号中间值和路径。用解释器从入口重放，复现后才称程序反例。抽象状态、契约太弱或无法重放时，报告义务反例及原因。 |
| `unknown`、超时、工具错误、预算耗尽或不支持的语法 | 未证明。保留原因、查询、版本、选项与预算。即使工具输出模型也不作确证。验证构建失败，不能跳过或按成功缓存。 |

### 可复验查询

下列 SMT-LIB 输入在 Z3 4.13.4（64 位）上用 `z3 -in` 实测。第一项寻找 `x + 1` 溢出的输入，第二项检查 `x < MAX` 有解，第三项在该前置下排除溢出，第四项再排除结果不大于输入。

```smt2
(set-logic QF_BV)
(set-option :produce-models true)
(declare-const x (_ BitVec 64))
(define-fun hi () (_ BitVec 64) #x7fffffffffffffff)
(define-fun lo () (_ BitVec 64) #x8000000000000000)
(define-fun r () (_ BitVec 64) (bvadd x (_ bv1 64)))
(define-fun ok () Bool
  (= (bvadd ((_ sign_extend 1) x) (_ bv1 65))
     ((_ sign_extend 1) r)))
(push 1)
(assert (not ok))
(check-sat)
(get-value (x r (bvsdiv (bvneg (_ bv7 64)) (_ bv3 64))
                (bvsrem (bvneg (_ bv7 64)) (_ bv3 64))
                (bvsrem lo (bvneg (_ bv1 64)))))
(pop 1)
(push 1)
(assert (bvslt x hi))
(check-sat)
(assert (not ok))
(check-sat)
(pop 1)
(push 1)
(assert (and (bvslt x hi) ok (not (bvsgt r x))))
(check-sat)
(pop 1)
```

依次得到 `sat, sat, unsat, unsat`。第一项的 `x = #x7fffffffffffffff`，`r = #x8000000000000000` 是位向量回绕值，Vela 应在此处触发溢出陷阱。同时查询的三个常量结果按有符号解释依次为 `−2, −1, 0`，最后一个说明 `bvsrem` 本身无法排除 `MIN % −1`。

回归时还应覆盖 `-MIN`、`MIN - 1`、`MAX * 2`、除零、`d != 0 && 7 / d > 0` 的短路、提前返回违反后置、`inc(MAX);` 违反 `x < MAX` 的调用前置、第二次迭代才溢出、矛盾前置和强制超时。解释器、JIT、原生、Wasm 要逐项比较返回值或陷阱种类。这里列的是待实施的测试。

## 怎样把结论延伸到字节

1. **IR 验证。** 在一份可执行的 IR 语义上定义值、陷阱、发散和可观察事件。为每个函数输出已证范围、未证目标和外部假设。此阶段信任前端、IR 语义、类型与借用检查、义务生成、SMT 编码、求解器、结果解析、构建驱动和缓存。缓存键至少覆盖相关 IR、规格、依赖证明、语义版本、目标和验证选项。执行产物仍需信任后端与运行时。
2. **可复核证明。** 为运算、借用、内存与控制流定义程序逻辑，证明推理规则相对于 IR 语义可靠。检查器从 IR 重建目标，核验自动和手写证明。仅重放同一个 SMT 查询仍需信任求解器，独立核验覆盖整个推导后才可移出对应的生成工具。加强内存模型前不开放裸指针证明。
3. **目标精化。** 先对无 IO 的标量子集指定目标装载、调用约定、返回值与陷阱映射。在声明的资源和环境假设下，对每个合法输入，要求最终字节在目标模型上的每个允许行为都能由 IR 对应行为解释，含发散。再逐步覆盖指令编码、优化、链接、运行时和 IO 轨迹。分别列出各目标和假设。用 [exprc][exprc] 的方式从一个小型编译器开始，要求成功生成的字节运行后得到与参考解释器相同的结果。差分测试与自举固定点提供实测证据，不能代替此定理。

Rattle 自己也明确保留了可信基。AnTT 核心、详化与缓存，源码到 MIR 的翻译、规格和定理陈述，构建与自举，以及 x86/Linux 模型仍需信任。它的借用检查器和证明生成器能移出可信基，原因是 AnTT 检查其输出。模型与真实机器的符合度依靠测试，外部函数契约会引入公理，版本也列有已知漏洞。[Rattle 威胁模型][trust]、[AnTT][antt]、[目标模型][machine]

[rattle]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/README.md
[reference]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/REFERENCE.md
[guide]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/GUIDE.md
[trust]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/THREAT_MODEL.md
[compiler]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/README.md
[hand]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/docs/BY_HAND.md
[refine]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/compiler/backend/refinement/README.md
[exprc]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/examples/exprc/README.md
[antt]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/antt/README.md
[machine]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/x86-model/README.md
[ffi]: https://github.com/anthropics/rattle/blob/3237c1496bb7566637d2bacf51c67d8c984d4e56/rattle/compiler/backend/abi/ffi/README.md
