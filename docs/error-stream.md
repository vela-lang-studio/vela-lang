# 在所有执行后端写入标准错误

`io::write_err(byte: i64) -> bool` 把一个字节写到标准错误。可用于要把标准输出留给二进制产物或程序结果的工具。它不需要文件、进程或参数权限。两套编译器都支持解释执行、直接原生、C 发布构建、JIT 和 Wasm。

```rust
fn main() -> i64 {
    if !io::write_err(65) { return 0; }
    if !io::write_err(10) { return 0; }
    return 42;
}
```

成功时标准错误收到 `A` 和换行，标准输出收到 `42` 和换行。调用本身不加换行。类型为 `u8` 的值须显式转换为 `i64`。在写入前检查原始整数，超出 0 到 255 的值会在调用处触发 `byte out of range`，不会先截断。写入成功返回 `true`。宿主报告写入失败时返回 `false`，调用者决定是否中止。结果必须使用。两个流可能分别缓冲，跨流没有显示顺序保证。

## 宿主边界

- [解释器](../src/backends/interpreter/streams.rs)和[直接原生运行时](../src/backends/x86_64/runtime.S)复用各自已有的标准错误写入逻辑。原生工具还可用 [`process::write_stderr`](process.md#写入标准错误) 批量写入。它是宿主接口，Wasm 和 JIT 仍拒绝该操作。
- [C 运行时](../src/backends/c/runtime.h)检查 `fputc` 和 `fflush`。返回值只反映该次调用观察到的写入状态，不能证明持久化。没有改变进程的信号处置。向没有读端的管道写入时，默认 `SIGPIPE` 可使进程在返回前退出。宿主也可能在启动时用 `/dev/null` 代替已关闭的标准描述符。
- [Wasm 接口](wasm.md)按需导入 `xeno.write_err(i32) -> i32`，宿主应返回 1 或 0，其他 `i32` 会触发 `invalid write_err result`。检查作用于实际越过 Wasm 边界的整数，宿主须如实报告写入结果。[Node 运行器](../scripts/wasm.cjs)直接写入标准错误。JIT 的事件帧与应用标准输出仍走原通道。
- 契约、静态验证和无宿主对象仍拒绝这项 I/O。`verify` 拒绝时不会输出 SMT 文件。验证通过的纯函数可由包含 I/O 的外层程序调用，外层程序不因这一点获得证明。

## 重现

在 Linux x86-64 仓库根目录，`XENO` 为有执行权限的新版编译器绝对路径。`TMPDIR` 指向独立构建盘。需要 Node.js、C 编译器及 `/dev/full`。

```sh
set -eu
d=$(mktemp -d)
cat > "$d/message.xeno" <<'XENO'
fn main() -> i64 {
    if !io::write_err(65) { return 0; }
    if !io::write_err(10) { return 0; }
    return 42;
}
XENO
"$XENO" build "$d/message.xeno" -o "$d/native"
"$XENO" build "$d/message.xeno" --release -o "$d/release"
"$XENO" build "$d/message.xeno" --emit wasm -o "$d/send.wasm"
check_stream() {
    "$@" >"$d/out" 2>"$d/err"
    printf '42\n' | cmp - "$d/out"
    printf 'A\n' | cmp - "$d/err"
    "$@" >"$d/out" 2>/dev/full
    printf '0\n' | cmp - "$d/out"
}
check_stream "$XENO" run "$d/message.xeno"
check_stream "$XENO" run "$d/message.xeno" --jit
check_stream "$d/native"
check_stream "$d/release"
check_stream node scripts/wasm.cjs "$d/send.wasm"
```

[命令回归](../tests/selfhost/toolchain/error_stream.rs)覆盖两个编译器、二进制输入输出、写入失败、四个非法整数和诊断位置，也检查类型、契约与无宿主限制。[Wasm 回归](../tests/bootstrap_wasm.rs)在两种生成器上分别测试 0、1、四种非法宿主回复和出错后重入。另见[自举 Wasm 的导入组合及三代复验](bootstrap-wasm.md)。

## 升级

已有 `7109a7f` 及支持相同重建命令的工具可从仓库根目录按[三代重建](bootstrap-rebuild.md)升级。旧编译器先生成新的最小项目驱动，再由新驱动编译使用了 `io::write_err` 的解释器。若只让旧工具执行 `bootstrap -o` 再直接用它编译新七包，会报 `unknown builtin`。

在 `0bcee15` 上交叉核对，由 `7109a7f` 和不含这个内建函数的 `1341d1a` 对应驱动出发，新工具均为 1,622,016 字节，SHA-256 为 `4a74e9fb71e1fd32e3532a30c6bca1aacf99de0b0ca77ad065b0c96424e76187`。两套编译器分别对照 20 个未使用新接口的 Wasm 样例，模块字节不变。原生运行时增加了写入入口，应用缓存按编译器映像隔离。
