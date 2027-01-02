# Xeno 自举链接器

[链接模块](../bootstrap/linker/sources)用 Xeno 编写，接受已经读入内存的文件，返回完整的归档或 ELF 字节。初始测试用种子构建第一代 Xeno 编译器，再由它编译整个链接模块与[独立入口](../tests/bootstrap_linker.rs)。链接器本身不启动编译器、汇编器、宿主链接器或归档工具，也不通过宿主命令探查依赖。范围是 Linux x86-64 小端 ELF64。

## 输入和发布

- `link_add(&mut inputs, &path, &data)` 追加一项，`inputs`、路径与内容均为 `Vec<u8>`。帧依次包含两个小端 64 位长度、文件名字节和文件内容。顺序由调用方决定。`.o` 表示目标文件，`.a` 表示静态库，`.so` 和 `.so.1.2` 一类带数字版本号的文件表示共享库。
- `link_archive(&inputs)` 只接受目标文件。`link_image(&inputs, &output, shared)` 独立链接已有文件，`shared` 为真生成共享库，为假生成应用。
- `link_build(&inputs, &output, shared)` 用于源码构建，第一个输入必须是刚生成的目标文件。共享库只公布这个目标文件自身的可见函数定义。辅助目标文件和按需提取的静态库成员可以补齐调用，其定义保持私有。独立 `link_image` 没有源码声明表，按 ELF 可见性公开所有输入实现中的函数。
- 命令行负责解析参数、允许外部代码的选项、读取原始路径、保护源码和链接输入、在所有检查通过后才发布结果。`output` 是最终目标位置，运行时查找路径以它为准。链接失败时诊断以 `#error link ` 开头，随后断言失败，调用方得不到半成品。

文件访问由调用方执行。先按原始实参读取或检查父目录，再以 `link_absolute(&cwd, &path)` 生成绝对路径用于比较、构造输入帧和计算查找路径。该函数按字节合并 `.`、`..`、重复斜杠和绝对路径根。切勿把纯词法规整后的路径当作访问许可。缺少的中间目录、符号链接、硬链接别名、权限变化和目录替换都需要文件操作单独处理。

`link_shadows(&inputs)` 要求共享库路径已绝对归一。它按最终 RUNPATH 的目录顺序列出每个直接依赖可能被较早目录遮蔽的绝对候选路径，逐项以 NUL 结束，空结果表示没有候选项。命令行须检查候选所在目录，还要覆盖悬空符号链接，遇到不可确认的目录应拒绝发布。此检查只覆盖链接时的显式依赖。

## 宿主和目标

- [输入帧](../bootstrap/linker/inputs.xeno)与[路径](../bootstrap/linker/paths.xeno)完全处理字节。文件系统、工作目录、目录枚举和最终发布都在链接模块之外。
- [ELF64 读取](../bootstrap/linker/elf64/reader.xeno)、[符号](../bootstrap/linker/elf64/symbols.xeno)、布局、RELA、程序头与动态表位于 `elf64/`。归档器依赖符号定义列表，无需了解 ELF 符号字段位置。
- `linux_x86_64/` 负责机器编号、入口指令、加载器路径、跳转桩和支持的重定位类型。保留这些具体实现的替换位置，未新增交叉编译开关、其他目标或空接口。
- 应用入口将参数交给 `main(argc, argv)`，通过 Linux 退出系统调用返回。未接入 C 运行库启动流程。外部目标文件不应依赖宿主启动桩、标准流退出时自动刷新、`atexit` 或异常展开。可先用宿主编译器生成符合当前范围的 PIC 目标文件或共享库。直接链接器不读取 `.c`、不隐式搜索系统库、不自动补链接 libc。

## 回归入口

```sh
CC=gcc cargo test --locked --test bootstrap_linker
CC=clang cargo test --locked --test bootstrap_linker
```

[归档测试](../tests/bootstrap_linker/archive.rs)用 GNU ar、nm 和 C 链接器独立检查索引与原始成员，再重放手写 Lean 证书。[应用测试](../tests/bootstrap_linker/programs.rs)把 Xeno 链接器和项目驱动自身各自编译为目标文件，链接连续两代并核对字节，最后构建并执行 `vector_window.xeno`。[共享库测试](../tests/bootstrap_linker/shared.rs)实际运行 C 客户端、动态装载器和重定位部署的 Xeno 应用。独立工具用于准备和核对样本，不参与 Xeno 链接器的运行。
