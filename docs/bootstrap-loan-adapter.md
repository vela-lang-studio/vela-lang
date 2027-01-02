# 从六个调用点重放借用判定

[自举前端的调用借用](../bootstrap/frontend/borrows.xeno)需要读取活跃槽，再决定冲突、登记还是保持现状。复验构建把六份前端的这一操作转发给相同的 [`loan_action`](../bootstrap/frontend/loan.xeno)。本专题对应 V02、V09、V10、V13 和 V15，把[机器码证书](certificates.md)的结论从三个寄存器扩大到六处实际调用片段，覆盖参数准备、两层转发、受证判定、返回和结果入栈。普通构建和 C 导入限制保持原样。

统一工具的 [`bootstrap --replay-core`](bootstrap-replay-core.md) 已直接从映像提取 `LoanImage.lean` 并在交付前重放 `LoanAdapterSpec.lean`。两者可用下列独立流程产生的 `Image.lean` 和 `Linked.lean` 逐字节对照。

## 独立复现

在 Linux x86-64 的仓库根目录，令 `X` 指向已有的[自举驱动](bootstrap-driver.md)或统一工具。使用私有临时目录、Lean 4.19.0、Python 3 和 GNU objdump。如已保存 `xeno.o`、`xeno`、`loan.o` 和原始 `LoanSpec.lean`，可让 `d` 指向该目录，跳过重建。只有一代时也跳过 `rebuilt` 的提取和比较。原始证明只包含 `Xeno.object_correct`、`Xeno.loanResult`、`Borrow.loanDecision` 三份公理报告。

```sh
set -eu
export LEAN_NUM_THREADS=1
out=$(mktemp -d)
d="$out/evidence"
scripts/bootstrap-verified-core.py "$X" --address --loan -o "$d"
scripts/bootstrap-loan-adapter.py "$d" > "$out/Image.lean"
scripts/bootstrap-loan-adapter.py "$d/rebuilt" > "$out/Rebuilt.lean"
cmp "$out/Image.lean" "$out/Rebuilt.lean"
cat "$d/LoanSpec.lean" proof/PrivateABI.lean proof/LoanAdapter.lean proof/LoanSites.lean \
    "$out/Image.lean" proof/LoanAdapterSpec.lean > "$out/Linked.lean"
lean -DwarningAsError=true "$out/Linked.lean"
```

[复验构建脚本](../scripts/bootstrap-verified-core.py)在私有项目中用 `loans::decide` 转发私有栈参数，通过导入适配器调用 `loan_action`。两代工具分别生成对象。可增加 `--seed` 和种子路径复核链接后的函数。[字节提取脚本](../scripts/bootstrap-loan-adapter.py)从输入对象的一个 `R_X86_64_PLT32` 重定位回查一处转发和六处调用，用两个 `main` 符号的差定位输入节。它逐段比较链接前后的调用方，只容许重定位的四字节位移改变，并核对最终定义与受证对象。生成的 `Image.lean` 只在固定模板中插入地址和字节列表。最后一条 Lean 命令才检查新增的证明。

## 两层转发的保证

[共用调用约定](../proof/PrivateABI.lean)和[借用转发](../proof/LoanAdapter.lean)将栈表示为从 `RSP` 起的一列 64 位字，`RSP` 以字节计。不同调用的 `CALL` 都把实际后继地址入栈。被调函数必须返回该地址。调用模型把未返回、错误返回地址、无效栈槽和错误目标排除在成功结论之外。

| 指令片段 | 栈和寄存器的关系 |
| --- | --- |
| 48 字节的私有转发函数 | 入口栈依次为返回地址、`hold`、`request`、`active` 和任意尾栈。保存旧 `RBP` 后从 `[RBP+32]`、`[RBP+24]`、`[RBP+16]` 读取三参，依次压入，调用后继地址为函数起点加 26 |
| 76 字节的导入适配器 | 向下对齐 `RSP` 至 16 字节，可能露出一个内容未知的字。准备六个槽，按序弹入寄存器。`RDI`、`RSI`、`RDX` 依次为 `active`、`request`、`hold`，其余三个整数参数寄存器为零。后继地址为适配器起点加 74 |
| 884 字节的受证函数 | 入口 `RSP mod 16 = 8`。在真实 `Xeno.text` 上执行 `Xeno.execute`，沿用 `object_correct` 得到返回值、返回地址和剩余栈 |
| 返回到私有调用者 | `linkedCorrect` 保证 `RAX` 是结果，`RBP` 和三参及尾栈不变，`RSP` 比转发函数入口高 8 字节，控制回到原返回地址 |

`Safe` 要求转发函数入口栈按 8 字节对齐，含返回地址、三参和完整尾栈的上端不超过 2⁶⁴，下方至少有 200 字节。临时六槽最深需要 112 字节。叶函数入口最深位于下方 72 字节。`stackLimit` 用已有的机器码前缀定理计入至多 16 个额外字，给出 `72 + 16 × 8 = 200` 的上界。两种对齐情况、任意对齐填充值和任意入口暂存值都在定理范围内。

## 调用者的保证

[LoanSites.lean](../proof/LoanSites.lean)从活跃槽已读入 `RAX` 后的第一个 `PUSH` 开始。设该处 `RSP = sp`，`RBP = sp + 8`。原栈从低到高放着已有的局部结果字、旧帧指针、外层返回地址、`hold`、`exclusive` 和任意尾栈。`SiteSafe` 要求 `sp` 按 8 字节对齐，原栈上端不超过 2⁶⁴，下方有 `48 + 200 = 248` 字节，前 48 字节包括两个局部量、三个参数和返回地址。

[具体定理](../proof/LoanAdapterSpec.lean)以提取数据为输入。`linkedFits` 和 `linkedSites` 检查三段函数、六个互不重叠的调用片段、这些片段内 `E8 rel32` 的有符号位移及 64 位地址范围。固定指令形式与实际字节逐项对应。分支复用 `Xeno.decode` 和 `Xeno.run`，栈槽读写和 `RET` 复用 `Xeno.perform`。

- `linkedInputs` 适用于任意 64 位 `active`、`exclusive`、`hold`。独占标记按整字是否为零归一成 `request`。若 `active` 为负或 `active` 与 `exclusive` 都非零则返回 `-1`。否则若 `active` 为零且 `hold` 非零则返回 `1`，其余返回 `0`。
- `linkedAccess` 另要求已有借用栈满足 `Compatible`，`active` 对应请求根的压缩槽，`exclusive` 非零当且仅当请求独占。于是 `-1` 当且仅当与已有借用冲突，`1` 当且仅当 `hold` 非零且该根尚无借用。此处复用 `Borrow.loanDecision`。
- 两个结论都包括局部栈效果。`E8` 在片段偏移 44，返回到偏移 49。清掉三参并压入结果后，下一条指令在偏移 57，`RSP = sp − 24`，`RBP` 保持不变。新栈依次为结果、`request`、`active` 和完整原栈。更低地址的废弃栈槽不要求恢复旧值。

## 可信假设

这是一组特定指令片段的证明。可信基础包括 Lean 检查器和这些操作数、控制转移与栈字的机器模型。代码须可执行，所需栈空间须已映射且可读写，两者地址有效且彼此分离，运行期间没有外部覆盖。模型只观察返回后的值、控制位置和帧栈，未承诺保存调用者暂存寄存器或标志位。`RBP` 不在受证叶函数的指令寄存器集合内。

Lean 检查给定数据的字节、地址和调用关系。定位这六处代码及其源码身份仍依赖复验项目、脚本、objdump 和可信输入快照。定理假定控制已到达所列入口，没有证明入口可达、全局不存在其他调用、向量读取正确、调用后对借用链的更新或 ELF 装载。[连续借用和释放证明](bootstrap-loan-chain.md)另以手写模型处理槽和链。两项工作都不能推出整套前端或通用 C ABI 正确。

## 复验及架构复查

[专项回归](../tests/loan_adapter.rs)使用 Rust 种子生成受证对象和初始驱动，用驱动组装并链接六份前端，分别执行正确和冲突的[嵌套借用程序](../tests/support/loan_chain.xeno)。前者输出 `42`，后者以状态 1 拒绝第 439 字节的冲突。实际执行只覆盖经过的路径。测试另用 [Lean 反向检查](../tests/support/loan_adapter.lean)核对跳转、局部槽、寄存器、栈清理和地址上下界，还会改动映像副本中的位移、适配器退出指令或受证函数体，要求提取器逐项拒绝。变造副本不会执行。

```sh
export RUST_TEST_THREADS=1 LEAN_NUM_THREADS=1
cargo test --offline --locked --test loan_adapter
cargo clippy --offline --locked --test loan_adapter --no-deps -- -D warnings
```

在 `0f9cee6` 上按上述脚本从已有普通驱动重建，六个 `E8` 指令分别位于 `0x10ca4`、`0x3d237`、`0x9267c`、`0xb9d1d`、`0xece3a`、`0x115cc9`。它们调用 `0x1800` 的转发函数，`0x1815` 调用 `0x189901` 的适配器，`0x189946` 调用 `0x189fd0` 的受证定义。两代的 `Image.lean` 逐字节相同，完整重放用时 20.60 秒。下表的摘要用于识别本次样本。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| `xeno` | 1,618,512 | `2ea24435a5fe3ed83a0f53889b6efbc5ec34345a3903ce6df41e3297d432da17` |
| `loan.o` | 1,480 | `de0fb2f5de1aeaf439d0fd1c5539a488365791234869a7f21e50f67d74007919` |
| `Image.lean` | 5,482 | `135ee10ac4ce722e5a69c600d3158ccb136b82177ce78345a3df25a1fc00bfdb` |

`improve-codebase-architecture` 复查将三层转移归到同一个 `call`，并分开文件提取、调用者栈、转发与具体数据上的定理。复查发现最初的逐槽算术化简让完整重放超过自举工具原有的 30 秒上限。`pushAt` 和 `fixedSlot` 现在先证明减去同一栈起点的合法性，各处只检查固定偏移。读写仍执行原指令模型并保留失败分支。17 份报告的名称、顺序和公理列表与优化前逐字相同。只出现 `propext`、`Classical.choice`、`Quot.sound`，没有新增推理规则或放宽资源限制。

另取 SHA-256 为 `c58ced92263a5cf6089ae48f76397d5f59a7546d1b5569aa0dacf2d700cdf66d` 的重建工具。转发地址已移至 `0x181f`，适配器和受证定义分别在 `0x18a27f`、`0x18a950`。该工具两代提取数据也一致。固定其 `LoanSpec.lean` 与 `Image.lean`，只替换下表中提交的两份证明体，通过 `lean -DwarningAsError=true --stdin` 交错检查。沿用工具的 30 秒时限和文件输出上限。并行负载会改变耗时，此处只记录本轮样本。

| 次序 | 调用方证明 | 结果 |
| --- | --- | --- |
| 1 | `61a80a3` | 30 秒超时，退出 124 |
| 2 | `0f9cee6` | 20.39 秒通过 |
| 3 | `0f9cee6` | 21.62 秒通过 |
| 4 | `61a80a3` | 28.79 秒通过 |
