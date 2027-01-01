# Vela 如何在源码中省去生命周期标记

[研究议题 #3](https://github.com/vela-lang-studio/vela-lang/issues/3) · 2027-01-01 · 设计建议，尚未在 Vela 中验证

**建议先做单线程、整体移动、按根对象借用的小内核。** 保留 `T`、`&T`、`&mut T` 区分所有权和读写权限，源码无需写 `'a`。编译器记录每个引用可能来自哪些对象，在所有可能的后续使用结束前保护这些对象。先支持拥有所有权的返回值，再开放只能指向共享输入的返回值。无法确认安全时拒绝编译。

例如，`pick(&a, &b, flag)` 可以返回其中一个输入的共享引用。结果还要使用时，写入、移走或销毁任一输入都应被拒绝。需要独立副本的调用方可以显式复制。即使某个函数实际只返回第一个参数，首版也保守地保护两个输入。这个代价换来了只看签名即可检查调用方的能力。

## 一手证据及适用范围

### Rust 的省略规则有边界

- [rustc 借用检查器](https://rustc-dev-guide.rust-lang.org/borrow-check.html)在 MIR 控制流图上检查初始化、移动、冲突访问并推断有效区域。[析构规则](https://doc.rust-lang.org/reference/destructors.html)要求对覆盖或退出时仍初始化的值执行析构。移动、借用结束、释放存储是三个不同事件。
- [Rust Reference 的省略规则](https://doc.rust-lang.org/reference/lifetime-elision.html)让单一输入生命周期、方法的引用接收者等情况可以省略标记。普通函数有两个独立引用输入且返回引用时，仅凭这些规则不能确定关联。[向量示例](https://doc.rust-lang.org/book/ch08-01-vectors.html)展示了借用元素期间修改向量的冲突和索引越界的不同处理。
- [Rust 对未定义行为的说明](https://doc.rust-lang.org/reference/behavior-considered-undefined.html)涵盖悬垂、未对齐、别名与数据竞争，也明确指出精确别名规则尚未完全确定。Vela 应逐项说明保障范围，不能由语法相似推导等价性。

本机实测 `rustc 1.99.1 (58cf8f9c3 2026-10-13)`，每行独立以 `rustc --edition=2024 --emit=metadata -o - -` 读取标准输入，只检查编译结果。后两行均追加空的 `fn main() {}`。

| Rust 输入 | 结果 |
|---|---|
| `fn main() { let mut v = vec![1]; let r = &v[0]; v.push(2); assert_eq!(*r, 1); }` | 拒绝，E0502 |
| `fn main() { let mut v = vec![1]; let r = &v[0]; assert_eq!(*r, 1); v.push(2); }` | 通过 |
| `fn pick(a: &str, b: &str, p: bool) -> &str { if p { a } else { b } }` | 拒绝，E0106 |
| `fn pick<'a>(a: &'a str, b: &'a str, p: bool) -> &'a str { if p { a } else { b } }` | 通过 |

### Blood 的实现和目标

按[地图](https://github.com/vela-lang-studio/vela-lang/issues/1)的无标记借用、编译速度、原生与 Wasm 目标，本文选取 [Anomaly 的 Blood v0.0.30](https://github.com/anomalyco/blood/releases/tag/v0.0.30)，固定到 [c28f0905 的项目说明](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/README.md#L20-L32)。同名的 [jkindrix/blood](https://github.com/jkindrix/blood/blob/3ceccbd2d0a57d43bf6d45a197fdc90d553eddf2/README.md#L9-L46)以代际引用在运行时识别已释放的存储，其核心演算的证明范围也不能移用于 Anomaly 的实现。检测陈旧引用本身无法排除两个仍有效的写别名。

- [所有权指南](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/docs/guide/ownership.md#L3-L33)中普通形参默认读借用，`mut` 为独占访问，`move` 转交所有权。返回视图带有来源，还可以用 `from { a, b }` 约束来源上限。Vela 可以独立选择 Rust 式传参语义。
- [规则 3 至 7](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/docs/features/ownership-spec.md#L42-L76)按最后使用和实际修改的路径检查冲突。[函数摘要](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/docs/features/ownership-spec.md#L3-L12)记录返回来源和写入位置，因此只改函数体也可能需要重查调用方。[规则 11 至 16](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/docs/features/ownership-spec.md#L95-L155)覆盖多来源返回、字段和容器内的视图。可保存捕获环境的闭包仍列为设计。
- 源码中能核实[活跃借用及释放点](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/own/live.blood#L3-L16)、[逐基本块检查操作与调用](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/own/check.blood#L95-L149)，以及[同一切片的别名被拒、独立缓冲区可写的成对测试](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/compiler/own/element_ownership_tests.blood#L352-L383)。[项目安全说明](https://github.com/anomalyco/blood/blob/c28f09053cb2fdabfd3bd6ee6aa8222ad3614309/.github/SECURITY.md#L25-L31)明确承认检查器仍会接受部分不安全程序。这里核对了源码和预期，未运行 Blood。

### Move 给出了保守的跨函数算法

[Move 的引用示例](https://move-book.com/move-basics/references/)用普通引用参数表达返回关系，无需命名生命周期。[引用规则](https://move-book.com/reference/primitive-types/references/)禁止在结构体字段保存引用，允许复制可变引用，并在写入前检查独占性。Vela 首版可直接禁止复制可变引用，减少要追踪的状态。

[原 Move 仓库已停止维护](https://github.com/move-language/move/blob/c453c90994cba0af30314fe4134acee57fb20d0c/README.md)，这里引用一份可核对的历史实现。[字节码验证器的 vector_op 和 vector_element_borrow](https://github.com/move-language/move/blob/c453c90994cba0af30314fe4134acee57fb20d0c/language/move-bytecode-verifier/src/reference_safety/abstract_state.rs#L483-L516)把元素接到向量的借用图上，写向量要先检查写权限。[call 和 ret](https://github.com/move-language/move/blob/c453c90994cba0af30314fe4134acee57fb20d0c/language/move-bytecode-verifier/src/reference_safety/abstract_state.rs#L538-L620)把共享返回关联到全部引用输入、可变返回关联到全部可变输入，并在返回前检查栈帧能否销毁。本文未运行 Move，也未把旧实现等同于各现行分支。[原作者论文](https://arxiv.org/abs/2205.05181)给出该模型中无悬垂、只读引用的读取结果稳定和无泄漏的论证。Vela 改变内存模型后需要独立论证。

## Vela 最小规则

下文均为建议。阶段 A 支持按值返回、局部借用和调用期借用。阶段 B 在此基础上支持返回一个共享引用。两阶段都先限定为单线程、同步、直接调用。递归检查类型，禁止把引用藏入字段、容器元素或其他按值返回的结果。暂不允许可变全局量、内部可变性、自定义析构、在安全代码中直接操作裸指针或调用未经封装的外部函数、引用嵌套、捕获借用或挂起时保留借用。未实现的构造给出明确诊断。

### 阶段 A 的局部检查

1. **按值传递。** 按值传递数据时，仅内建纯标量可隐式复制。字符串、向量和复合值按值赋值、传参、返回时整体移动，源位置变为空，重新完整赋值后才能使用。禁止从字段、下标或解引用处移出非复制类型的值。需要抽取元素时由受检的 `remove` 等操作同时修复容器。共享引用的复制只增加持有者，来源保持不变。
2. **根对象。** 每个局部绑定有独立身份，同名遮蔽创建新身份。沿引用追溯到实际存储，字段、索引、切片和迭代项均沿用整个根。不同路径只要来源集合相交就可能冲突。根上有共享借用时允许读，禁止写、独占借用、移动、覆盖和释放。独占借用期间，只有该引用可读写所指对象，不允许从原绑定读写、复制独占引用或另借。首版不把独占引用转存到另一局部。允许把它转借给同步调用，调用期间暂停父引用，返回时恢复。
3. **求值和失效。** 实参从左到右求值，每个引用实参自创建至调用结束保持有效，后续实参也要检查。下标和范围先求值，再核对当前根和长度并形成地址，禁止跨有副作用的求值保留未经保护的地址。赋值右值求完后才覆盖目标。容器的 `push`、`reserve`、`remove`、`clear`、排序和元素替换都需整个容器的独占权，不依赖剩余容量。遍历时一直保持借用，直到迭代器和所有派生引用均不再使用。
4. **控制流。** 在类型化控制流图中显式表示读、写、移动、借用、调用、返回、离开作用域。前向传播确定已初始化的根，合流取交集。对每个引用的可能来源取并集，赋值更新对应持有者。反向传播可能还会读取的持有者，合流取并集，循环含回边迭代到不动点。临时值、参数、拷贝出的别名及返回操作也算使用。按每个操作前后的状态检查冲突，只有全部持有者都不再使用才解除保护。分析遇到未知操作或超出资源上限时报告失败。
5. **释放。** 对每个槽另记是否可能已初始化，合流取并集。确定持有时直接销毁，确定为空时跳过，路径不一致时用边上的清理代码或初始化标志区分。覆盖先销毁仍在位的旧值，正常退出、提前返回、跳出循环和可恢复错误均清理已退出作用域中仍有所有权的值，局部逆声明顺序释放。每个函数以显式 `return 值;` 或 `return;` 退出。先移出返回值，再清理当前帧。任何清理点若仍有外部持有者需要所指存储，都应拒绝。

### 阶段 B 的共享返回

仅开放有共享输入、无独占输入的 `-> &U`。每条返回路径都要证明结果的来源非空，且全部是共享形参指向的对象或其投影。禁止返回局部、临时、按值参数和形参槽自身的地址。调用点将**全部共享实参的根集合求并**传给结果，经过包装函数、分支和局部复制时继续传递。例子中的路径可以跨包，递归调用也按相同签名规则验证。

```text
fn pick(a: &Text, b: &Text, flag: bool) -> &Text {
    if flag { return a; }
    return b;
}

fn demo(a: Text, b: Text, flag: bool) {
    let r = pick(&a, &b, flag);
    take(b);
    read(r);
    return;
}
```

这里 `take` 消耗文本，`read` 读取共享引用。后续的 `read(r);` 使 `r` 在移动时仍活跃，故在 `take(b);` 处拒绝。交换这两行则通过。即使调用方只关心其中一条分支，也不能漏掉另一条可能来源。每个被调用函数必须独立验证，跨包需校验签名、编译规则版本和产物的一致性，未知外部函数不享有此契约。

### 必须保留的运行时检查

| 检查点 | 通过条件及失败行为 |
|---|---|
| 索引、切片和字符串 | 形成地址前检查 `0 ≤ i < len` 或 `0 ≤ lo ≤ hi ≤ len`。若承诺 UTF-8，构造时校验编码，按字节切片还需两端都在码点边界。非法输入在访问前终止。参见 [Rust 字符串边界](https://doc.rust-lang.org/std/primitive.str.html#method.split_at_checked)。 |
| 扩容和分配 | 对目标位宽逐步检查 `len + n`、容量增长、元素数乘元素大小、对齐和地址偏移。所有读写须落在同一有效分配内，已初始化元素恰为前 `len` 个。先成功分配并转交元素再更新元数据，失败不得继续使用空地址。参见 [Vec::try_reserve](https://doc.rust-lang.org/std/vec/struct.Vec.html#method.try_reserve) 和 [切片构造前提](https://doc.rust-lang.org/std/slice/fn.from_raw_parts.html)。 |
| 各执行目标 | 解释、JIT、原生和 Wasm 都执行对象级检查。仅在逐点证明条件恒真后消除检查。[Wasm 线性内存的检查](https://webassembly.org/docs/security/)只限制整段内存，越过容器边界仍可能命中另一个对象。 |

首版可统一让越界、容量溢出和分配失败终止本次执行，禁止带着部分更新继续运行。宿主复用执行器时须回收本次执行的资源。若将来允许恢复，须先满足失败后原对象仍有效或已安全清理的契约。静态检查覆盖的普通借用无需运行时计数器。

### 原生目标的双向 C ABI

Vela 需要同时支持导入和导出 C 符号。按目标平台分别验证符号名、调用约定、参数和返回值的传递、记录大小、对齐及字段偏移。布局相同仍可能有不同的传参规则，参见 [Rust Reference 对类型布局与调用约定的区分](https://doc.rust-lang.org/reference/type-layout.html) 和 [C ABI 说明](https://doc.rust-lang.org/reference/items/external-blocks.html)。以下是 Vela 的边界建议。

- **Vela 调 C。** 在封装中声明读写范围、可否为空、存储保留期限和释放方。只借到调用结束的缓冲区必须全程保持存活，禁止 C 保存、释放或经回调重入冲突访问。需要长期保存时显式复制或使用配套释放函数的所有权转交接口。
- **C 调 Vela。** 导出匹配的 C 头文件和实现，优先用定宽标量、明确布局的记录、指针加长度或不透明句柄。禁止直接暴露 Vela 的向量内部表示和语言级引用。核验长度、空指针约定、对齐和算术溢出后再构造临时借用。指针是否仍有效、真实分配范围和是否存在其他写者必须由外部调用方保证。跨边界释放由分配侧提供对应函数。
- **错误和回调。** 两侧约定显式状态码，禁止异常展开或非局部跳转穿越边界。异步回调必须具备同步、注销和等待在途调用完成的机制，暂未实现时拒绝把局部借用交给它。参见 Rustonomicon 的[异步回调说明](https://doc.rust-lang.org/nomicon/ffi.html#asynchronous-callbacks)和[跨语言展开规则](https://doc.rust-lang.org/nomicon/ffi.html#ffi-and-unwinding)。不遵守契约的原生代码超出安全保证范围。

## 验收矩阵

各行独立，均为 Vela 伪码及预期。表中的语句片段省略外围函数及其末尾的 `return;`，`if` 和 `while` 均作为语句使用。默认 `a`、`b` 为可写的独立文本，`v` 为非空文本向量，`p` 为含两个文本字段的可写记录，`take(T)` 消耗值，`read(&T)` 读取，`edit(&mut T)` 修改，`flag` 为运行时条件，`next()` 在两次返回真后返回假。拒绝用例应在生成可执行产物前报告操作位置、来源位置和冲突原因。通过用例应运行并核对输出与释放次数。

| 范围 | 应通过并运行 | 应在编译时拒绝 |
|---|---|---|
| A 整值移动 | `let t = a; take(t); a = new(); take(a);`，两个值各销毁一次 | `let t = a; take(a);`，源已移动 |
| A 分支与清理 | `if flag { take(a); } a = new(); take(a);`，两种分支均无泄漏或重复释放 | `if flag { take(a); } read(&a);`，有路径未初始化 |
| A 循环 | `while next() { take(a); a = new(); }`，逐轮转移 | `while next() { take(a); }`，回边上已移动 |
| A 共享别名 | `let r = &a; let s = r; read(r); read(s); edit(&mut a);` | `let r = &a; let s = r; read(r); take(a); read(s);`，副本仍活跃 |
| A 独占转借 | `let m = &mut a; edit(m); edit(m); read(&a);` | `let m = &mut a; read(&a); edit(m);`，从原绑定读取 |
| A 同一调用 | `pair(&mut a, &b);` | `pair(&mut a, &a);`，实参重叠 |
| A 分支末次读取 | `let r = &a; if flag { read(r); } else { edit(&mut a); }` | `let r = &a; if flag { edit(&mut a); } read(r);`，合流后仍读 |
| A 字段冲突 | `let r = &p.left; read(r); edit(&mut p.right);` | `let r = &p.left; edit(&mut p.right); read(r);`，整根规则暂时拒绝不相交字段 |
| A 索引与失效 | `let r = &v[0]; read(r); v.push(a);` | `let r = &v[0]; v.push(a); read(r);`，即使预留空间也拒绝。把写操作改为删除、排序、清空、覆盖或移动向量同样拒绝 |
| A 迭代与取出 | `for r in &v { read(r); } take(v.remove(0));` | `for r in &v { v.clear(); read(r); }`，迭代中失效。单独 `take(v[0]);` 也会留下空洞 |
| A 作用域和逃逸 | `fn make() -> Text { let x = new(); return x; }`，调用后消费结果 | `let mut r = &a; if flag { let x = new(); r = &x; } read(r);`，退出后悬垂。把引用放入结构体或向量也拒绝 |
| B 共享返回 | `let r = pick(&a, &b, flag); read(r); take(b);`，两种分支均读对内容 | `let r = pick(&a, &b, flag); take(b); read(r);`，换成移动 `a` 也拒绝 |
| B 包装与返回来源 | `fn id(x: &Text) -> &Text { return x; }`，跨包调用后用完再写 | `fn bad(x: Text) -> &Text { return &x; }`，缺少共享输入。即使增加一个无关的共享输入并经 `id(&x)` 包装，仍因 `x` 将被销毁而拒绝 |
| B 保守拒绝 | `first(&a, &b)` 的结果用完再改 `b` | 即使 `first` 只返回第一个输入，在结果最后读取前改 `b` 也拒绝。返回独占引用暂不支持 |

进入借用检查前，另测拒绝省略分号、无值函数自然落到末尾、以尾表达式隐式返回，以及把 `if` 或 `while` 用作值。提前 `return;` 与 `return x;` 均应执行路径对应的清理，后者不得再次销毁已返回的 `x`。

另设运行时对照，动态输入不能由前端常量折叠。对长度为 2 的向量，索引 1 返回末元素，2 和负索引在访问前失败，范围 `2..2` 为空而 `2..1` 失败。对文本 `"你a"`，字节范围 `0..3` 返回 `"你"`，`0..1` 失败。分别注入容量加法溢出、字节数乘法溢出和分配失败，检查无越界写和后续用户操作。对已支持的每个执行目标，在关闭与开启优化时比较相同的值、错误类别和可观察副作用。

原生互操作另做两组端到端测试。分别让 C 和 Vela 做调用方，独立编译链接，同一组有符号数、浮点数、含填充的结构体和缓冲区往返，比较返回值、字段和写入范围。两侧分别分配并调用提供方的释放函数，确认恰好释放一次。约定长度非零时不允许空指针，检查封装在解引用前返回错误。安全层应拒绝直接导出含借用的容器和把短期借用交给长期回调。不得把不可信的任意地址作为可安全探测的测试输入。

## 安全论证和放宽条件

需要在小步语义中证明三个不变量。每个存活的非复制值只有一个负责销毁的位置。每次访问的对象已初始化、仍存活且地址在合法范围内。任一根上有写权限时，所有其他访问都被排除或暂停。移动转交销毁责任，借用只增加受限的访问权，合流不能丢失可能来源，循环需覆盖所有迭代，调用和返回要保持实参到结果的关系，释放点不能留下仍会被读取的引用。边界检查失败必须在非法访问前停止。以上是证明义务，当前没有 Vela 的形式化证明。

- **先验收 A，再验收 B。** 用短程序枚举移动、借用、覆盖、提前退出和回边，以记录对象身份、存活和访问权限的参考解释器检查已接受程序。任一非法访问、重复释放或后端分歧都应缩成回归用例。有限枚举只能提供测试覆盖。
- **有实际误拒再提高精度。** 先区分可证明不重叠的普通字段，继续保守处理动态下标。再考虑如 Blood 那样推断返回来源子集和写集合。摘要必须纳入模块依赖和缓存失效判定，递归组求不动点。回归测试只改被调函数体，让返回从仅 `a` 变为可能含 `b`，增量和全量检查必须同时拒绝旧调用方。
- **新能力单独论证。** 允许引用进入聚合值之前，要能追踪每个嵌套来源随复制、移动、替换和销毁的变化。可变返回需要证明唯一来源和转借恢复时点。共享可变对象、跨线程访问、异步挂起各自需要额外规则。未经验证的标准库原语、分配器、优化器、目标代码生成及宿主仍属可信边界。单线程测试不能推出并发无数据竞争，也不能证明整个工具链具有 Rust 的全部安全保证。
