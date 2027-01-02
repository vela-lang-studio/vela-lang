# 进程参数和本地文件

Linux x86-64 的解释器、直接 ELF 和 C11 应用可用这些标准操作。[项目驱动](bootstrap-driver.md)通过它们脱离种子读取多包源码并创建锁文件和可执行文件。

| 调用 | 结果 |
| --- | --- |
| `env::count() -> i64` | 程序参数个数，排除程序名 |
| `env::arg(i: i64) -> Vec<u8>` | 从 0 开始，返回拥有所有权的原始字节副本，不含 NUL。空参数长度为零，越界会在调用处陷阱退出 |
| `fs::read(path: &Vec<u8>, data: &mut Vec<u8>) -> bool` | 读取普通文件，成功时替换 `data`，失败时保留旧内容 |
| `fs::list(path: &Vec<u8>, data: &mut Vec<u8>) -> bool` | 枚举不含 `.` 和 `..` 的原始文件名，每个名字以 NUL 结束。顺序由文件系统决定，失败时保留旧内容 |
| `fs::create(path: &Vec<u8>, data: &Vec<u8>, executable: bool) -> bool` | 完整写入后独占发布新文件。目标已存在或文件系统不支持所需操作时返回 `false` |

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

两次成功都输出 `3`。`run` 的第一个 `--` 之后保留原始参数，之前的编译器选项和路径需要 UTF-8。程序可以接收非 UTF-8 数据。`run --jit` 不接收程序参数。

## 路径和发布

文件接口接受非空、少于 4096 字节且不含 NUL 的路径。使用 [openat2](https://man7.org/linux/man-pages/man2/openat2.2.html) 禁止解析过程中的符号链接。调用者可以传绝对路径或 `..`，程序拥有当前进程的文件权限。普通文件检查和非阻塞打开避免把管道当作常规源码。目录枚举包含隐藏文件名，也不会把名称解读为 Unicode。

创建时先打开父目录，再在该目录中创建[匿名临时文件](https://man7.org/linux/man-pages/man2/open.2.html)，写入完整字节并同步，然后用 [linkat](https://man7.org/linux/man-pages/man2/linkat.2.html) 添加指定名称。默认权限为 `0600` 或 `0700`，受 `umask` 限制。只在实际创建成功后返回真。不创建缺失的父目录，不修改已有文件。断电后的目录项持久性不在保证范围内。

## 可用范围

宿主参数、文件状态和 I/O 不是纯表达式。它们不能写进契约，静态证明在遇到未建模操作时拒绝。Wasm、JIT、无宿主目标和库不支持这些运行时操作。含 `main` 的应用对象可保留参数并在稍后链接。

[解释器实现](../src/backends/interpreter/files.rs)、[C 运行时](../src/backends/c/runtime.h)和[直接运行时](../src/backends/x86_64/runtime.S)分别处理系统接口，复用前端的向量类型和借用约束。[跨后端测试](../tests/host.rs)和[二代测试](../tests/bootstrap/host.rs)覆盖字节保真、失败路径、对象链接和目录项。
