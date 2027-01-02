# 编译器分包

[分包决定](adr/0011-compiler-packages.md)要求每种后端有独立目录。下表按一次编译中发生的工作定位入口。语言使用者的项目包和编译器自身的源码模块是两个概念。

| 职责 | Rust 种子 | Xeno 自举实现 |
| --- | --- | --- |
| 命令、路径与诊断 | [cli](../src/cli) 和 [diagnostic](../src/diagnostic.rs) | [cli](../bootstrap/cli) 和[字节位置](../bootstrap/frontend/lexer.xeno) |
| 清单、依赖、锁与项目加载 | [project](../src/project) | [project](../bootstrap/project) |
| 名称、声明、表达式与借用 | [frontend](../src/frontend) | [frontend](../bootstrap/frontend) |
| 类型、布局和函数信息 | [ir](../src/ir) 的结构化程序 | [ir](../bootstrap/ir) 中的类型表、签名、临时值和局部槽 |
| 随工具链提供的源码 | [stdlib](../src/stdlib) | [按需装入标准模块](../bootstrap/frontend/libraries.xeno)，两者复用 [std](../std) |
| 契约与证明 | [verification](../src/verification) 与 [Lean 模型](../proof/Compiler.lean) | [verification](../bootstrap/verification)，当前覆盖[标量与序列契约](bootstrap-verification.md)与[机器码证明子集](bootstrap-certificates.md) |
| 开发用 x86-64 | [x86_64](../src/backends/x86_64) | [x86_64](../bootstrap/backends/x86_64) |
| C11 与头文件 | [c](../src/backends/c) | [c](../bootstrap/backends/c) 与 [header](../bootstrap/backends/header) |
| 解释、Wasm 和即时编译 | [interpreter](../src/backends/interpreter)、[wasm](../src/backends/wasm)、[jit](../src/backends/jit) | [Xeno 解释器](bootstrap-interpreter.md)与其[宿主适配](../bootstrap/backends/interpreter/host.xeno)。[Wasm 后端](bootstrap-wasm.md)可在引擎内重建。[JIT](bootstrap-jit.md)由统一驱动传入模块 |
| 受证对象生成 | [certified_amd64](../src/backends/certified_amd64) | [AMD64 编码](../bootstrap/backends/certified_amd64)与[证明重放](../bootstrap/verification/certificate) |
| 原生目标文件的链接与归档 | [linker](../src/linker) | [自举链接器](bootstrap-linker.md)分离[ELF 格式](../bootstrap/linker/elf64)和[目标平台](../bootstrap/linker/linux_x86_64) |

## 边界

`compile` 和 `Project::compile` 经绑定、类型与所有权检查后返回完整 `Program`。`verify`、`verify_total` 和解释器都在这个类型上工作。每个应用和依赖函数都是验证根。开发 ELF 的缓存命中可能只检查一个包的签名。[绑定计划](../src/frontend/bind.rs)此时只借出 `LinkInput` 及分组，[项目层](../src/project/elf.rs)决定复用规则，[直接后端](../src/backends/x86_64/fragment.rs)解码并重定位每个片段。链接输入不能取得完整程序引用。

自举实现没有复制 Rust 的整棵结构化 IR。[公共源码清单](../bootstrap/sources)确定前端和类型表的顺序。[自举打包器](bootstrap-pack.md)从[目标清单](../bootstrap/targets)选择各包。每个自举后端的 `sources` 只列本目录的文件，新增实现时应同时提供受支持语义和超出范围的拒绝测试。项目驱动选入[命令入口](../bootstrap/cli/sources)、[文件适配](../bootstrap/host)、[打包器](../bootstrap/pack)、[项目加载器](../bootstrap/project/sources)和实际需要的生成器。打包过程不再搜索源码注释。变更目录要同时核对构建脚本、运行时汇编、测试夹具和现行示例。指定旧提交的历史复现实验使用当时的文件树。

## 多包工具链

[集成入口](bootstrap-toolchain.md)按[组合清单](../bootstrap/toolchain)生成独立的 Xeno 应用与库包。目标内按展开后的相对路径选择源文件，替换独立入口或装入只有库入口的适配器。项目内依赖仍通过常规公开名字和锁来检查。`bootstrap` 不把宿主路径或目标参数写入锁。与[早期决定](adr/0011-compiler-packages.md)相比，单个目标保留自身命名空间，多个目标共存于同一个应用时按包隔离。

## 验收

`041e856` 至 `b6f10ef` 的种子迁移保留了三个打包输入，170 次检查、构建和拒绝对照的退出码、两条输出流及产物完全一致。独立复核另取 20 份输入，60 份 ELF、C 和 Wasm、16 份 SMT 与另 4 次相同拒绝均匹配。`51df908` 至 `acaa7c1` 的 Xeno 迁移逐字节比较直接 ELF、C 和项目驱动三种打包输入、第一代可执行文件和对应第二代输出。后续语义扩展不要求与旧版生成相同机器码。

在仓库根目录运行以下回归。`packaging` 会在临时目录中只编译前端、IR、诊断和标准库，再让 Rust 拒绝把链接输入当作完整程序的代码。

```sh
cargo test --offline --locked --test packaging --test incremental
cargo test --offline --locked --test selfhost --test bootstrap_object --test bootstrap_library --test bootstrap_verify
```

[自举项目驱动](bootstrap-driver.md)说明如何只用二代编译器检查项目和生成目标文件。另见[可重定位对象](bootstrap-object.md)和[库与头文件](bootstrap-libraries.md)的跨代校验。

## 为交叉编译留出余地

[V17、V18](requirements.md)约束设计、编码和合并复查。编译器和构建工具在主机上运行。以后可由构建计划单独指定产物面向的平台，将布局、调用约定、指令集、对象格式、运行时和链接输入交给对应的语义查询、后端与链接器。新增前端规则避免从编译器进程的指针宽度、字节序推断目标布局。构建结束与运行目标程序保持分离。

将来支持多目标时，机器码缓存和证明证据应区分目标与 ABI，不能直接沿用另一平台的结果。目前保留现有 Linux x86-64 与 Wasm 路径。`bootstrap/targets` 仅选择编译器源码组合。每次增加平台相关代码，复查平台常量的归属、宿主 I/O 与目标产物的分离和受影响的验证范围。当前不引入新平台、命令参数或空的后端接口。

[产物格式](../src/target/mod.rs)供默认输出路径和项目缓存共同使用，程序名、库前缀与后缀不再从编译器所在系统推断。[当前原生目标](../src/target/linux_x86_64.rs)定义 Linux x86-64 System V 文件头、命名与缓存标识。直接发射和受证发射各自保留代码、节表和证明生成逻辑。归档前按[通用 ELF 文件头](https://gabi.xinuos.com/elf/02-eheader.html)及 [Linux ELF ABI 标识](https://man7.org/linux/man-pages/man5/elf.5.html)识别本项目接受的对象子集。该检查只确定文件种类和目标兼容性，链接器仍须检查节、符号和重定位。宿主路径、权限和工具启动由项目及链接模块负责。
