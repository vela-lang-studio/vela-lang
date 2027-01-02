# 从借用规则到自举工具中的判定指令

同一函数决定访问一个根绑定时是否冲突。普通七包工具直接编译[私有函数](../bootstrap/frontend/loan.xeno)。复验时，六份前端通过同一个转发函数进入实际受证的 884 个 AMD64 指令字节。结合链接器的[范围检查](bootstrap-verified-core.md)和[地址计算](bootstrap-verified-address.md)，三处定义共 2,350 字节。

## 判定与证明

[前端访问检查](../bootstrap/frontend/borrows.xeno)读取槽。正数表示共享，负数表示独占，零表示空闲。第二个参数非零代表请求独占。第三个参数 `hold` 非零代表请求保留借用。返回值有三种。

| 条件 | 返回 | 前端随后执行的操作 |
| --- | ---: | --- |
| 已有独占，或已有共享且新请求独占 | -1 | 记录访问位置和借用冲突 |
| 空槽且 `hold` 非零 | 1 | 挂入活动链，写入带符号的编号 |
| 其余情况 | 0 | 保持槽的内容和链表不变 |

[手写证明](../proof/LoanAction.lean)证明函数满足契约。结合对象指令与[机器模型](certificates.md)得到 `Xeno.object_correct`。[另两条定理](../proof/LoanActionSpec.lean)把该结论用于实际输入。

- `Xeno.loanResult` 覆盖任意三个寄存器的 64 位输入。模型执行后保留返回地址和调用者栈，结果等于表中的数学判定。不假设标志一定为零或一。
- `Borrow.loanDecision` 使用[借用栈模型](bootstrap-borrow-safety.md)的冲突等价定理。给定兼容的活动借用栈，第一参数等于该根的压缩槽，第二参数与请求的独占性一致，返回 -1 当且仅当完整栈存在冲突，返回 1 当且仅当需要登记且该根尚无借用。

第二条有明确的输入前提。另有[槽链表证明](bootstrap-loan-chain.md)把它用于给定编号序列的登记、释放和首个冲突判定。[六处实际调用](bootstrap-loan-adapter.md)另从活跃槽读入后的第一条压栈指令证明传参、返回和结果入栈。实际前端对根的选择、读取以及生成这些序列和报告错误的过程仍在证明之外。机器模型、编译器、适配器和具体运行环境的信任边界见[机器码证书说明](certificates.md)。这项结果不证明任意 Xeno 程序都符合所有权规则。

## 独立复验

在 Linux x86-64 仓库根目录运行。`X` 指向已有的自举工具，`TMPDIR` 指向私有临时目录。脚本需要 Python 3、GNU objdump、Lean 4.19.0。若有 Rust 种子，可在脚本命令中增加 `--seed /绝对路径/xeno` 独立核对。

```sh
set -eu
work=$(mktemp -d)
d="$work/evidence"
scripts/bootstrap-verified-core.py "${X:?}" --address --loan -o "$d"
for name in Region Address Loan; do
    lean -DwarningAsError=true "$d/${name}Spec.lean"
done
"$d/xeno" build examples/offline --locked --offline -o "$work/answer"
test "$("$work/answer")" = 42
```

脚本会重放基础证明。循环另外检查每份附加定理。`--loan` 和 `--address` 可以单独使用。普通编译不依赖 Lean 或脚本。

1. [脚本](../scripts/bootstrap-verified-core.py)在新目录中组装项目。只在复验项目中移除六份私有定义，并将同一参数顺序的调用改发给新增的 `loans::decide`。该包只有一份 C 导入。更新并锁定八包依赖后独立编译调用方。
2. 把同一份判定源码加上导出前缀生成 `loan.o`。链接后按函数符号和可执行映射重新核对指令。GNU objdump 独立解码调用方，检查六个直接调用、转发器传递三个参数的完整指令、唯一导入适配器和 `R_X86_64_PLT32` 重定位，并检查每个链接后的实际目标。
3. 用新程序重新组装、编译、出证并链接。要求两代对象、基础证明和程序字节都相同。脚本和重建一致性检查依赖可信源码、工作目录和工具。调用位置核对不是控制流的形式化证明。
4. [替换测试](../tests/bootstrap_verified_core.rs)另把相同的编译器调用方与固定返回 0 或 -1 的错误实现分别链接。对合法的异根访问、冲突的同根访问、重复共享、共享后独占分别检查三款程序的 `check`、`run`、`build --emit wasm`、`build --emit c` 和 `verify`，共 60 次。验证入口故意使用不存在的求解器，区分被前端拒绝和完成前端后抵达求解器。证书前端对子集外切片会更早拒绝，此处只检查第六处静态调用。JIT 共用 Wasm 前端。

```sh
RUST_TEST_THREADS=1 LEAN_NUM_THREADS=1 cargo test --offline --locked \
    --test bootstrap_loan --test bootstrap_verified_core
```

## 结果与成本

在 `e61ed79` 上，普通工具与种子核对相同的 884 字节。复验工具中六处调用都进入 `0x1800`，`0x1815` 调到适配器 `0x18b2a8`，`0x18b2ed` 再调到受证函数 `0x18b980`。这一版复验程序的 SHA-256 为 `61827b7ae5f0627bb26319124722c2222a02ea8bebf8800a43947d4471de00b9`。三个函数共八份公理报告只含 `propext`、`Classical.choice` 和 `Quot.sound`。[边界测试](../tests/bootstrap_loan.rs)覆盖三个参数各七个值的 343 种组合，另有六个错误函数体均产生契约反例。

同一台 i5-14490F 上固定使用改动前 `85430ad` 的七包项目。关闭应用缓存，两个预热轮后轮换三款直接原生工具的执行次序。下表是毫秒中位数，包含进程启动和文件读写，不含证明。每次检查输出一致，构建产物逐字节相同，离线示例均输出 42。

| 工作量 | 每款样本 | 原工具 | 新普通工具 | 含三个受证函数 |
| --- | ---: | ---: | ---: | ---: |
| 构建离线示例 | 51 | 5.16 | 4.92 | 5.00 |
| 检查固定七包项目 | 11 | 559.22 | 553.66 | 561.35 |
| 构建并链接固定七包项目 | 11 | 588.63 | 572.91 | 587.85 |

三函数复验版在最后一项比新普通工具慢约 2.6%。测试时有其他并行任务，结果不区分三个函数各自的成本。
