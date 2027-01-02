# Xeno 自举链接器

[链接模块](../bootstrap/linker/sources)用 Xeno 编写，接受已经读入内存的文件，返回完整的归档或 ELF 字节。初始测试用种子构建第一代 Xeno 编译器，再由它编译整个链接模块与[独立入口](../tests/bootstrap_linker.rs)。链接器本身不启动编译器、汇编器、宿主链接器或归档工具，也不通过宿主命令探查依赖。范围是 Linux x86-64 小端 ELF64。

[二代项目驱动](bootstrap-driver.md#目标文件边界)用同一份代码支持 `build` 与 `link`。默认原生应用构建先生成可重定位对象，再链接内存中的字节。用 `--emit obj` 保留对象并显式执行 `link --emit exe` 可以复现该输出。另用 [`link --emit exe --keep-symbols`](bootstrap-retained.md) 可保留静态应用中的定义以便复验受证函数。

## 输入和发布

- `link_add(&mut inputs, &path, &data)` 追加一项，`inputs`、路径与内容均为 `Vec<u8>`。帧依次包含两个小端 64 位长度、文件名字节和文件内容。顺序由调用方决定。`.o` 表示目标文件，`.a` 表示静态库，`.so` 和 `.so.1.2` 一类带数字版本号的文件表示共享库。
- `link_archive(&inputs)` 只接受目标文件。`link_image(&inputs, &output, shared)` 独立链接已有文件，`shared` 为真生成共享库，为假生成应用。
- `link_build(&inputs, &output, shared)` 用于源码构建，第一个输入必须是刚生成的目标文件。共享库只公布这个目标文件自身的可见函数定义。辅助目标文件和按需提取的静态库成员可以补齐调用，其定义保持私有。独立 `link_image` 没有源码声明表，按 ELF 可见性公开所有输入实现中的函数。
- 命令行负责解析参数、允许外部代码的选项、读取原始路径、保护源码和链接输入、在所有检查通过后才发布结果。`output` 是最终目标位置，运行时查找路径以它为准。链接失败时诊断以 `#error link ` 开头，随后断言失败，调用方得不到半成品。

文件访问由调用方执行。先按原始实参读取或检查父目录，再以 `link_absolute(&cwd, &path)` 生成绝对路径用于比较、构造输入帧和计算查找路径。该函数按字节合并 `.`、`..`、重复斜杠和绝对路径根。切勿把纯词法规整后的路径当作访问许可。缺少的中间目录、符号链接、硬链接别名、权限变化和目录替换都需要文件操作单独处理。

`link_shadows(&inputs)` 要求共享库路径已绝对归一。它按最终 RUNPATH 的目录顺序列出每个直接依赖可能被较早目录遮蔽的绝对候选路径，逐项以 NUL 结束，空结果表示没有候选项。[命令行](../bootstrap/cli/link.xeno)逐个枚举候选所在目录，检测悬空符号链接，无法确认时拒绝发布。此检查只覆盖链接时的显式依赖。

## 宿主和目标

- [输入帧](../bootstrap/linker/inputs.xeno)与[路径](../bootstrap/linker/paths.xeno)完全处理字节。文件系统、工作目录、目录枚举和最终发布都在链接模块之外。
- [ELF64 读取](../bootstrap/linker/elf64/reader.xeno)、[符号](../bootstrap/linker/elf64/symbols.xeno)、布局、RELA、程序头与动态表位于 `elf64/`。归档器依赖符号定义列表，无需了解 ELF 符号字段位置。
- `linux_x86_64/` 负责机器编号、OS ABI 和 ABI 版本检查、入口指令、加载器路径、跳转桩和支持的重定位类型。保留这些具体实现的替换位置，未新增交叉编译开关、其他目标或空接口。
- 应用入口将参数交给 `main(argc, argv)`，通过 Linux 退出系统调用返回。未接入 C 运行库启动流程。外部目标文件不应依赖宿主启动桩、标准流退出时自动刷新、`atexit` 或异常展开。可先用宿主编译器生成符合当前范围的 PIC 目标文件或共享库。直接链接器不读取 `.c`、不隐式搜索系统库、不自动补链接 libc。

## 回归入口

```sh
CC=gcc cargo test --locked --test bootstrap_linker
CC=clang cargo test --locked --test bootstrap_linker
```

[归档测试](../tests/bootstrap_linker/archive.rs)用 GNU ar、nm 和 C 链接器独立检查索引与原始成员，再重放手写 Lean 证书。[应用测试](../tests/bootstrap_linker/programs.rs)把 Xeno 链接器和项目驱动自身各自编译为目标文件，链接连续两代并核对字节，最后构建并执行 `vector_window.xeno`。[共享库测试](../tests/bootstrap_linker/shared.rs)实际运行 C 客户端、动态装载器和重定位部署的 Xeno 应用。独立工具用于准备和核对样本，不参与 Xeno 链接器的运行。

## 归档和提取

[归档器](../bootstrap/linker/archive.xeno)按输入顺序写入普通 System V 归档。首项是大端 32 位成员偏移和 NUL 结尾的符号名，长文件名使用 GNU `//` 表。成员名使用文件名部分，要求非空 UTF-8 并拒绝控制字符和同名成员。成员内容逐字节保留，元数据时间、所有者和权限字段按固定规则生成。布局参照 [System V 归档格式](https://refspecs.linuxbase.org/elf/gabi41.pdf#page=154)。

索引只记录定义。强全局定义冲突会失败，弱定义和 COMMON 可以归档，库成员可以依赖尚未解析的函数。归档总长不超过 `0xffffffff` 字节，至少有一个索引项。读取时要求首成员是普通 32 位索引，检查大小、填充、成员头位置和字符串终止。薄归档、64 位索引和无索引归档不在此范围内。

[提取器](../bootstrap/linker/extract.xeno)先处理已知引用。新成员带入的未解析引用在同一归档内继续查找。没有 `main` 的应用也会从库中查找入口。每个归档只在它出现的位置处理，使用者应排在提供实现的归档之前。单独将静态库链接成共享库时，没有显式目标文件就完整提取所有归档成员。先前没有引用的坏成员可能在这种模式下暴露缺少的依赖。

## 链接和装载

- 只处理常规 ELF64 节编号和支持的可装载节。只读代码、常量、部分只读元数据按对齐放置。零初始化数据放在单独的可写页。拒绝非空的初始化可写数据、线程局部存储、过大的对齐和不支持的重定位。COMMON 可进入归档，内部最终链接器尚未给它分配存储。已装载的正文和数据受有符号 32 位范围限制。
- `R_X86_64_PC32`、`R_X86_64_PLT32` 使用 `S + A - P`。检查写入位置、目标节剩余空间、符号编号、加数和最终位移，函数引用不能绑定到同名数据。节、符号和加数的关系见 [ELF 重定位](https://gabi.xinuos.com/elf/06-reloc.html)。没有共享库输入时，应用为没有解释器的独立位置无关 ELF。
- 共享库和有共享依赖的应用使用 System V 动态符号哈希。应用采用 `/lib64/ld-linux-x86-64.so.2`，导入经过私有跳转桩和 `R_X86_64_GLOB_DAT`，装载器完成绑定后可保护 GOT。库内定义的调用直接绑定本库。程序头和动态表的含义见 [ELF 程序头](https://gabi.xinuos.com/elf/07-pheader.html)和[动态链接](https://gabi.xinuos.com/elf/08-dynamic.html)。
- 每个直接共享依赖以文件名写入 `DT_NEEDED`，输出共享库的 `DT_SONAME` 为最终文件名。依赖可缺少 SONAME，若提供就必须等于选中的文件名。此实现拒绝依赖符号链接别名。每个产物按首次出现的目录形成去重的 `$ORIGIN` 相对 `DT_RUNPATH`。应用和库可一起移动，须保留相对布局。
- 共享库输入需要节表、动态段和动态符号表。拒绝重名库、冲突的可见函数、异常动态表、文本重定位、PIE 应用以及没有声明依赖的强未绑定符号。带依赖的库只接受函数型强导入。实现没有递归读取传递依赖或解析符号版本，也不会校验预编译函数的参数类型。外部文件、调用约定、部署目录、动态环境变量、加载器和装载时的符号绑定仍受信任。

## 重建与证据

代码节点 `f194e40` 在 Linux x86-64 上分别使用 GCC 15.2、Clang 21.1。以下八组回归每套 115 项通过，包含 29 项自举链接器测试。首次编译和参考工具需要仓库的种子依赖、GNU binutils、宿主 C 和 Lean。自举测试用 `PATH=/nonexistent` 或空环境运行链接器。命令中的缓存和临时目录沿用运行者设置。

```sh
for cc in gcc clang; do
  ar=ar
  if [ "$cc" = clang ]; then ar=llvm-ar-21; fi
  CC="$cc" AR="$ar" cargo test --offline --locked \
    --test bootstrap_linker --test bootstrap_object --test bootstrap \
    --test bootstrap_library --test bootstrap_project --test static_libraries \
    --test linking --test packaging
  CC="$cc" scripts/bootstrap-native.sh --cross
  CC="$cc" scripts/bootstrap.sh
done
```

[无宿主 C 客户端](../tests/bootstrap_linker/abi.rs)使用 `-fPIC -ffreestanding -fno-stack-protector` 编译已有的 `records`、`arrays`、`buffers`、`vector_window` 示例，头文件和库目标由自举驱动生成。独立链接后双向调用通过。常规宿主目标可能额外引用栈保护、初始化或内存操作的运行库符号，未提供实现时链接失败。

复验旧代升级使用 `acaa7c1` 的第二代直接编译器和两种宿主 C 构建的第二代 C 发射器。将 `f194e40` 的 `bootstrap/linker/sources` 逐行读入，按清单顺序拼接每个文件和换行，分别追加[测试入口](../tests/bootstrap_linker.rs)中的 `ENTRY`、`IMAGE_ENTRY`。旧直接二代、新直接二代、旧二代编译新版再重建一轮、旧 C 二代分别由 GCC 和 Clang 编译，共五条路径。初始打包采用各自版本的 `scripts/bootstrap-native-source.py`。新版直接编译器由旧代升级后与独立新版二代相同。

| 同一组输入与产物 | 实测 SHA-256 |
| --- | --- |
| `math.o` 和 `long, implementation.o` 的归档，与 GNU `ar crsD` 一致 | `089d3c02e8e8547147862501d938b19086fada30725022828634248affe8dbfb` |
| 仅用 `math.o` 生成的 `libmath.so.1` | `c61e89b463107acf830bc77ed07a1115c05aeec16d0a6633949b692aef668473` |
| `v_add(20,22)` 应用链接上述归档 | `73863c43249dd326c5b7d57f6a07e097f7a606d2422e4acc04ab192eff122053` |
| 相同应用与上述共享库同目录 | `cf6c19ed8fc314ce21c1387159a69a973ef63afbe2e7e2d3c63cbe1d77f620f1` |
| 以 `IMAGE_ENTRY` 为入口的链接器，连续两代 | `8b95150352c253049c8a3c02eb11bd50563c8208b5757595486e8f18c904b767` |
| 该节点的 `--driver` 编译目标，连续两代 | `45836e1ab9a83ae98ed1d4bb34bb811707e2d1090d21e9c69614e3216af6dabe` |
| 由上述目标链接的驱动，连续两代 | `4423f8d130a9ec21a1aa5a14e7e623786564bf0356171075b64f0ce3728e185b` |

前四种产物在五条路径逐字节相同。`math.o` 从 `examples/ffi/math.xeno` 生成，第二个成员由 GCC 对 `examples/ffi/host.c` 用 `-fPIC -c` 生成。两种应用都打印 `42`。跟踪第三代链接器链接自身和应用各一次，两个进程树都只记录到启动该链接器的一次 `execve`。这些数值只适用于该节点、入口源码与工具组合。

`successor` 受证对象归档后逐字节提取，使用原有手写 Lean 证明验证通过。该对象直接链接到共享库后 `.text` 与原指令相同。证书绑定原目标文件，尚未证明一般链接、装载和执行的语义保持。

## 架构复查

本轮对应 V09、V10、V13 至 V16 和跨目标扩展约束。复查发现四处读取 ELF 符号且局部符号名称容易漏检，现集中在 `elf64/symbols.xeno`。全局绑定从裸整数偏移改为 `globals.xeno` 中具名字段读取，归档提取能在载入新成员后继续检查新增引用。独立测试按归档、应用、共享库和 C 互调拆分。

程序头长度与解释器预留区由 ELF64 实现计算。页大小和装载器名称由 Linux x86-64 实现提供。移动规则后，归档、独立应用、动态应用和共享库样本保持相同字节。仍只有一个目标平台，其他平台的兼容性没有实测。
