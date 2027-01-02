# 读取环境、可执行映像和私有文件

Linux x86-64 的应用可以读取宿主提供的原始字节。种子和自举工具都支持解释执行、直接 ELF 与 C11 应用。参数中的 `&` 允许共享读取，`&mut` 要求独占借用。成功返回 `true`，用完整结果替换输出向量，结果可以为空。返回 `false` 时保留原向量。分配失败等运行时陷阱仍可能中止进程。

| 调用 | 成功条件和结果 |
| --- | --- |
| `env::var(name: &Vec<u8>, out: &mut Vec<u8>) -> bool` | 非空名字不得含 NUL 或 `=`。精确匹配环境项，返回首个等号后的全部字节，去掉末尾 NUL。未设置返回假，设置为空值返回真 |
| `process::image(out: &mut Vec<u8>) -> bool` | 通过固定的 `/proc/self/exe` 读取运行中的宿主可执行文件，返回文件内容。不可访问时返回假 |
| `fs::private_dir(path: &Vec<u8>) -> bool` | 最后一级为目录，属主与有效用户 ID 相同，组和其他用户均无写权限 |
| `fs::read_private(path: &Vec<u8>, out: &mut Vec<u8>) -> bool` | 对同一打开的描述符检查元数据并读取内容。要求普通文件，硬链接计数为 1，属主与有效用户 ID 相同，组和其他用户均无写权限 |

## 示例

下面的小程序接收一个环境变量名，用它的值选择目录，检查目录和其下固定的 `item` 文件，输出文件长度。任何一步失败都返回 `-1`。

```rust
fn main() -> i64 {
    if env::count() != 1 { return -1; }
    let key = env::arg(0);
    let mut path = vec::new(u8);
    if !env::var(&key, &mut path) || !fs::private_dir(&path) {
        return -1;
    }
    let suffix = "/item";
    let mut i = 0;
    while i < text::len(suffix) {
        vec::push(&mut path, u8(text::byte(suffix, i)));
        i = i + 1;
    }
    let mut data = vec::new(u8);
    if !fs::read_private(&path, &mut data) { return -1; }
    return vec::len(&data);
}
```

将源码保存为 `input.xeno`，在支持[本地文件操作](host.md)的目录中运行。

```sh
set -eu
xeno=${XENO:-${CARGO_TARGET_DIR:-target}/debug/xeno}
XENO_EXAMPLE_DIR=$(mktemp -d)
export XENO_EXAMPLE_DIR
printf '\000\377' > "$XENO_EXAMPLE_DIR/item"
chmod 600 "$XENO_EXAMPLE_DIR/item"
"$xeno" run input.xeno -- XENO_EXAMPLE_DIR
chmod 620 "$XENO_EXAMPLE_DIR/item"
"$xeno" run input.xeno -- XENO_EXAMPLE_DIR
```

两次输出依次为 `2`、`-1`。实际的构建工具可以用 `XENO_CACHE_DIR` 选择目录，用当前工具映像区分不同的工具版本。接口本身不设置缓存位置，不校验缓存内容是否对应项目，也不承担缓存失效判断。

## 边界

- 文件路径遵循[路径约定](host.md#路径和发布)。解析的每一级都拒绝符号链接，包括带 `..` 的路径。仅对最终对象检查属主和权限。目录检查允许 `0755`，文件检查允许 `0644`，因此数据仍可能对其他用户可读。调用者负责选择可信父目录、协调并发写入和检查内容。一次目录检查不锁定后续打开的路径。普通 `fs::read` 继续接受可读的共享文件和硬链接。
- 映像读取没有路径参数。普通文件接口仍拒绝通过 `/proc/self/exe` 打开文件。在解释执行时，映像属于运行解释器的进程。在原生执行时，映像属于链接后的应用。动态库、环境、项目输入和进程内存不包含在返回值中。
- 自举解释器先由宿主缓冲结果，再尝试为客体预留整块空间。载入客体的单个结果至多 262,144 字节，实际容量受已用堆和剩余工作量限制。超限返回假，失败的传输也计费。详见[解释器资源边界](bootstrap-interpreter.md#资源边界)。完整的自举工具映像大于这一上限。
- 只运行可信程序。宿主环境应在执行期间保持稳定。直接 ELF 从入口环境数组查找，C 应用和种子解释器通过宿主环境接口查找。外部 C 代码调用 `setenv` 后，新增的变量可能仅在部分路径可见。
- 契约、静态证明、Wasm、JIT、无宿主目标和无应用入口的库不支持这些操作。宿主接口的结果依赖外部状态。当前检查没有证明文件系统、运行时或缓存内容的正确性。

## 复验

[共用行为测试](../tests/support/host_inputs.rs)比较原始字节、空值、缺失、硬链接、符号链接、权限和映像副本。[解释器测试](../tests/bootstrap_interpreter.rs)用真实 ELF 检查容量边界和失败后保留的数据。[两代解释器](../tests/bootstrap_interpreter_stages.rs)分别由直接原生和 C 编译路径生成。

```sh
cargo test --locked --offline --test process --test host --test bootstrap \
    --test bootstrap_interpreter --test bootstrap_interpreter_stages --test runtime_assembler
```

在 `88e1013` 上，从 `f719d0c` 的二代驱动重新打包并编译新驱动，再组装[多包工具链](bootstrap-toolchain.md)。升级结果、从新种子起步的连续三代和保留对象再链接的工具逐字节相同，长度均为 1,646,592 字节，SHA-256 前缀为 `8f257d86716f`。这次复验还分别以种子和自举工具检查四项调用在 JIT、静态验证、Wasm、静态库、共享库和无宿主目标上的拒绝，48 项均未留下产物。
