# 运行已链接的原生测试映像

Linux x86-64 应用可以把刚完成静态链接的受信任测试程序交给宿主运行。调用者无需在工作目录或临时目录发布可执行文件。此接口与[按路径运行工具](process.md)共用输入输出、等待和错误约定。

```rust
process::run_image(image: &Vec<u8>, input: &Vec<u8>, output: &mut Vec<u8>) -> i64
```

## 执行契约

- `image` 是已完成链接的原生 ELF 应用。空向量、脚本、短于 ELF64 文件头的输入和缺少当前小端 ELF64 标识的输入返回 `-8`。其余格式和可执行性由宿主装载器判断。调用者负责确保来源、程序、环境和动态库可信。格式检查不证明程序安全。
- 子程序只收到 `argv[0] = xeno-test`，因此 Xeno 的 `env::count()` 返回零。标准输入是 `input` 的全部字节，读完返回 EOF。工作目录、环境、标准错误和可继承的描述符沿用父进程。
- 正常退出返回退出码，包括真实的 `127`。因信号终止返回 `256 + 信号编号`。这两种情况均以捕获的标准输出替换 `output`。启动或采集失败返回负错误码，保留原向量内容。调用方应分别判断子程序状态和输出。Xeno 的整数返回值按应用约定打印。
- 两个输入取得共享借用，输出必须独占。子程序具有宿主权限，可产生外部副作用。当前没有超时、输出上限或隔离环境。只等待直接子进程。未对宿主调用或运行中的程序提供形式化证明。

## 实现与限制

[种子解释器](../src/backends/interpreter/process.rs)通过 Linux 匿名内存文件与 Rust 的进程接口运行映像，需要能访问 `/proc/self/fd`。[直接原生运行时](../src/backends/x86_64/runtime.S)和 [C 适配](../src/backends/c/process.h)使用同一套描述符重定向及启动报告逻辑，映像走 `execveat`。宿主禁止执行匿名映像时返回错误，不改用磁盘路径。三个调用的输入输出都是批处理，峰值内存包含映像、输入和捕获结果。

[自举解释器](../bootstrap/backends/interpreter/host.xeno)在宿主操作成功后才更新客体向量。[自举原生后端](../bootstrap/backends/x86_64/builtins.xeno)按模块与成员共同选择入口，未映射的宿主操作带调用位置报错。自举 C 发射器复用同一份 C 适配。当前不增加跨平台目标或命令行选项。

不含应用入口的库、无宿主目标、契约、静态验证、Wasm 和 JIT 拒绝运行映像。应用目标文件可以稍后链接。即使某个程序没有调用带宿主操作的函数，验证器也必须拒绝为该程序出具证明。

## 复验

以下命令从仓库根目录执行。使用已设置的 `CARGO_TARGET_DIR`、`TMPDIR` 和 `XENO_CACHE_DIR`，以及已安装的 Python 3、GNU binutils、GCC、Clang、Node、Z3 和 Lean。

```sh
cargo test --release --locked --offline --test process --test bootstrap --test bootstrap_object \
    --test bootstrap_interpreter --test bootstrap_jit --test bootstrap_wasm --test bootstrap_verify \
    --test runtime_assembler --test packaging --test selfhost
CC=clang cargo test --release --locked --offline --test process
CC=clang cargo test --release --locked --offline --test bootstrap both_compilers_run_explicit
export XENO="$CARGO_TARGET_DIR/release/xeno"
CC=gcc scripts/bootstrap-native.sh --cross
CC=clang scripts/bootstrap-native.sh --cross
scripts/bootstrap-driver.sh
```

[嵌入式宿主复验](../tests/support/embedded_image.py)在进程启动后关闭标准描述符，绕过 Rust 程序启动时可能进行的自动补全。原实现中，匿名映像一旦取得编号 0 或 1 就会被子进程的标准流重定向覆盖。修复后，种子解释器仅在映像占用标准描述符时把它复制到编号至少为 3 且执行时关闭的描述符。复测八种关闭组合都得到相同的客体输出与状态。

```sh
cargo build --release --locked --offline --lib
python3 tests/support/embedded_image.py "$CARGO_TARGET_DIR/release"
```

[公共行为测试](../tests/support/process.rs)从种子和两条二代路径复验脚本拒绝、截断输入、真实退出码、信号、原始字节、八种标准流关闭组合与描述符耗尽。另用[同一测试程序](../tests/support/linked_image.rs)对照种子解释器和分别经 PIE、固定地址和静态链接的[自举应用对象](../tests/bootstrap_object.rs)。[变异测试](../tests/bootstrap/host.rs)只在打包前端增加宿主调用，验证后端拒绝未知名称和跨模块同名调用。

运行时栈帧变化后，[汇编回归](../tests/runtime_assembler.rs)改为按帧名选择变异行，保留长消息、可选导出和对象与非对象两种条件的 GNU 字节对照。在 `d76339a` 上，直接 ELF 编译器第二、三代逐字节一致，原生驱动第二至第四代也一致。该证据覆盖编译器及宿主调用，项目测试命令的整体行为需在驱动中另验。
