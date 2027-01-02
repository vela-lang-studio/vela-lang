# 从单次机器码判定到嵌套调用借用

[LoanChain.lean](../proof/LoanChain.lean) 把 [loanDecision](../proof/LoanActionSpec.lean) 用在连续访问中。对满足编号规则的任意有限调用序列，从空借用表开始，模型按实际槽位构造三份寄存器输入，执行每次判定的 AMD64 指令，再按自举前端的规则写槽和释放。它和保留每一次借用的参考栈得到相同的首个冲突字节，或一起成功并保持表与栈的对应。无需假设每次请求都通过。

机器码证明覆盖 [loan_action](../bootstrap/frontend/loan.xeno)。[access、release_loans 和 view](../bootstrap/frontend/borrows.xeno) 的读写用手写 Lean 模型表达。它们与实际调用者的联系另用测试核对。普通构建、发布规则和 FFI 策略均未改变。

## 表与完整栈怎样对应

固定一次表达式中的[局部绑定布局](../bootstrap/ir/locals.xeno)。设起点为 `base`，绑定数为 `count`，要求 `12 ≤ base` 且 `base + 11 × count < 2⁶³`。根 `r < count` 对应 `i = base + 11 × r`。模型读写槽号，使用数学整数表示已解码的值。它不展开向量分配、指针地址或硬件访存。

| 位置 | 约束 |
| --- | --- |
| `6` | 活跃链头是最新入链的根位置，空链为 `-1` |
| `i + 4` | 无借用为零，共享为正，独占为负。绝对值等于最早保留的临时编号，即 `stamp + 1` |
| `i + 6` | 活跃时指向前驱，链尾为 `-1`。释放后的旧前驱允许残留 |

`Represents` 要求完整栈内各借用兼容，压缩后每个活跃根恰好入链一次。新作用域退出时，参考栈直接恢复到进入前的位置。另一边沿实际链头读前驱，在 `-first < loan < first` 时停止，所以正负两个端点本身都释放。

| 定理 | 结论 |
| --- | --- |
| `localBounds`、`noWrap` | 有效根的槽位落在局部表内。小于 2⁶³ 的自然数及其相反数经 64 位有符号编码和解码保持数值 |
| `accessRefines`、`sharedKeeps` | 从对应状态读取槽，构造 RDI、RSI、RDX，按已证指令返回值处理冲突、保持或入链。已有共享借用上的共享请求保留整个原表。零持有编号只检查 |
| `releaseRefines` | 链长不超过局部数。从头沿前驱实际读取，最多弹出这个数目的节点，得到与抽象释放相同的链 |
| `callRestores` | 当进入前的绝对编号都小于 `first`，新取得的编号都不小于 `first`，退出恰好恢复原压缩映射。未要求整块存储逐字恢复 |
| `traceRefines` | 任意已排序的访问和嵌套作用域，从对应状态开始，首错标签或成功状态对应。模型的越界、步数耗尽或不匹配的返回栈均不能充作拒绝 |
| `numberedRefines` | 给定空链头、空标记及 `Numbered` 推导，自动推出上述顺序条件。起始计数可非零，无需预先给出兼容性或各次判定的结果 |

`Numbered` 使用[临时编号](../bootstrap/ir/temporaries.xeno)的实际步长 2³²。计数为 `n` 时，取下一基值前检查 `n × 2³² < 0x7fff_ffff_0000_0000`。携带借用时将非零、低于 2³² 的类型号加到新基值上。非借用的临时值也可推进计数，类型号零不消耗编号。[普通调用](../bootstrap/frontend/calls.xeno)先记下下一次发号的基值，[下标或长度读取](../bootstrap/frontend/expressions.xeno)可用自己的编号短时持有共享借用。窗口先共享检查端点，释放临时借用，再沿用同一编号建立最终共享或独占借用。

## 两个真实输入

[测试程序](../tests/support/loan_chain.xeno)把最后一个表达式写成 `add(&a, both(&mut b,&a,&mut c[..c.len()]), take(b))`。进入时已有七个临时值，退出时累计十七个，三个根位置为 53、64、75。外层共享持有 `a`，内层又共享读取 `a`，同时独占 `b`。计算 `c.len()` 时同根有两次共享读取。端点算完再独占借用 `c`。内层返回后可以移动 `b`，输出为 `42`。只把最后一个实参改成 `take(a)` 时，仍存活的外层借用会阻止移动，首错在字节 439。

[回归](../tests/loan_chain.rs)只在临时打包副本中给两个生产函数改名，接入[观察代码](../tests/support/loan_watch.xeno)，并把判定替换为同一份证书对应的目标文件。观察器在上述表达式记录每次访问的字节、根位置、独占位与持有编号，每次释放记录阈值。每个成功步骤另记录链头、三个标记及活跃前驱。非活跃前驱统一记作 `-1`。拒绝后停止记录。

[Lean 实例](../tests/support/loan_chain.lean)根据编号规则构造该序列，推导两种机器模型结局，再从完整栈生成预期观察值。测试只把解析为 `i64` 的记录加入等式，要求 Lean 用定义等价逐项核对。成功与冲突前缀分别有 117 和 94 项。另以合成的最大低位类型号 `0xffff_ffff` 测试最后一个合法编号和负端点释放，以两次冲突核对实际首错保留。合成类型号仅用于算术边界。

## 复验和架构审查

在 Linux x86-64 仓库根目录，使用独立的构建、程序缓存和临时目录。需要 Rust 种子工具链、Lean、Python、GNU binutils 和 C 编译器。关联回归还需要 Node 与 Z3。

```sh
export RUST_TEST_THREADS=1 LEAN_NUM_THREADS=1
cargo test --offline --locked --test loan_chain
cargo test --offline --locked --test bootstrap_loan --test ownership \
    --test slices --test mut_slices --test vector_slices
cargo test --offline --locked --test selfhost -- toolchain::borrow
```

用统一工具执行 [`bootstrap --replay-core`](bootstrap-replay-core.md) 会直接重放并写出 `LoanChainSpec.lean`，其中包含三条基础和八条通用定理报告。下面的独立脚本还会使用测试输入。

另可用已有自举驱动 `$driver` 与种子 `$seed` 复验[实际链接与重建](../scripts/bootstrap-verified-core.py)。`$work` 指向尚未创建的证据目录。脚本准备的 `LoanSpec.lean` 需继续拼接并单独重放。以下命令覆盖通用证明与固定实例。包含动态观察值的等式由上面的 Cargo 测试生成并检查。

```sh
scripts/bootstrap-verified-core.py "$driver" --loan --seed "$seed" -o "$work"
cat "$work/LoanSpec.lean" proof/LoanChain.lean tests/support/loan_chain.lean > "$work/LoanChain.lean"
echo '#print axioms Borrow.Chain.numberedRefines' >> "$work/LoanChain.lean"
lean -DwarningAsError=true "$work/LoanChain.lean"
```

还可直接复用 [`bootstrap --replay-core`](bootstrap-replay-core.md) 生成的 `LoanSpec.lean`，从上述 `cat` 一行开始。实测 `a315ae7` 对应的证据也能重放通用证明和两种固定实例。

以 `0cd4673` 为基线，用 Lean 4.19.0 核对 11 项公理报告，均只使用 `propext`、`Classical.choice`、`Quot.sound` 中的项。两项专项测试和 45 项关联回归通过。另在 `c2088dc` 的独立快照上加入本专题文件，使用该版机器模型重跑专项测试和 Clippy，均通过。分别改坏正负端点比较、前驱写入或独占符号，测试均捕获错误。另在临时副本改错源码位置、链头、前驱位置、独占符号或拒绝的根，五次 Lean 等式核对均失败。

重建实测中，普通自举工具与种子都匹配到 `loan_action` 的 884 个指令字节，脚本检查六个前端调用点和重建产物一致性。普通版、带受证对象的版本及后者重建的下一代分别通过检查、解释、JIT、直接原生、C 发布和 Wasm 六条路径的正反例。运行结果为 `42`，负例均报告字节 439，构建拒绝时没有发布目标文件。

本轮架构审查把寄存器构造、槽位保持和链遍历留在证明中，测试改为采集真实解析器事件，删去手工模拟整段访问的副本。独立复核核对了源码字节、编号、前驱和首错停止条件。测试依赖本例的布局和位置，它们变化时应重新核对输入及观察值。

## 仍有的前提

模型针对非采集阶段、固定局部表和给定编号片段，源字节是每次请求的标签。它没有证明解析器一定产生这种片段，也未覆盖契约收集或计数器恢复、错误参数的提前释放、首错编码和后续错误恢复。多个语法、类型或所有权错误的报告顺序仍可能不同。逻辑中的内存和步数检查用于排除错误模型结果，生产代码没有新增检查。

沿用[机器码证书](certificates.md)的可信假设。[借用调用](bootstrap-loan-adapter.md)另证明特定片段的寄存器、导入适配器与栈操作。调用方生成、链接装载、向量内存和 Rust 种子仍待证明。调用位置、程序输出和观察值属于有限实测。更一般的所有权、分支与循环结论见[借用和移动](bootstrap-borrow-safety.md)。
