# WebAssembly 与宿主 JIT

Xeno 对同一个已通过类型和所有权检查的程序提供三种入口。`Program::run` 直接解释执行。`Program::emit_wasm` 使用 `wasm-encoder` 输出标准 Wasm 二进制，编译时无需 Node.js。`Program::run_jit` 将生成的字节交给 Node.js 的 V8 Liftoff 基线编译器。后两者都从带类型 IR 生成指令，不预先运行源程序。

## 运行

```sh
xeno build examples/count.xeno --emit wasm -o count.wasm
node scripts/wasm.cjs count.wasm
xeno run examples/count.xeno --jit
```

两个执行命令都输出 `42` 和换行。也可直接在 Node.js 中加载纯计算模块。

```js
const bytes = require("node:fs").readFileSync("count.wasm");
if (!WebAssembly.validate(bytes)) throw new Error("invalid Wasm");
const mod = new WebAssembly.Module(bytes);
const api = new WebAssembly.Instance(mod).exports;
console.log(api.main() === 42n);
```

下例向标准输入写入三个字节。独立脚本将它们逆序输出为 `cba`，末尾不加换行。

```sh
xeno build examples/bytes.xeno --target wasm -o bytes.wasm
printf abc | node scripts/wasm.cjs bytes.wasm
```

## 导入和导出

模块没有自动执行的启动函数。没有 `main` 的库也能编译，执行入口需要 `main`。单文件中，当参数全部为标量，且返回标量或无值时，函数按源码名称导出。应用项目只导出根入口和需要的诊断全局。[库项目](project-libraries.md)导出根库中签名符合上述限制的 `pub fn` 和需要的诊断全局，依赖与私有函数均留在模块内部。涉及原生 C ABI 的程序一律拒绝生成 Wasm。涉及字符串、向量、借用、定长数组或结构体的签名仅供模块内部调用。名称中的点保留给工具链，Xeno 函数名无法与其冲突。

| 接口 | Wasm 类型 | 约定 |
| --- | --- | --- |
| 导出 `main` | `() -> i64` 或 `() -> ()` | 直接返回整数或无值。脚本和 JIT 将整数输出为十进制并追加换行 |
| 导出标量函数 | `i64`、`i32`、空结果 | JavaScript 对应 `BigInt`、`Number`、`undefined`。布尔量只接受 `i32` 的 0 与 1 |
| 导入 `xeno.read` | `() -> i32` | 读一个字节，流结束返回 −1。模块检查宿主返回值是否在 −1 到 255 之间 |
| 导入 `xeno.write` | `(i32) -> ()` | 原样输出 0 到 255 之间的一个字节。模块在缩窄到 `i32` 前检查范围 |
| 导入 `xeno.write_err` | `(i32) -> i32` | [写入标准错误](error-stream.md)，参数范围同上。返回 1 表示成功，0 表示失败，其他 `i32` 触发陷阱 |
| 可选导出 `xeno.fault` | 可变 `i64` 全局 | 发生检查失败时记录诊断，I/O 期间记录调用位置。宿主应只读 |

只查询数组或含数组字段的结构体大小时，无需引入 GC 类型。实际使用的[定长数组](arrays.md)只在模块内部使用，要求引擎支持 Wasm GC。运行时使用 `i64` 槽，先检查完整的 64 位下标，再转换为引擎索引。更新前用 `array.copy` 保留旧值，使其他绑定不受影响。原生布局常量不能作为 Wasm 数组偏移使用。[切片](slices.md)保留 GC 缓冲区引用、起点和当前长度，从定长数组取得独占切片时，先分离该数组并更新所属变量中的路径，保证此前的按值副本不变。沿切片再次借用时，共享已分离的缓冲区，移动起点并收窄长度。切片参数不导出。

[结构体](records.md)在模块内表示为不可变的 Wasm GC 结构体。更新时沿字段路径生成新结构体，其他值保持共享。构造器先按源码顺序求值，再按声明顺序建值。只使用布局常量无需生成对应 GC 类型。以 Node 24 为运行目标，每个运行时结构体最多 10,000 个字段，超过时生成器给出诊断。

[临时槽](../src/backends/wasm/locals.rs)按 Wasm 类型复用。表达式结束后只在操作数栈上留下结果，内层表达式不能占用外层仍在用的槽。依照 [V8 的目标限制](https://github.com/v8/v8/blob/main/src/wasm/wasm-limits.h)和[局部计数检查](https://github.com/v8/v8/blob/main/src/wasm/function-body-decoder-impl.h)，编译器对超过 1,000 个参数或总共 50,000 个局部槽的函数报错。后者包括参数、源码绑定和最大同时使用的临时量。这些是当前运行目标的限制。

编译器按所有函数体中的实际 I/O 操作选择导入。只写标准输出时仅需 `xeno.write`，只写标准错误时仅需 `xeno.write_err`。十进制格式化、UTF-8 文本输出、集合操作和错误检查均由模块完成。没有 I/O 时不需要任何导入。内存、向量和内部辅助函数均不导出。

## 执行语义

- 所有[整数](integers.md)用 `i64` 槽。窄类型导出入口检查参数范围，无符号 64 位结果可用 `BigInt.asUintN(64, value)` 读取。算术从左到右求值，按操作数宽度和符号检查溢出。除法和取余都检查除零，有符号操作还排除最小负数与 −1 的组合。
- `&&` 和 `||` 生成有结果的条件块。所有返回路径汇入同一个后置条件检查点。每次求值循环条件前都检查不变量，覆盖循环零次执行和最后一次退出。
- `str` 使用私有固定大小的线性内存保存 UTF-8 字节。内部 `i64` 的高 32 位是长度，低 32 位是起始地址。文本和向量索引均先用完整 64 位无符号比较检查上下界，再转换为存储下标。
- 使用向量时要求引擎支持 Wasm GC。向量对象保存长度和可替换的 `i64` 数组。容量取自实际数组长度，满时按 `2n + 1` 扩容并复制元素。借用共享同一个向量对象，移动清空源槽位。作用域正常退出时清空向量局部变量，函数退出时整个调用帧释放。引擎决定无引用对象的回收时机。
- 检查失败会执行 `unreachable` 产生 Wasm 陷阱。此时 `xeno.fault` 的低 8 位是从 1 开始的错误编号，其余高位是从 0 开始的源码 UTF-8 字节偏移。自定义段 `xeno.errors` 以零字节分隔 UTF-8 消息。编号 0 仅携带位置。独立脚本输出字节偏移，Rust JIT 返回可按源码渲染的 `Diagnostic`。成功返回时无需读取该全局。

## JIT 验收与边界

已在 Linux、Node.js 24.20.0 上运行。Rust 宿主通过管道发送模块，按需收发输入和输出，保留出错前的已写字节。它移除子进程的 `NODE_OPTIONS`，固定启用 Liftoff，禁用 Wasm 解释执行、分层优化和延迟编译。缺少 Node.js、参数不受支持、模块无效或编译失败均返回错误，不切换到解释器。独立脚本也能通过支持 `env -S` 的系统直接执行。显式用 `node scripts/wasm.cjs` 调用时采用该进程的 V8 设置。

```sh
node --liftoff --liftoff-only --no-wasm-jitless --no-wasm-lazy-compilation \
  --trace-wasm-compilation-times scripts/wasm.cjs count.wasm
cargo test --test wasm
```

跟踪模式会将编译日志混入标准输出，仅用于核对引擎行为。实测 `count.xeno` 的两个函数和 `bytes.xeno` 的三个函数均记录 `using Liftoff`。[集成测试](../tests/wasm.rs)独立验证并实例化模块，用外部参数调用导出函数，以任意精度整数对照边界值，检查 10 万个向量元素，并对照解释器的陷阱位置和原始字节流。

本次覆盖 V02、V05、V06、V07、V08 及 V09 的动态契约部分。运行时仍信任前端、编码器、宿主 I/O 和 Wasm 引擎。栈深、模块大小、内存和数组上限取决于引擎，资源耗尽不保证具有相同的源码位置。JIT 有启动子进程和逐字节通信成本。这些测试不构成后端语义保持证明或原生性能证据。
