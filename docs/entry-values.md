# 在后置条件中引用入口值

`old(expression)` 只在 `ensures` 中表示一次函数入口的观察。它使调用者能将返回值和输出参数与调用前的输入联系起来。

[弹出末元素](../examples/verified/take.xeno)给出了两条独立保证。调用方可以推导出向量恰好缩短一个元素，且函数返回原来的末元素。

```rust
fn take(xs: &mut Vec<i64>) -> i64
    requires vec::len(xs) > 0;
    ensures vec::len(xs) == old(vec::len(xs)) - 1;
    ensures result == old(vec::get(&xs, vec::len(&xs) - 1));
{
    return vec::pop(xs);
}
```

## 时序与作用域

1. 从左到右求实参，再依次检查所有 `requires`。若前置失败，跳过全部入口观察和函数体。
2. 按源码顺序求每个 `old` 的内层表达式，保存结果。每次调用都有自己的不可变副本，递归调用之间不会共用。
3. 运行函数体。每个正常返回都检查后置条件，`result` 表示返回值，普通独占借用读取修改后的序列，`old` 读取第一步之后保存的值。

`old` 内部只允许入口可见的参数、常量、纯运算、布局查询和只读观察。可以保存整数、布尔值、不可变文本、[定长数组](arrays.md)或按值结构体。不能保存向量所有者、借用或无值结果，不能嵌套 `old`、调用有副作用的操作或引用 `result`。按值传入的向量允许在 `old(vec::len(&xs))` 中借用，即使之后移动到返回值也安全。入口观察保留值，不延长借用。示例中用两个 `&xs` 将独占参数短暂共享给同时存在的读操作。

每个 `old` 总在入口求值。外层条件 `true || old(vec::get(xs, 0)) == 0` 无法保护一次越界访问。将条件写入 `old` 内部可以使用正常的短路规则。

```rust
ensures result == old(vec::len(xs) == 0 || vec::get(xs, 0) == 0);
```

`old` 在这里是上下文相关的写法。普通函数体中允许同名变量和用户函数。`requires`、`invariant` 和 `decreases` 中没有入口观察语法。

## 验证和产物

[前端](../src/frontend/expressions.rs)为每次观察分配一个紧随形参的隐藏局部槽，不引入可写的用户绑定。解释器、开发 ELF、优化 C 和 Wasm 共用这份顺序。验证器在被调函数的入口和每个调用点分别绑定观察，证明求值安全，再为返回值和独占输出创建新符号。只有已验证的后置条件能把调用前后的值联系起来。对全体候选返回值的规格安全检查同样保留入口观察。

```sh
xeno verify examples/verified/take.xeno --total
xeno run examples/verified/take.xeno
xeno run examples/verified/take.xeno --jit
cargo test --locked --test entry_values
```

该示例输出 `42`。16 条静态查询中有 2 个可满足入口，14 条义务未找到反例。六个[字节序写入函数](bytes.md)均已将等长保证写入公开契约，调用方可证明任意合法偏移写入后的长度等于调用前长度。

结论限于逻辑值及受检 IR。当前[机器码证书](certificates.md)明确拒绝 `old`，[两种单文件自举编译器](bootstrap-old.md)可运行标量和文本入口观察。
