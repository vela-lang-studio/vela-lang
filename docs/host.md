# 进程参数和本地文件

Linux x86-64 的解释器、直接 ELF 和 C11 应用可用这些标准操作。[项目驱动](bootstrap-driver.md)通过它们脱离种子读取多包源码并创建锁文件和可执行文件。另见[环境变量、可执行映像和私有文件](host-inputs.md)与[子进程接口](process.md)。

| 调用 | 结果 |
| --- | --- |
| `env::count() -> i64` | 程序参数个数，排除程序名 |
| `env::arg(i: i64) -> Vec<u8>` | 从 0 开始，返回拥有所有权的原始字节副本，不含 NUL。空参数长度为零，越界会在调用处陷阱退出 |
| `env::var(name: &Vec<u8>, out: &mut Vec<u8>) -> bool` | 读取原始环境值。名称非空且不得含 NUL 或等号。空值读取成功，缺失或无效时返回假且保留旧值 |
| `fs::same_file(left: &Vec<u8>, right: &Vec<u8>) -> bool` | 跟随符号链接比较两个现有条目的设备号和文件编号。任一路径无效、不可查询或不存在均返回假 |
| `fs::read(path: &Vec<u8>, data: &mut Vec<u8>) -> bool` | 读取普通文件，成功时替换 `data`，失败时保留旧内容 |
| `fs::list(path: &Vec<u8>, data: &mut Vec<u8>) -> bool` | 枚举不含 `.` 和 `..` 的原始文件名，每个名字以 NUL 结束。顺序由文件系统决定，失败时保留旧内容 |
| `fs::create(path: &Vec<u8>, data: &Vec<u8>, executable: bool) -> bool` | 完整写入后独占发布新文件。目标已存在或文件系统不支持所需操作时返回 `false` |
| `fs::cwd(data: &mut Vec<u8>) -> bool` | 取当前目录的绝对路径原始字节，去掉终止 NUL，长度上限 4095。失败保留旧内容 |
| `fs::mkdir(path: &Vec<u8>) -> bool` | 只创建最后一级目录，权限 `0700` 受 `umask` 限制。已有同名条目或缺少父目录时失败 |
| `fs::lock(path: &Vec<u8>, shared: bool) -> bool` | 阻塞取得目录的共享或独占建议锁。一个程序同时只能持有一个这样的锁，再次获取返回假 |
| `fs::unlock() -> bool` | 释放当前目录锁，无锁时返回假。进程结束也释放 |
| `fs::replace(path: &Vec<u8>, expected: &Vec<u8>, data: &Vec<u8>) -> bool` | 比较旧字节并以新文件替换已有名称。缺失或发现冲突返回假 |
| `fs::publish(path: &Vec<u8>, data: &Vec<u8>, executable: bool) -> bool` | 在同一目录新建或替换[可发布的普通文件](bootstrap-output.md#宿主操作)。使用新产物的权限，调用者负责选择允许替换的名称 |

## 复制二进制文件

```rust
fn main() -> i64 {
    assert env::count() == 2;
    let input = env::arg(0);
    let output = env::arg(1);
    let mut data = vec::new(u8);
    assert fs::read(&input, &mut data);
    assert fs::create(&output, &data, false);
    return vec::len(&data);
}
```

```sh
set -eu
xeno=${XENO:-target/release/xeno}
d=$(mktemp -d)
printf '\000\377*' > "$d/input"
"$xeno" run examples/copy.xeno -- "$d/input" "$d/out"
cmp "$d/input" "$d/out"
"$xeno" build examples/copy.xeno -o "$d/copy"
"$d/copy" "$d/input" "$d/out2"
cmp "$d/input" "$d/out2"
if "$d/copy" "$d/out" "$d/input" 2>/dev/null; then exit 1; fi
cmp "$d/input" "$d/out2"
```

两次成功都输出 `3`。`run` 的第一个 `--` 之后保留原始参数，之前的编译器选项和路径需要 UTF-8。程序可以接收非 UTF-8 数据。`run --jit` 不接收程序参数。`env::var` 适用于启动时提供且保持不变的环境。若外部 C 代码修改环境，各后端未必观察到相同的值。

## 路径和发布

文件接口接受非空、少于 4096 字节且不含 NUL 的路径。`fs::same_file` 只做身份比较，可识别中间目录和末级名称的链接。比较结果不授予读写权限，目录项也可能随后改变。其余路径操作使用 [openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) 禁止解析过程中的符号链接。调用者可以传绝对路径或 `..`，程序拥有当前进程的文件权限。普通文件检查和非阻塞打开避免把管道当作常规源码。目录枚举包含隐藏文件名，也不会把名称解读为 Unicode。

创建时先打开父目录，再在该目录中创建[匿名临时文件](https://man7.org/linux/man-pages/man2/open.2.html)，写入完整字节并同步，然后用 [linkat](https://man7.org/linux/man-pages/man2/linkat.2.html) 添加指定名称。默认权限为 `0600` 或 `0700`，受 `umask` 限制。只在实际创建成功后返回真。不创建缺失的父目录，不修改已有文件。断电后的目录项持久性不在保证范围内。

## 多个进程编辑同一项目

[自举编辑命令](bootstrap-edits.md)和种子用同一个根目录上的 [flock](https://man7.org/linux/man-pages/man2/flock.2.html) 协调访问。共享锁允许并行读取。独占锁覆盖读取、计算候选、写入和必要时的恢复。目录锁只协调遵守此约定的进程。

`fs::replace` 在旧文件上另取独占锁，拒绝非普通文件、硬链接、无写位和设置特殊权限位的文件。它在同一目录暂存新内容，复制普通权限位，检查旧文件内容和长度。同步新文件后以[随机](https://man7.org/linux/man-pages/man2/getrandom.2.html)临时名称发布，再复查目标名称所指的设备、文件编号、权限、链接数和长度，最后用 [renameat](https://man7.org/linux/man-pages/man2/rename.2.html) 替换。正常失败会尝试清理临时名称。

单个名称替换具有原子性。外部程序可以在最后一次检查后改写文件或目录项，调用者仍要协调所有写者。新文件的属主、组、ACL 和扩展属性不保证与原文件一致。中断或断电可能留下临时名称或仅更新清单。有关数据与目录同步的区别见 [fsync](https://man7.org/linux/man-pages/man2/fsync.2.html)。

## 可用范围

宿主参数、文件状态和 I/O 不是纯表达式。它们不能写进契约，静态证明在遇到未建模操作时拒绝。Wasm、JIT、无宿主目标和库不支持这些运行时操作。含 `main` 的应用对象可保留参数并在稍后链接。

[解释器实现](../src/backends/interpreter/files.rs)、[C 运行时](../src/backends/c/runtime.h)和[直接运行时](../src/backends/x86_64/runtime.S)分别处理系统接口，复用前端的向量类型和借用约束。[跨后端测试](../tests/host.rs)和[二代测试](../tests/bootstrap/host.rs)覆盖字节保真、失败路径、对象链接和目录项。
