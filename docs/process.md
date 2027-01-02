# Linux x86-64 宿主进程

`process::run` 和 `process::run_quiet` 接收程序路径、参数和二进制输入。[`process::run_image`](process-images.md) 接收刚链接好的受信任原生映像和二进制输入。[`process::run_files`](#给工具传多份独立文件)按顺序传递若干匿名文件。四种调用都等待一个直接子进程结束。种子解释器、[自举解释器](bootstrap-interpreter.md)、直接 ELF、C 应用及两条二代编译路径支持这四种调用。带 `main` 的应用对象可以稍后链接。

```rust
process::run(argv: &Vec<u8>, input: &Vec<u8>, output: &mut Vec<u8>) -> i64
process::run_quiet(argv: &Vec<u8>, input: &Vec<u8>, output: &mut Vec<u8>) -> i64
process::run_image(image: &Vec<u8>, input: &Vec<u8>, output: &mut Vec<u8>) -> i64
```

`argv` 是一串原始参数字节，每项后面都有 NUL。第一项同时是可执行文件路径和 `argv[0]`，必须含 `/`，例如 `/opt/bin/z3` 或 `./tool`。其余参数可以为空、含空格或非 UTF-8 字节。没有命令行拆词、变量展开或 `PATH` 查找。直接指定受信任的工具及参数，避免将不可信输入拼成解释器命令。工具读标准输入，标准输出交给 `output`。

| 返回值 | 含义 | 调用后的 `output` |
| --- | --- | --- |
| `0..255` | 直接子进程的退出码，包括真实的 `127` | 替换为全部标准输出，可能为空 |
| `256 + 信号编号` | 被信号终止，例如 SIGPIPE 对应 `269` | 替换为终止前捕获的标准输出 |
| `-4095..-1` | 负 errno，例如参数编码无效 `-22`、路径不存在 `-2`、无执行权限 `-13`、格式错误 `-8`、描述符耗尽 `-24` | 保留旧值 |
| `-4096` | `run_quiet` 在等待结束后发现标准错误文件非空 | 保留旧值 |

`run`、`run_files` 与 `run_image` 继承当前进程的标准错误。`run_quiet` 另行捕获标准错误并检查长度，即使只有一个零字节也会失败。启动错误优先保留原始 errno。验证工具调用者应同时检查返回值恰为 `0` 和标准输出的完整内容。正常退出不证明求解成功。

## 给工具传多份独立文件

```rust
process::run_files(argv: &Vec<u8>, files: &Vec<u8>, output: &mut Vec<u8>) -> i64
```

应用需要把内存里的多份文件与现有路径交错传给同一个工具时，可以用这个入口。例如，链接器根据对象、归档和启动文件出现的顺序决定符号来源，提前合并一段对象可能改变结果。

- `argv` 的第一个参数仍是含 `/` 的非空程序路径。以后每个空参数依次替换为一份匿名文件的路径。普通参数原样传递。需要传字面空参数时使用 `run`。
- `files` 依次存放每份文件的八字节小端无符号长度和对应的原始字节。零长度文件有效。参数和文件数量必须相同。长度缺失、长度超出剩余字节或多出字节时，参数错误返回 `-22`，不启动子进程，保留原有输出。
- 子进程的标准输入为空。返回值与输出替换规则同 `run`。准备文件时也可能因描述符不足等宿主错误失败。成功启动后，某个工具无法读取文件是该工具自身的执行错误。

下面的 Xeno 程序向 `/bin/cat` 传两份各一字节的文件，顺序为 `4`、`2`。它检查原始输出再返回两个数字组成的整数。

```rust
fn main() -> i64 {
    let mut argv = vec::new(u8);
    let args = "/bin/cat\0\0\0";
    let mut i = 0;
    while i < text::len(args) {
        vec::push(&mut argv, u8(text::byte(args, i)));
        i = i + 1;
    }
    let mut files = vec::new(u8);
    let mut n = 0;
    while n < 2 {
        vec::push(&mut files, u8(1));
        while vec::len(&files) < 9 * n + 8 {
            vec::push(&mut files, u8(0));
        }
        vec::push(&mut files, u8(text::byte("42", n)));
        n = n + 1;
    }
    let mut output = vec::new(u8);
    assert process::run_files(&argv, &files, &mut output) == 0;
    assert vec::len(&output) == 2;
    let a = i64(vec::get(&output, 0)) - 48;
    let b = i64(vec::get(&output, 1)) - 48;
    return a * 10 + b;
}
```

Linux 实现为每份输入创建匿名内存文件，写完后封住写入、缩短与扩展。子进程收到 `/proc/<父进程号>/fd/<文件描述符>`，需要有读取该路径的权限。匿名文件描述符本身随 `exec` 关闭，父进程保留自己的副本到直接子进程结束。工具须在返回前读完全部输入，不能保存路径供下一次调用使用。文件内容封住后，工具本身仍须可信。这个接口不提供文件扩展名或沙箱。

## 写入标准错误

```rust
process::write_stderr(bytes: &Vec<u8>) -> bool
```

如需在 JIT 和 Wasm 中输出单个字节，可使用 [`io::write_err`](error-stream.md)。

当前进程可以把工具报告写入标准错误，保留标准输出供程序使用。调用共享借用输入向量，按原样写出每个字节，包括零字节和非 UTF-8 数据。调用者自行添加换行。空向量直接成功。该操作不启动子进程。

返回 `true` 表示写入全部完成。写入中断会重试，短写会继续。写入报告错误或无法继续时返回 `false`，先前已经送出的字节仍可能可见。关闭的描述符、只读文件和 `/dev/full` 可以触发失败。宿主在程序启动时可能把缺失的标准描述符重新打开到 `/dev/null`，写入该设备会成功。

调用保持进程的信号处置。管道读端关闭后，默认的 `SIGPIPE` 可能直接终止程序，调用来不及返回。忽略该信号时写入方可以收到错误并返回 `false`。实测种子命令的 Rust 启动代码忽略此信号，直接 ELF 和 C 应用继承启动方的设置。

种子和自举的解释器、直接 ELF、C 应用支持该调用。契约、静态验证、Wasm、JIT、无宿主目标和不含应用入口的库均不支持。标准错误独立于 JIT 的引擎通信协议。

[跨后端测试](../tests/support/process.rs)对照空缓冲、65,538 字节原始输出、只读和写满的通道、关闭的描述符、管道读端关闭与两种信号设置。[自举解释器测试](../tests/bootstrap_interpreter.rs)另行核对两个流的实际字节。Rust 的标准错误封装会把无效描述符视作成功，种子解释器因此直接检查宿主写入结果。直接 ELF 和 C 路径复用原有的完整写入循环。

```sh
cargo test --release --locked --offline --test process standard_error
cargo test --release --locked --offline --test bootstrap both_compilers_run_explicit
cargo test --release --locked --offline --test bootstrap_interpreter guest_standard_error
```

## 按路径启动工具的示例

按原始参数执行显式路径的受信任工具。将下面程序保存为 `probe.xeno`。

```rust
fn main() {
    let mut args = vec::new(u8);
    let mut i = 0;
    while i < env::count() {
        let part = env::arg(i);
        let mut j = 0;
        while j < vec::len(&part) {
            vec::push(&mut args, vec::get(&part, j));
            j = j + 1;
        }
        vec::push(&mut args, u8(0));
        i = i + 1;
    }
    let mut input = vec::new(u8);
    let mut b = io::read();
    while b >= 0 {
        vec::push(&mut input, u8(b));
        b = io::read();
    }
    let mut output = vec::new(u8);
    let code = process::run_quiet(&args, &input, &mut output);
    assert code == 0;
    i = 0;
    while i < vec::len(&output) {
        io::write(i64(vec::get(&output, i)));
        i = i + 1;
    }
    return;
}
```

以下命令由测试环境选定工具路径。Xeno 程序本身只收到已选定的路径和独立参数。

```sh
set -eu
xeno build probe.xeno -o probe
printf '(assert false)\n(check-sat)\n' | ./probe "$(command -v z3)" -in -smt2
printf 'example (x : Nat) : x = x := by rfl\n#eval (6 * 7 : Nat)\n' | ./probe "$(command -v lean)" --stdin
```

两次分别输出 `unsat` 和 `42`。本页的测试程序用断言检查工具状态。产品调用方可以保留具体负值、退出码和信号，按工具协议进一步检查结果。

## 权限、生命周期和限制

- `process` 是内建模块名。种子和 Xeno 的包清单、锁文件与多包输入都禁止包名遮蔽。普通函数、局部变量及 C 符号可以继续使用 `process`。
- 两个输入取得共享借用，第三项取得独占借用。前端按同一调用内的借用检查拒绝重叠访问、移动后使用和非 `u8` 元素。契约不能执行子进程。静态验证、Wasm、JIT、无宿主目标和不含应用入口的库发射拒绝此能力。单独检查库源码仍可做类型检查，调用是否可用取决于最终目标。
- 子程序继承工作目录、环境和有效的非 `FD_CLOEXEC` 描述符。目录锁、暂存文件和启动报告描述符随 [execve](https://man7.org/linux/man-pages/man2/execve.2.html) 关闭。启动前恢复 SIGPIPE 的默认处置。关闭标准描述符时，输入输出仍重新绑定。Rust 启动代码可能先为缺失的标准描述符补上空设备。
- 使用 Linux [匿名内存文件](https://man7.org/linux/man-pages/man2/memfd_create.2.html) 暂存输入输出，允许工具先完整写出结果再读取输入。它们可寻址，适合批处理。`run_quiet` 检查结束时标准错误文件的长度。工具须可信，不能自行清空捕获文件或留下仍在写入的后代进程。等待只针对直接子进程。当前没有交互管道、超时、输出配额或取消。调用大输入和大输出会占用内存，向量分配失败仍沿用运行时陷阱。
- 这是带有当前进程权限的本地程序执行接口。路径按系统规则解析，允许符号链接及带解释器声明的脚本。工具路径、程序、动态库、环境和调用方主动继承的文件均属于信任边界。嵌入解释器的调用方只能执行可信程序。外部工具更改宿主状态、并发替换描述符、自定义信号处理和目标代码内的恶意行为均不在保证范围内。

## 实现与复查

[种子前端](../src/frontend/builtins.rs) 使用 `HostOp::ProcessRun` 记录路径、严格路径、匿名文件参数或映像模式，调用者只见向量类型与状态值。[自举前端](../bootstrap/frontend/modules.xeno) 集中判断宿主模块，两种自举发射器共用入口资格与[参数检查](../bootstrap/frontend/calls.xeno)。从命令行启动宿主工具与为程序生成目标平台代码属于不同职责。系统调用号和平台 ABI 均留在 Linux x86-64 适配层内，未增加交叉编译选项。

[解释器](../src/backends/interpreter/process.rs) 使用安全 Rust 文件和进程接口。[C 适配](../src/backends/c/process.h) 只在调用进程操作时引入，使用已有 `xeno_rt_` 内部命名空间，自举 C 文件仍用 `-I src/backends/c` 编译。[直接运行时](../src/backends/x86_64/runtime.S) 共用文件和终端的短写重试与向量读取循环。C 与直接运行时把启动错误写入设置了 close-on-exec 的独立管道。子程序启动后管道写端关闭，父进程可区分启动失败与退出码 127。重新绑定到同一编号时会显式清除关闭标记，避开 [dup2](https://man7.org/linux/man-pages/man2/dup.2.html) 在相同编号上保留标记的行为。三种模式均在采集成功后才替换旧向量。

## 复验证据

基线为 `eb1f3de`，实现为 `b0741a8`，额外测试为 `2bf46a7`。[同一组公开行为测试](../tests/support/process.rs) 由[种子](../tests/process.rs)和[二代编译器](../tests/bootstrap/host.rs)复用，覆盖非 UTF-8 及空参数、环境、八种标准描述符关闭组合、显式继承与关闭、描述符耗尽后的锁和读取、退出状态与信号。另测 256 KiB 先写后读以及同等大小的二进制标准错误。[应用对象](../tests/bootstrap_object.rs) 仅引用 `process` 也能在 PIE、非 PIE 和静态链接后继承环境。

```sh
set -eu
for CC in gcc clang
do
    export CC
    cargo test --locked --offline --test process --test host --test bootstrap \
        --test bootstrap_object --test bootstrap_library --test bootstrap_project \
        --test bootstrap_lock --test bootstrap_verify --test project
    XENO="$CARGO_TARGET_DIR/debug/xeno" scripts/bootstrap-native.sh --cross
done
XENO="$CARGO_TARGET_DIR/debug/xeno" scripts/bootstrap-driver.sh
```

在 `b0741a8` 使用 GCC 15.2 和 Clang 21.1 分别跑过上述九组测试，随后重跑新增的 C 名称兼容和资源耗尽用例。驱动第二、三、四代 SHA-256 相同，前缀为 `f090386ffde2`。直接原生与 C 交叉重建结果一致。

升级时用旧版源码和旧运行时打包出旧二代，再以旧二代编译新版打包源码。直接编译时清空工具搜索路径，C 路径对新源码使用新目录的运行时头。过渡代再编译两轮，逐字节比较最后两代。运行时汇编变化仍需在初始打包时重新组装。下表列出本次相同的 SHA-256 前缀，后续移动源码会改变编译器字节。

| 比较项 | 连续两代 |
| --- | --- |
| 直接 ELF | `4fb418de346e` |
| C 源码 | `d765119bdb50` |
| GCC 生成的编译器 | `8021d81302b6` |
| Clang 生成的编译器 | `dfedfff39483` |

将[示例契约](../proof/examples/successor.xeno)交给新版二代验证器生成查询，由上述 `probe.xeno` 调用 Z3 5.5.0，获得 `sat`、`unsat`、`unsat`，经 `verify --check` 重放通过三项义务。同一程序调用 Lean 4.19.0 通过等式证明并输出 `42`。实测覆盖解释器、种子直接 ELF、升级所得二代 ELF 及种子和二代各由 GCC、Clang 编译的程序。这里验证的是进程调用和结果传递。求解器的可信性、命令行编排和完整编译器证明仍各自需要独立证据。
