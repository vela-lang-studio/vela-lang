# 标准库

当前内核随编译器提供下列函数。无返回值的调用是独立语句，值调用的结果必须使用。完整程序见 [bytes.xeno](../examples/bytes.xeno)。

| 调用 | 语义 |
| --- | --- |
| `io::read() -> i64` | 读一个字节，返回 0 到 255，流结束时返回 −1 |
| `io::write(byte: i64)` | 原样输出一个字节，超出 0 到 255 时陷阱 |
| [`io::write_err(byte: i64) -> bool`](error-stream.md) | 写一个原始字节到标准错误，返回写入状态。超出 0 到 255 时陷阱，支持 JIT 和 Wasm |
| `io::print(value)` | 输出 `str` 的 UTF-8 字节或 `i64` 的十进制表示 |
| `io::println(value)` | 同上，并追加换行 |
| `text::len(s: str) -> i64` | UTF-8 字节数，包括嵌入的零字节 |
| `text::byte(s: str, i: i64) -> i64` | 从零开始的字节索引，越界陷阱 |
| `vec::new() -> Vec<i64>` | 新建默认整数向量 |
| `vec::new(T) -> Vec<T>` | 用定宽整数类型名指定元素类型，所有权属于接收方 |
| `vec::len(xs: &Vec<T>) -> i64` | 元素数量 |
| `vec::get(xs: &Vec<T>, i: i64) -> T` | 复制第 i 个元素，越界陷阱 |
| `vec::set(xs: &mut Vec<T>, i: i64, v: T)` | 原地替换第 i 个元素，越界陷阱 |
| `vec::push(xs: &mut Vec<T>, v: T)` | 追加一个元素，允许重新分配内存 |
| `vec::pop(xs: &mut Vec<T>) -> T` | 移除并返回末元素，空向量陷阱 |

`T` 在表中代表 `i8`、`u8`、`i16`、`u16`、`i32`、`u32`、`i64` 或 `u64`。源码写具体类型名。例如 `let mut bytes = vec::new(u8);` 创建一个 `Vec<u8>`，追加一个字节写作 `vec::push(&mut bytes, u8(42));`。构造时确定的类型随所有权移动和调用借用传递。省略类型一律使用 `i64`。参见[整数向量](typed-vectors.md)和[完整示例](../examples/verified/owned_bytes.xeno)。

## 程序参数与本地文件

[`env` 和 `fs`](host.md)使用 `Vec<u8>` 保留原始字节。`env::count()` 和 `env::arg(i)` 忽略程序名。`env::var` 查询原始环境值。`process::image` 读取当前宿主的可执行文件，`fs::private_dir` 与 `fs::read_private` [核对目录与文件的属主和写权限](host-inputs.md)。`fs::read` 和 `fs::list` 只在成功后更新缓冲区。`fs::create` 独占创建文件。`fs::cwd` 和 `fs::mkdir` 处理工作目录和单层目录创建。`fs::lock`、`fs::unlock` 协调访问，`fs::replace` 按预期旧字节替换普通文件。`fs::same_file` 比较已有文件的身份，`fs::publish` [原子发布单个产物](bootstrap-output.md)。Linux x86-64 应用可从解释器、直接 ELF、优化原生路径和[两种自举编译器](bootstrap-driver.md)使用。契约与可移植的 Wasm 子集不包含宿主文件状态。

[子进程](process.md)使用 `process::run` 和 `process::run_quiet` 传递显式工具路径、原始参数和二进制输入。前者继承标准错误，后者在标准错误非空时拒绝接收结果。[`process::run_image`](process-images.md) 接收已链接的受信任原生应用映像和输入，继承标准错误，不传额外参数。[`process::run_files`](process.md#给工具传多份独立文件)按参数顺序传递多份独立的匿名文件。四种调用都等待直接子进程退出。程序权限、环境、等待时间和内存用量由宿主管理。

[`process::write_stderr(bytes: &Vec<u8>) -> bool`](process.md#写入标准错误) 把当前进程的原始字节写入标准错误，保留程序标准输出。空向量成功，错误返回 `false`。进程的信号处置仍然有效。

## 数值与对齐

[数值库](../std/math.xeno)和[内存对齐](../std/mem.xeno)用 Xeno 编写，参数和返回值均为 `i64`。在单文件和项目中直接使用模块名。无需额外依赖或宿主库。完整用例见[对齐一个数据区](../examples/verified/alignment.xeno)。

| 调用 | 结果与调用条件 |
| --- | --- |
| `math::min(a, b)` | 两值中较小者，允许相等 |
| `math::max(a, b)` | 两值中较大者，允许相等 |
| `math::abs(x)` | 绝对值。最小负数的绝对值无法用 `i64` 表示，调用前须排除 |
| `math::clamp(x, low, high)` | 小于下界取下界，大于上界取上界，否则保留原值。要求 `low <= high` |
| `mem::align_up(offset, alignment)` | 大于等于偏移且最接近的对齐值，要求能用 `i64` 表示 |
| `mem::align_down(offset, alignment)` | 小于等于偏移且最接近的对齐值 |

两个对齐函数都要求非负偏移、严格为正且为二的幂的对齐量。向上对齐还要求 `offset <= 9223372036854775807 - (alignment - 1)`。例如把 37 向上对齐至 8 的倍数，需填充 3 字节，结果为 40。这里仅计算字节偏移，不授予内存访问权限。

```sh
xeno verify std/math.xeno --total
xeno verify std/mem.xeno --total
xeno verify examples/verified/alignment.xeno --total
xeno run examples/verified/alignment.xeno
```

验证示例时，前置条件由调用方证明。每个引入的库函数也会单独证明自己的实现和后置条件。示例完成 68 条查询，7 条入口可满足，61 条找不到反例。运行时检查仍然保留。普通程序只带入实际需要的标准库函数，包括它们调用的辅助函数。单独验证上面两份库文件时，每份完整源码各有 24 条查询。

命令行的解释器和 JIT 能定位到标准库源码，验证器的调用前置条件失败会标出用户调用点。独立原生程序和 Wasm 陷阱使用拼接后的字节位置。先按依赖顺序排列用户文件，再按 `std/math.xeno`、`std/mem.xeno`、`std/bytes.xeno` 的固定顺序计算库位置。每份文件末尾为 EOF 单独保留一个位置，前一份库未使用也保留其位置。[单文件自举编译器](bootstrap-stdlib.md)打包相同的三份库，按可达性检查和生成函数体，机器码证书暂不支持外部函数调用。

## 布局常量

`mem::size_of(T)`、`mem::align_of(T)` 和 `mem::offset_of(T, nested.member)` 在类型检查时求值。前两者适用于定宽整数、[定长数组](arrays.md)和[按值结构体](records.md)，后者适用于结构体的字段路径。结果均为 `i64` 字节数，可用于契约。

## 字节序

[字节序库](bytes.md)提供 12 个用 Xeno 编写的向量函数，按大端或小端读取和写入 16、32、64 位无符号整数。允许任意合法偏移。`Vec<i64>` 的每个元素保存一个逻辑字节。读取检查范围和字节值，写入借用可变缓冲区。参见[从磁盘字节序转换到网络字节序](../examples/verified/byte_order.xeno)。

## 文本

`str` 是不可变的 UTF-8 字面量，可按值传递和返回。双引号之间允许 `\\`、`\"`、`\t`、`\r`、`\n` 和 `\0`。多字节字符的单个字节未必能独立解码为字符。字节流不做隐式文本转换。

## 向量与调用借用

```rust
fn append_twice(xs: &mut Vec<i64>, x: i64) {
    vec::push(xs, x);
    vec::push(xs, x);
    return;
}

fn main() -> i64 {
    let mut data = vec::new();
    append_twice(&mut data, 21);
    let moved = data;
    return vec::get(&moved, 0) + vec::get(&moved, 1);
}
```

每个向量有一个所有者。赋给另一个绑定、按值传参或返回时，所有权转移。旧绑定不能继续使用，若为可变绑定，可以用新值重新初始化。离开作用域时释放仍持有的向量，包括提前返回的路径。

`&x` 共享借用，`&mut x` 独占借用。借用参数可以直接转交给下一级调用，或用 `&x` 临时缩小权限。借用不能保存、返回或升级为更强的权限。实参从左往右求值，前一个参数取得的借用保持到当前调用结束。所以 `vec::push(&mut data, vec::get(&data, 0));` 会被拒绝，先读取到一个整数局部变量再追加即可。

分支合流时，只考虑能继续执行的路径。某个向量在任一这类路径中已被移动，后续就必须先重新初始化。循环同时考虑初次进入、回到条件以及从条件退出的状态。检查器对短路运算保守处理右侧可能发生的移动。

用 `&v[lo..hi]` 或 `&mut v[lo..hi]` 将任意整数向量的一段交给切片函数。单次最多 65,536 字节，调用中保持向量长度和元素地址有效。见[向量窗口](vector-windows.md)。

## 紧凑字节

`bytes::load_u16_be(&data[offset..])` 从[切片](slices.md)的前两个字节读取大端整数，`bytes::store_u16_be(&mut data[offset..], value);` 写入同样的两个字节。可将 `16` 换成 `32` 或 `64`，`be` 换成 `le` 即为小端。每种操作只要求长度至少为对应字节数，写入操作还需要独占访问。参见[字节序与写入范围](bytes.md)。
