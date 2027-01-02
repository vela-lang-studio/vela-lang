# Xeno 自举 JIT

[`io::write_err`](error-stream.md) 经 `xeno.write_err` 导入写到引擎进程的标准错误，返回宿主写入状态。该字节不写入标准输出事件帧。发生在不同流上的输出没有跨流显示顺序保证。

[适配器](../bootstrap/backends/jit/adapter.xeno)接收[自举 Wasm 生成器](bootstrap-wasm.md)的模块字节，调用 Node.js 的 V8 Liftoff 执行。它与[种子 JIT](wasm.md)共用[运行器](../scripts/wasm.cjs)。引擎不存在、编译失败或响应损坏都会报错，不切换到解释器。

## 统一命令

[多包自举驱动](bootstrap-toolchain.md)支持 `run --jit`。它从同一次受检函数遍历取得入口位置和读取导入标记。没有读取导入时，不等待标准输入。传 `--node /absolute/path/to/node` 可以指定引擎，省略时仅固定命令 `node` 通过 `/usr/bin/env` 查找。显式传入相对程序名、含等号的路径或用户程序参数会失败。

## 组合方式

- 编译一次。调用 `compile_wasm_with_entry(input, &mut entry)`，传入源码或项目帧和空的 `Vec<i64>`。返回值是完整的 Wasm 模块，每个元素存放一个字节。生成器从同一次检查的声明表取出根包 `main` 标识符的字节位置，追加到 `entry`。没有入口时追加 `-1`，模块仍可独立使用，JIT 拒绝运行。
- 传递宿主资源。将 [JIT 源码清单](../bootstrap/backends/jit/sources)与驱动组装，嵌入版本对应的运行器全文作为 `str`。适配器通过 `-e` 传给 Node，不从用户项目目录读取脚本。只能传入受信任的运行器和可执行文件。Node 路径采用绝对路径字节，禁止 NUL 和等号。Linux 宿主用 `/usr/bin/env -u NODE_OPTIONS` 去掉继承的启动选项。
- 调用 `jit_run(&node, runner, &module, vec::get(&entry, 0), &input, &mut output, &mut message)`。除模块和脚本外，各字节缓冲均为 `Vec<u8>`。输出和消息追加到调用方提供的空缓冲区。返回的 `jit_status.kind` 为 0 表示成功，1 表示源码陷阱，2 表示宿主或引擎错误。仅在陷阱时使用 `position`，它位于前端拼接各包源码后的坐标系中。调用方须先检查状态再报告成功。

## 输入、输出和错误

`process::run` 一次提交全部输入并在子进程退出后取得输出，子进程继承标准错误。此路径需要有限的输入，不能在运行中显示提示并等待用户输入。种子仍用 `xeno-pipe` 按需交互。两种路径都将整数返回值按十进制输出并换行。

`xeno-buffer` 请求以小端 `u32` 模块长度开头，随后是模块和用户输入原始字节。运行器每次读取一个字节，在输入耗尽后每次返回 `-1`。响应中每个事件含小端 `u16` 编号和小端 `u32` 源码位置。

| 事件 | 约定 |
| --- | --- |
| 0 到 255 | 一个输出字节。显式写入使用调用位置，自动打印返回值使用入口位置 |
| 256 | 仅交互模式请求输入，批处理模式拒绝 |
| 257 | 源码陷阱，后接非空消息，进程退出码为 1 |
| 258 | 成功结束，位置为零，无后续数据，进程退出码为 0 |
| 259 | 引擎错误，后接非空消息，进程退出码为 1 |

适配器先检查完整的结束事件和退出状态再发布输出。程序陷阱保留先前已写的字节。错误帧、信号、启动失败或异常退出无法伪装成成功。批处理返回纯输出字节，调用方之后写文件失败时无法还原对应的单字节写入位置。

## 复验

在有 Node.js、系统 C 编译器和 Clang 的 Linux x86-64 主机上从仓库根目录执行。

```sh
cargo test --release --offline --locked --test bootstrap_jit --test bootstrap_jit_stages --test wasm
CC=clang cargo test --release --offline --locked --test bootstrap_jit_stages
```

[适配器回归](../tests/bootstrap_jit.rs)覆盖 65,537 字节的反转、重复 EOF、子进程选项、缺失引擎、信号、参数过长、损坏的协议、项目入口和依赖内陷阱。[跨代复验](../tests/bootstrap_jit_stages.rs)分别用直接原生和 C 路径重建第二代编译器，再编译含适配器和 Wasm 生成器的[测试驱动](../tests/bootstrap_jit/driver.xeno)。用禁用工具搜索的 `PATH` 实际运行，核对正常结果、二进制流以及写入后的后置条件失败。

以下命令单独检查引擎编译日志。跟踪输出会混入标准输出，不能在事件协议中开启。

```sh
cargo build --release --offline --locked
work=$(mktemp -d)
scripts/bootstrap-native-source.py --wasm > "$work/compiler.xeno"
"${CARGO_TARGET_DIR:-target}/release/xeno" build "$work/compiler.xeno" -o "$work/compiler"
PATH=/nonexistent "$work/compiler" < examples/count.xeno > "$work/count.wasm"
env -u NODE_OPTIONS node --liftoff --liftoff-only --no-wasm-jitless \
  --no-wasm-lazy-compilation --trace-wasm-compilation-times \
  scripts/wasm.cjs "$work/count.wasm"
```

在 Node.js 24.20.0 上实测两个函数均显示 `using Liftoff`，程序输出 42。复查将进程启动与响应校验分开，保持 Wasm 生成器独立于引擎、宿主路径和进程接口。覆盖 V05、V06、V07、V10、V16 至 V18 和 V09 的运行时契约。内存用量包含整份输入、每个输出字节六字节的事件流及最终输出，受宿主与引擎资源限制。仍需信任编译器、运行器、系统工具与 V8。跨代结果一致不构成机器码正确性证明。
