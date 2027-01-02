# 自举构建的默认产物与发布

[项目驱动](bootstrap-driver.md)的输出库把文件名选择和落盘分开。调用者先取本次构建的实际路径，供链接器计算共享库名称和搜索路径。只有完成编译、所需验证与链接后才发布。可用命令和格式由所组装的入口决定。

## 一个输入快照，一条输出路径

[加载器](../bootstrap/project/loader.xeno)在同一次项目锁内确认依赖图、根包名和入口。[构建入口](../bootstrap/cli/driver.xeno)的 `driver_build_source` 返回源码，并填写 `entry` 和 `name`。单文件的两个值都为空。应用与库同在时默认选应用，`--lib` 选库，只有库时自动选库。

[输出库](../bootstrap/cli/output.xeno)的 `driver_build_path` 返回 `Vec<u8>`。单文件使用当前工作目录下的 `.xeno`，只去掉末级文件名的最后一个扩展名。例如 `src/a.part.xeno` 的可执行文件是 `./.xeno/a.part`。无扩展名以及只有首字符为点的文件保留原名。项目使用根目录下的 `.xeno` 和已校验的根包名，传目录和传 `Xeno.toml` 等价。

| [产物格式](../bootstrap/target/formats.xeno) | 基名为 `unit` 的默认名称 |
| --- | --- |
| 开发或优化的可执行文件 | `unit` |
| 应用、库或受证目标文件 | `unit.o` |
| 无宿主目标文件 | `unit.bare.o` |
| 静态库、共享库 | `libunit.a`、`libunit.so` |
| Wasm、C | `unit.wasm`、`unit.c` |
| 单文件或应用头文件 | `unit.h` |
| 库项目头文件 | `unit.xeno.h` |

[Linux x86-64 命名](../bootstrap/target/linux_x86_64.xeno)与宿主文件操作各自独立。库项目名即使为 `stdint` 也得到 `stdint.xeno.h`，不会遮住系统头文件。未知格式会报错。

## 哪些路径可以发布

- 编译器参数必须是非空 UTF-8。以连字符起始的文件用 `./-name.xeno` 传入。文件系统按原路径查找，发布前检查路径少于 4,096 字节、末级名称至多 255 字节。超长时报告原路径，不截断。项目名沿用[包管理](bootstrap-project.md)的标识符限制。
- 保护 `Xeno.toml`、`Xeno.lock` 和对应的 `Vela` 旧名，拒绝尾部为 `.xeno`、`.vela`、`.lean` 的产物路径，包括单独的 `.xeno`。拒绝末级为 `.`、`..` 或空的路径。默认输出还会检查单文件来源、显式链接输入、证明和工具参数的路径冲突。比较时统一相对路径、绝对路径、重复分隔符及 `.`、`..`，打开文件时仍检查原始路径的每一段。已有文件另用 [`fs::same_file`](host.md) 比较设备号与文件编号，识别显式工具和链接输入的路径别名。
- [宿主工具](../bootstrap/cli/toolchain/linux_tools.xeno)未显式指定时，默认输出也避开本次需要的编译器和 `PATH` 中所有已有的同文件候选。查找 Z3 时相对路径以当前目录为基准，Lean 以 `/` 为基准，空段也按该规则处理。搜索路径及其工具仍须可信。
- 显式 `-o` 保留给出的文件名，调用 [`fs::create`](host.md) 独占新建。已有文件不会被覆盖，也不会代建父目录。
- 默认路径由 `driver_publish_build` 在产物就绪后创建末级 `.xeno` 目录，并在该目录上取独占建议锁。并发构建可依次发布，最终版本取决于发布顺序。编译失败不会触及旧产物。全部请求的文件成功发布后，默认构建尝试在标准错误报告 `built` 和路径，报告写入失败不会撤回产物。证明与对象的顺序及限制见[证书命令](bootstrap-toolchain.md)。

## 宿主操作

`fs::publish(path: &Vec<u8>, data: &Vec<u8>, executable: bool) -> bool` 发布完整文件。它接受[文件接口](host.md)的原始字节路径，调用者负责决定允许替换的名称。路径任何一段含符号链接都失败。缺失时独占新建，已有时只接受能读写的单链接普通文件，拒绝无写位、set-ID 与 sticky 位。可执行文件请求 `0700`，其他产物请求 `0600`，均受 `umask` 限制。若系统拒绝以读写模式打开正在运行的文件，发布失败并保留原文件。

[解释器](../src/backends/interpreter/files/publish.rs)、[原生](../src/backends/x86_64/runtime.S)和 [C](../src/backends/c/runtime.h) 共用各自原有的同目录暂存和同步步骤。替换前锁住旧文件，检查文件身份、模式、链接数及长度，最后原子更名。打开旧文件的读者仍能读到原内容。调用不会比较已有字节。编辑清单或锁文件应继续使用 `fs::replace`，它会校验旧内容并保留普通权限位。

原子性限于单个名称。目录锁只协调遵循约定的写者。外部程序仍可在最后一次检查后改动目录项，路径比较也不识别所有挂载别名。文件系统必须支持匿名临时文件及发布操作。中断可能留下临时名称，目录项的断电持久性不在保证范围内。

宿主文件操作适用于解释器和有宿主入口的原生、C 程序。Wasm、JIT、无宿主目标、独立库和静态证明均不支持。构建工具可以在验证程序之后发布产物，程序自身调用 `fs::publish` 时不能据此取得证明。

## 复验

在 Linux x86-64 仓库根目录执行。需要 Cargo 缓存、Python 3、GNU binutils 和 C 工具链。[专项程序](../tests/bootstrap_output/probe.xeno)经同一打包器选择源码，直接调用构建输出库，因此能覆盖尚未由某个命令入口开放的命名格式。

```sh
cargo test --release --locked --offline --test bootstrap_output --test host --test packaging
```

[专项回归](../tests/bootstrap_output.rs)比较十种格式与种子的名称，覆盖项目双入口、非 UTF-8 输入、输入别名、长文件名、软硬链接、并发与重复发布。重建实测先输出 31，改动后输出 42，旧描述符仍能读到首个映像。两种二代解释器的重建由[跨代回归](../tests/bootstrap_interpreter_stages.rs)检查。

## 从旧驱动升级

以 `5c3ab1e` 的旧驱动为例。它可打包新源码，但旧前端不认识新增的宿主操作。先由旧驱动构建新版独立原生编译器，再用该编译器生成新版驱动。以下命令要求环境变量 `OLD_DRIVER` 指向旧驱动的绝对路径，工作目录为新版仓库根目录。

```sh
set -eu
d=$(mktemp -d)
isolated() { env -i PATH=/nonexistent "$@"; }
isolated "$OLD_DRIVER" pack --native -o "$d/native.xeno"
isolated "$OLD_DRIVER" build "$d/native.xeno" -o "$d/compiler"
isolated "$OLD_DRIVER" pack --driver -o "$d/driver.xeno"
isolated "$d/compiler" < "$d/driver.xeno" > "$d/driver1"
chmod 700 "$d/driver1"
isolated "$d/driver1" pack --driver -o "$d/repacked.xeno"
cmp "$d/driver.xeno" "$d/repacked.xeno"
isolated "$d/driver1" build "$d/repacked.xeno" -o "$d/driver2"
isolated "$d/driver2" build "$d/repacked.xeno" -o "$d/driver3"
cmp "$d/driver2" "$d/driver3"
isolated "$OLD_DRIVER" bootstrap -o "$d/toolchain"
isolated "$d/driver3" build "$d/toolchain" --locked --offline -o "$d/xeno1"
isolated "$d/xeno1" build "$d/toolchain" --locked --offline -o "$d/xeno2"
cmp "$d/xeno1" "$d/xeno2"
test "$(isolated "$d/xeno2" run examples/offline --locked --offline)" = 42
```

升级实测两代驱动、两代完整工具链各自逐字节相同，新驱动也与从新版 Rust 种子启动的二代结果相同。此流程仍需要宿主内核、文件系统、命令解释器和 `chmod` 等工具。
