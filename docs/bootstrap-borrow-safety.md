# 调用借用和循环移动检查的独立复核

2027-01-02 在 Linux x86-64 上复核 [V02、V05、V09a 和 V09d](requirements.md)。[五条 Lean 定理](../proof/Borrow.lean)覆盖借用栈、临时编号、分支和循环的局部规则。[跨包回归](../tests/selfhost/toolchain/borrow.rs)用同一组源码核对种子和七包自举工具链。语言规则、生产编译器和默认构建依赖保持不变。

## 哪些行为已受检查

[调用借用](adr/0003-ownership.md)不能保存或返回。在一次调用中，前面的实参已经取得的借用持续到调用结束。[切片](adr/0007-borrowed-slices.md)和[向量窗口](adr/0010-vector-windows.md)都按根绑定检查冲突。即使两个字段不重叠，同一次调用也不能把它们作为同一绑定的两个独占借用。独占形参可以再次借出，求区间端点时可以显式共享读取所有者。

例如，先借用 `p.pair.a`，再在内层调用中共享读取它。内层返回后，外层仍持有第一次借用。第三个实参此时不能独占借用同一根绑定。

```rust
return ops::read(&p.pair.a, ops::read(&p.pair.a, 0, 0), ops::edit(&mut p.pair.a, 1, 0));
```

若外层仍共享借用 `p`，把内层读取和第三个实参的修改都改为独立副本 `q` 的字段，内层返回后即可修改 `q`。下表列出测试中每种时刻允许的访问。A、B 分别是两个根绑定。

| 外层借用 | 内层借用 | 内层调用尚未返回 | 内层调用已返回，外层还在求参 |
| --- | --- | --- | --- |
| 共享 A | 共享 A | 读 A、读写 B | 读 A、读写 B |
| 共享 A | 共享 B | 读 A、读 B | 读 A、读写 B |
| 独占 A | 共享 B | 读 B | 读写 B |

每行选择两个时刻，再分别尝试读 A、写 A、读 B、写 B。测试把 24 个预期各自转成 Lean 的可判定命题和三种跨包程序，覆盖嵌套结构体的数组字段、独占切片形参的重借用和可增长向量的窗口。两个编译器分别接受 42 个程序、拒绝 30 个程序。

[种子所有权检查](../src/frontend/ownership.rs)记录每一笔借用，离开一次调用时把栈截回进入调用前的长度。[自举前端](../bootstrap/frontend/borrows.xeno)为每个根只保存最早仍有效的借用，用正数表示共享、负数表示独占、零表示未借出。只取副本时检查当前状态，不占新槽。读下标、求端点和调用实参有各自的释放点。

| 定理 | 结论和适用条件 | 对应实现 |
| --- | --- | --- |
| `conflictsAgree` | 对任意已满足互斥规则的活跃借用栈和下一次读写请求，压缩到每根一项后的冲突判断与逐项检查完全相同。假设 `Compatible`，不涉及记录错误后继续解析的恢复状态 | 种子的 `access`、`borrow` 和自举的 `access` |
| `temporaryOrder` | 临时计数器满足现有上限，类型号占低 32 位时，上一个编号小于下一基数，新的带类型编号为正且可由有符号 64 位数表示。用于非零类型，空值没有临时编号 | [自举的 next_temp 和 fresh](../bootstrap/ir/temporaries.xeno) |
| `releaseRestores` | 旧借用的绝对编号严格小于作用域起点，新借用的绝对编号不小于起点时，沿占用槽链表释放会准确恢复原先的压缩栈。模型中的 `stamp` 等于绝对编号减一 | 自举的 `release_loans`、[调用结束](../bootstrap/frontend/calls.xeno)与[读取结束](../bootstrap/frontend/expressions.xeno)，以及种子的栈截断 |
| `joinExact` | 对单个所有者，合流得到恰好覆盖两个可达出口的最小保守状态。任一路径可能已移动就保留移动标记，所有可达路径都已赋值才算确定写入。`none` 表示提前返回 | 种子的 `block` 和自举的 [statement](../bootstrap/frontend/statements.xeno)、[restore_path](../bootstrap/frontend/flow.xeno) |
| `loopSafe` | 每条路径都从初始状态单独检查通过，且任一路径可能在重新赋值前读取或移动时，所有回边必须保留可用值。在这些条件下任意有限次回跳并退出都不会移动后再使用 | 种子的 `loop_body`、`record_use`，自举的 `read_owner`、[start_loop_inputs 和 check_loop_inputs](../bootstrap/frontend/flow.xeno) |

循环模型把一条路径投影为一个所有者的读、移动和重新赋值。退出路径包括最后一次求条件或循环体内提前返回。提前返回的分支即使无需保留下一轮的值，分支本身仍可能读取本轮输入。回归把八种分支主体依次放在条件的两侧，含可能零次执行的嵌套循环。16 个程序中 6 个通过、8 个因前一轮可能移动而拒绝、2 个因本轮已移动而拒绝。

## 契约观察的借用期

[种子捕获入口表达式](../src/frontend/expressions.rs)，在后置条件中读取隐藏的局部值。自举的 [entry_value](../bootstrap/frontend/calls.xeno) 分两遍处理后置条件，第一遍采集入口观察，第二遍读取所保存的副本。[写入范围和递减量](../bootstrap/frontend/contracts.xeno)检查完后可以恢复临时计数器。`fresh` 遇到类型号零时直接返回零，不递增计数器。把上述定理用于实现时，假设作用域内编号遵守新旧分界，恢复计数器时没有活跃借用跨越恢复点。证明没有从解析器代码推出这些前提。

例如，`v` 是 `&mut Vec<i64>` 形参时，`vec::get(v, old(vec::len(v)) - 1)` 中的长度在函数入口已经得到，后置条件使用一个整数。去掉 `old`，长度读取发生在外层调用已获得独占借用之后，前端会拒绝。嵌套的只读观察可把外层实参写成显式共享借用 `&v`。

单文件回归同时含有前置条件、写入范围、入口观察、后置条件和递减量。种子与自举工具链均通过总正确性检查，本轮各完成 45 项查询，另用自举解释器核对输出 `42`。分别在五个位置引入冲突时，种子前端和自举验证命令都拒绝并指向同一字节。该契约的自动证明依赖 Z3。

## 执行与拒绝

跨包程序先把结构体按值传给 `ops::snapshot`，再由另外两个参数分别修改原变量的同一数组字段。先写出两次修改前的标记 `A`、`B`，随后打印 `123`，依次代表原快照中的 1、两次修改返回的 2 和 3。后续循环移动向量，按分支重新初始化或取回，再借出独占窗口。完整输出为以下五行。

```text
AB123
A2
C4
D5
5
```

种子和自举工具链的解释器、Liftoff JIT、直接 ELF、独立 Wasm 和优化原生程序均输出相同结果。优化原生程序分别由 GCC 和 Clang 构建。独立 Wasm 通过 [Node 运行器](../scripts/wasm.cjs)实例化，与 JIT 路径共用 V8。

另一项回归对同根的两个不同数组字段独占借用。两套工具的 `run`、`run --jit`、`build`、`build --emit wasm`、`build --release` 和 `verify` 都以状态 1 拒绝，指出第二个借用所在的字节，构建没有留下目标文件。种子的行列和自举的拼接偏移分别对照已知源码。程序有多个错误时首报次序可能不同，例如自举验证器先遇到不支持的输出操作时，会先报告该操作。负例仅使用验证器支持的函数。

## 重放

从仓库根目录运行。使用独立的构建目录、程序缓存和临时目录。实测工具为 Rust 1.99.1、Lean 4.19.0、Node 24.20.0、GCC 15.2.0、Clang 21.1.8 和 Z3 5.5.0。装配自举工具链还需 Python 和 GNU binutils。

```sh
set -eu
lean -DwarningAsError=true proof/Borrow.lean
for compiler in gcc clang; do
    CC="$compiler" cargo test --offline --locked --test selfhost toolchain::borrow
done
cargo test --offline --locked --test ownership --test arrays --test records \
    --test entry_values --test write_ranges --test slices --test mut_slices \
    --test vector_slices --test typed_vectors
```

第一条命令独立重放定理。两轮自举测试各通过 6 项，包含 24 个具体 Lean 判定、88 个跨包检查程序、契约正反例、执行结果和拒绝位置。测试还逐个读取五条定理的 `#print axioms` 输出，使用[仓库的公理检查](../tests/support/axioms.rs)限制依赖。实测仅有 `propext`、`Classical.choice`、`Quot.sound`。最后一条命令通过 99 项原有测试。

## 架构复查与可信范围

复查时保留两种独立的所有权表示，在公开命令与 Lean 模型之间共用预期判定表。项目、编译器装配和隔离执行沿用[原有工具](../tests/selfhost/toolchain.rs)。用临时源码副本分别模拟过早释放外层借用、把确定写入错误合并成并集、跳过按值快照、关闭后置条件的借用检查，回归均能检出。跳过快照时直接 ELF 首行变为 `AB323`。这些修改只用于检查测试的敏感性。

定理由 Lean 内核检查，依赖上面列出的基础公理，不调用 Z3。模型和实现之间有人工对应及有限程序对照。尚待证明的部分包括从任意程序提取全部访问与路径、绑定身份和临时编号的全程维护、槽链表的真实内存读写、分配释放及多数机器代码。[槽链表模型](bootstrap-loan-chain.md)在固定布局和给定编号规则下证明了嵌套释放与完整栈的一致性。[借用判定的指令证明](bootstrap-verified-loan.md)已将兼容栈下的冲突规则接到实际寄存器和返回值。[调用方证明](bootstrap-loan-adapter.md)再向两端延伸，覆盖活跃槽读入后直到判定结果入栈。循环定理仅论证有限轨迹的使用安全，不证明终止。外部 C 实现仍须遵守别名和有效期要求。结论没有扩展到并发或可保存引用。
