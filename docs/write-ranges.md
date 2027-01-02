# 验证函数的写入范围

[报文示例](../examples/verified/write_range.xeno)把长度为 5 的报文分成两个字节的头部、两个字节的载荷和一个结束标记。写入头部后清除载荷，读取头部仍得到 42，标记仍为 255。把调用的结束下标从 4 改成 5，检查器会在标记断言处给出反例。

```sh
xeno verify examples/verified/write_range.xeno --total --emit-smt clear.smt2
z3 clear.smt2
xeno build examples/verified/write_range.xeno --total -o clear
./clear
```

## 约束一次调用

```xeno
fn replace(xs: &mut Vec<i64>, at: i64, value: i64)
    requires 0 <= at && at < vec::len(xs);
    modifies xs[at..at + 1];
    ensures vec::len(xs) == old(vec::len(xs));
    ensures vec::get(xs, at) == value;
{
    vec::set(xs, at, value);
    return;
}
```

- 条款顺序为 `requires`、`modifies`、`ensures`、`decreases`。`modifies` 只在这里有特殊含义。每个 [`&mut Vec<T>`](typed-vectors.md) 或 `&mut [T]` 形参至多一条。省略时允许改变向量内容和长度，或改变切片内的所有元素。切片长度始终固定。
- 两个边界都是入口的纯 `i64` 表达式。可以读取参数的长度或元素，不能使用 `result`、`old` 或有副作用的调用。先证明前置条件，再按源码顺序证明边界表达式安全且 `0 <= first <= end <= len`。即使一次都不写，也要履行入口义务。之后改变元素内容不会重新计算边界。
- 写入下标须满足 `first <= i && i < end`。区间可以为空。写回原值、先修改再恢复都算写入。受限向量禁止执行 `push` 和 `pop`。验证器在实际可达的路径上检查这些规则。
- 允许只读借用。把受限向量或切片转交给另一个独占形参时，必须证明对方声明的范围是本次范围的子集。任何合法空区间都满足包含关系。递归调用还要证明度量下降。
- 调用返回时，验证器保留长度和范围外的所有元素。范围内的元素可以任意改变，除非有已证明的后置条件。例中的最后一条保证被覆盖位置等于 `value`。

切片再次借出时，先把下一级的相对写入范围加上本次借用的起点，再判断是否包含。例如 `modifies a[2..4];` 可把 `&mut a[1..]` 传给声明 `modifies b[1..3];` 的函数。如果下级没有声明范围，则按整个借出的切片判断。[报文示例](../examples/verified/packed_frame.xeno)借出字段后的整个尾部，利用字节库的精确写入范围保留末尾标记。

向量后置条件还要通过独立的求值安全检查。检查时对返回值和每个独占形参的输出取任意合法值，按书写顺序使用前面的条件。因此正文中的 `modifies` 可保证调用方得知长度不变，但在 `ensures` 中访问下标之前，仍需先给出足够的长度条件。示例通过 [`old`](entry-values.md) 保留入口长度。交换两个后置条件会触发下标安全义务。

## 如何证明范围之外的数据不变

[序列模型](heap-proof.md)将向量表示为长度和一元读函数。`vec::set` 只在目标下标返回新值。函数返回与循环归纳时，引入一个任意读函数 `unknown`。对所有以后可能读取的下标 `i`，使用以下规则生成一个新版本。

```text
length_after = length_before
read_after(i) = if first <= i < end then unknown(i) else read_before(i)
```

一个循环头对每个可能改写的绑定只生成一个新版本。所有实际写入仍要逐条证明。循环条件中的调用和嵌套语句同样计入。使用无量词逻辑即可让调用方以后选择任意符号下标。见[设计取舍](adr/0005-write-ranges.md)和[检查实现](../src/verification/frame.rs)。

[报文字段交换](vector-windows.md)把向量的一段作为独占切片转交。验证时把切片区间平移到原向量坐标，再证明包含关系和区间外字节不变。

## 验收与边界

[写入范围测试](../tests/write_ranges.rs)覆盖动态位置、空集、越界、多个独占参数、直接写、循环、递归、转交和六个标准库字节序写入函数。另以长度为 3 的向量穷举十个合法区间，检查 30 种直接写入和 100 种区间转交。65 个成功脚本的 Z3 响应逐条匹配，其余 65 个在写入或转交处被拒绝。报文示例独立重放 4 个可满足入口、88 条未找到反例的义务，解释、JIT、独立 Wasm、直接 ELF、GCC 与 Clang 均输出 42。

`xeno verify`、`build --verified` 和 `--total` 检查范围。[未验证产物的缓存](../tests/total_cli.rs)不能跳过这一步。普通构建和解释执行只做语法、类型、纯度及所有权检查，运行时仍检查正常的访问边界、算术及前后置条件。写入范围自身不生成运行时检查。证明只涉及受检 IR 的逻辑向量，未覆盖分配器、进程资源及通用机器码。
