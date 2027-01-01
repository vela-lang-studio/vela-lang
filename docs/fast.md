# 直接生成 Linux x86-64 程序

开发构建把检查过的 IR 直接编码成无需动态加载器的 ELF64 文件。Vela 编译一次用户程序不启动 C 编译器、汇编器或链接器。种子工具自身在构建时用 GNU `as`、`ld`、`objcopy` 和 `nm` 预先处理[运行时汇编](../src/fast/runtime.S)。启动成本、生成速度和优化程序的运行时间需要分别测量。

```sh
cargo build --release --locked
d=$(mktemp -d)
target/release/vela build examples/count.vela -o "$d/count"
readelf -W -l "$d/count"
"$d/count"
target/release/vela build examples/bytes.vela -o "$d/reverse"
printf 'a\000\377' | "$d/reverse" | od -An -tx1
```

第一个程序输出 `42`，第二个输出 `ff 00 61`。在最初接入的版本上，计数示例为 1,691 字节。程序头只含一个可读且可执行的 `PT_LOAD` 和一个不可执行的 `PT_GNU_STACK`。参见 ELF 通用 ABI 的[文件头](https://gabi.xinuos.com/elf/02-eheader.html)和[段定义](https://gabi.xinuos.com/elf/07-pheader.html)。直接发射器使用相对寻址，成品超过 2 GiB 时拒绝输出。

## 调用和资源管理

[整数与向量指令选择](fast-integers.md)说明保留寄存器、整数除法、局部向量和重定位的条件，以及不同负载下的实测效果。

- 实参从左到右求值并入栈。被调函数使用固定帧，保存占用的局部寄存器并初始化栈槽，再检查前置条件。所有返回汇合到后置条件、释放和返回代码。私有约定与 C 调用约定分开，C 互操作用[优化后端](native.md)。
- 逐条生成检查型算术和短路分支。加减乘和取负检查溢出标志，除余先排除零及最小负数除以负一。契约、断言或访问检查失败，进程报告源码字节位置并以状态 1 退出。
- 字符串以长度和原始字节存储在只读段。空向量用零表示，首次写入用 [mmap](https://man7.org/linux/man-pages/man2/mmap.2.html) 分配独立可读写页，满时通过 [mremap](https://man7.org/linux/man-pages/man2/mremap.2.html) 扩容，失败则终止。向量头记录长度和映射大小。借用指向所有者的栈槽，映射移动时更新该槽。
- 所有权移动清空源槽。重新赋值先得到右值再释放旧存储。块正常结束或函数提前返回时，用 `munmap` 释放仍持有的映射。陷阱直接终止进程。栈、文件描述符、映射数量和地址空间限制由宿主决定。
- [结构体](records.md)和[定长数组](arrays.md)在栈帧内分配空间。局部绑定持有自己的副本，实参地址只读，调用者提供返回位置。每个读写按字段的实际宽度、符号和偏移生成。数组下标在缩放前按 64 位检查，局部元素赋值直接写入目标地址。栈帧的编码检查不保证运行时栈无限可用。
- 字节流使用 Linux 系统调用，处理短写和中断。每个字节单独读写会影响大文件吞吐。这一路径聚焦于快速开发构建，优化执行可使用 `--release`。

[集成测试](../tests/fast.rs)实际运行二进制，覆盖整数边界、契约、递归、输入输出错误、扩容、移动、循环体释放和提前返回。发射器和运行时仍在可信基内。
