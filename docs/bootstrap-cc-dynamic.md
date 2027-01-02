# 自举优化应用的共享库输入

[Linux 宿主适配](../bootstrap/cli/toolchain/linux_cc_dynamic.xeno)为[分步 C 编译和链接](bootstrap-cc.md)准备显式共享库参数。[ELF64 链接器](../bootstrap/linker/elf64/hosted.xeno)检查输入和最终可执行文件。本页的复验范围是 Linux x86-64 上的两个接口，命令行、磁盘检查和发布由调用者负责。

## 调用顺序

1. 按原路径检查并读取受信任的共享库。用 [`link_absolute`](../bootstrap/linker/paths.xeno) 规范化路径，再用 [`link_add`](../bootstrap/linker/inputs.xeno) 按顺序装入同一个 `Vec<u8>`。这批输入只含 `.so` 或带数字版本的文件，例如 `lib host.so.3.4`。调用 [`driver_shadows`](../bootstrap/cli/link.xeno) 检查较早目录中的同名文件，包含悬空符号链接。
2. 调用 `driver_cc_libraries(&inputs, &output)`。输出路径是最终可执行文件的绝对路径。返回的 `Vec<u8>` 只包含本批共享库及装载路径所需的参数，每个参数以 NUL 结尾。将它们加入链接计划，交给 [`driver_cc_link`](../bootstrap/cli/toolchain/linux_cc.xeno)。
3. 链接成功后，在发布或执行前调用 `link_finish_libraries(&mut image, &inputs, &output)`。它使用同一份输入帧和同一输出位置复查结果。失败走 [`#error link`](bootstrap-linker.md) 诊断，调用者不会拿到可发布的结果。输入为空时，第一条接口返回空参数，后一条直接返回。

## 文件选择和搬迁

- 每个库以独立的绝对路径传参。没有 `-L` 或 `-l` 搜索，用户目录中的其他文件不会因新增搜索目录而参与宿主的隐式链接。显式库用限定范围的 `--no-as-needed` 保留。路径含空格、逗号和等号时仍按单个参数传递，运行路径使用 `-Xlinker` 和 `--rpath=...`。
- 运行路径按输入顺序去重，从最终应用目录以 `$ORIGIN` 表达。比如 `bin/app` 使用 `lib, x=1/lib host.so.3.4`，应用的 `DT_RUNPATH` 为 `$ORIGIN/../lib, x=1`。整体移动时须保持相对布局。库名和写入查找路径的分量沿用[自举链接器](bootstrap-linker.md)的字符限制。
- 有 `DT_SONAME` 时须恰好匹配实际文件名。无 SONAME 时，GNU ld 会将绝对路径写入 `DT_NEEDED`。先核对整个路径与原输入完全相等，再将该项的 8 字节偏移指向同一字符串末尾现有的文件名。整个动态字符串池和符号元数据逐字节保留。构建目录的字节仍可能出现在文件中，生成时的构建标识也会保留。
- [公共动态表读取](../bootstrap/linker/elf64/dependencies.xeno)核对程序头、节、可装载映射、动态符号表和字符串表。动态表不得与其他有内容的节或文件头表重叠。修改前先收集全部合法偏移，完成后重新解析可执行文件、依赖名、运行路径和版本需求。固定地址应用和 PIE 在带共享依赖时都必须有解释器。

## 拒绝和可信范围

同名库、输出同名、跨库或程序导出的可见符号冲突都会失败。检查覆盖全局、弱和 GNU 唯一定义，排除未定义符号和绝对符号。同一个库可以提供同名函数的多个版本。应用必须保留按输入顺序出现的全部直接库，拒绝重复、路径替换、额外的 SONAME、旧式 RPATH 以及缺失、重复或变化的 RUNPATH。[本机目标规则](../bootstrap/linker/linux_x86_64/loader.xeno)只允许额外的隐式 `libc.so.6` 和 `libgcc_s.so.1`。自定义工具若引入其他直接依赖，需要显式提供这些库。

与[种子链接](linking.md)有两处部署差异。自举文件接口拒绝符号链接，不能用不同文件名指代 SONAME。若无 SONAME 的库使 GNU 符号版本需求 `.gnu.version_r` 也记录绝对路径，只改 `DT_NEEDED` 就会产生不一致。此时明确拒绝，需给提供版本符号的库设置匹配的 SONAME。文件名中的数字版本不受此限制。

工具读取路径期间，调用者须保证文件和目录稳定。预先读到的字节用于检查，宿主链接器会重新打开各库。工具、预编译签名、函数体、传递依赖、部署目录、运行库、环境变量和加载器仍受信任。统一命令还检查每个显式库目录中的 `libc.so.6` 与 `libgcc_s.so.1`，并拒绝在这些目录中以相同名称发布应用。检查只覆盖构建时的直接输入目录，不覆盖部署后变更或传递依赖的目录。这里没有验证外部函数或最终加载的机器码。

## 独立复验和架构检查

在已准备好 GCC、Clang、GNU binutils、Python、种子依赖及相关证书测试环境后运行。

```sh
cargo test --offline --locked --test bootstrap_cc dynamic::
cargo test --offline --locked --test bootstrap_cc --test bootstrap_linker --test linking --test packaging
cargo test --offline --locked --test selfhost a_locked_multi_package_toolchain
```

`c4e80f2` 上用 GCC 15.2、Clang 21.1 和 GNU ld 2.46 复验。回归共通过 71 项，包括 19 项 C 宿主适配、29 项自举链接、17 项种子链接、5 项分包及 1 项统一工具链连续重建。其中 9 项[动态链接测试](../tests/bootstrap_cc/dynamic.rs)通过[独立 Xeno 入口](../tests/bootstrap_cc/driver.xeno)运行，检查真实加载、搬迁后缺库、跨库冲突、错误路径、版本需求和异常 ELF。对无 SONAME 产物逐字节比较，除目标偏移外其余内容相同。

另用二代驱动编译同一个入口和自举 C 发射器。合并 [`math.xeno`](../examples/ffi/math.xeno) 与 [`use_host.xeno`](../examples/ffi/use_host.xeno)，让 C 库的 `c_add` 回调应用的 `v_add`。两种编译器、两种链接驱动和有无 SONAME 共八组。再用 [C 客户端](../examples/ffi/caller.c)调用二代生成的 Xeno 共享库，交叉编译链接四组。十二组整体搬迁后都在空环境中输出 `42`。该提交的 `--driver` 二、三代输出逐字节相同，SHA-256 均为 `458b49be5e3cc7a98b50bcbb987fbd329ed8a4645f39f6ce244ce2f3f667ccd5`。

本轮 `improve-codebase-architecture` 对照 [V05、V09、V10、V13 至 V18](requirements.md) 和[分包决策](adr/0011-compiler-packages.md)。共享库名称、动态表和运行路径与自举直接链接共用。宿主只构造参数，输入符号索引和最终字节复查留在链接器。临时副本中删除符号提供者检查会放过两库重名，删除链接后复查会保留绝对依赖，原库移走后加载器退出 127。
