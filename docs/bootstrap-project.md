# 用 Xeno 加载已锁定的离线项目

[加载器](../bootstrap/project/loader.xeno)的入口是 `project_bundle(root: &Vec<i64>) -> Vec<i64>`。传入项目目录的 UTF-8 字节，得到可直接交给自举前端的多包源码。它只读 `Xeno.lock` 中已有的选择，重新检查每个请求者的清单、每条直接依赖与版本库摘要。缺锁、错锁和读失败会输出以 `#error project ` 开头的原因并终止，不会返回残缺的源码。此路径不写文件、不枚举版本、不联网。

这里覆盖 [V05、V10、V11、V12](requirements.md) 的锁定加载阶段。独立测试使用 Xeno 编写的[读取夹具](../tests/bootstrap_project/files.xeno)和[测试入口](../tests/bootstrap_project/bundle.xeno)。真实文件系统操作、前端对可见性的检查和最终执行需分别验收。下面的对照未证明加载器正确，也未完成验证器自举。

## 输入与信任

- 根目录可以是 `.` 或绝对路径。根包使用 `src/main.xeno`，依赖使用 `src/lib.xeno`。双入口根包选择应用，此入口仅接收应用。[驱动](bootstrap-driver.md)使用 `project_bundle_for` 自动选择已有库，传入 `--lib` 强制读取根库。函数签名、是否定义 `main` 及跨包访问权限由编译器检查。
- 宿主的 `project_read(path: &Vec<i64>) -> Vec<i64>` 返回原始字节，空文件返回空向量，失败只返回 `[-1]`。要求宿主只读普通文件，拒绝路径中的 NUL 和任一符号链接。加载器检查 UTF-8。每个字节占一个 `i64` 元素。
- 宿主的 `project_checksum(manifest: &Vec<i64>, source: &Vec<i64>) -> Vec<i64>` 依次处理清单、源码。每段先取原始字节数的 64 位小端表示，再取原文。拼接后计算 SHA-256，返回 64 个小写十六进制字符。加载器用同一份字节核对摘要和封装源码。信任宿主给出的读取结果、摘要实现和项目提供的锁。分次读取多个文件没有跨文件原子快照。
- 测试入口通过标准输入传入路径、内容和预期摘要，逐次断言真实请求的路径和摘要输入，成功时要求恰好读完。每段前的两字节小端长度以及读失败标记 65535 仅用于夹具。

## 清单和锁的范围

[清单解析器](../bootstrap/project/manifest.xeno)读取 `package` 的 `name`、`version` 和可选的 `dependencies`。依赖可以是版本字符串，也可以由 `path`、`version` 或两者共同声明。显式的 `[package]`、`[dependencies]`、`[dependencies.scale]` 表与顶层点键、内联表都可使用。下面两份清单可分别替换[离线样例的根清单](../examples/offline/Xeno.toml)，原锁仍然有效。

```toml
package.name = "answer"
package.version = "0.1.0"
dependencies.scale.path = "scale"
dependencies.units = "^1.0"
dependencies.scale.version = "^1.0"
```

```toml
package = { name = "answer", version = "0.1.0" }
dependencies = {
    scale = { path = "scale", version = "^1.0" },
    units.version = "^1.0",
}
```

点键的各段可用引号包围。顶层键必须写在第一个表头之前。`[dependencies]` 表内也可使用 `scale.path` 和 `scale.version`。同一依赖的两个字段可以隔着其他声明。内联表允许换行、注释和尾逗号，条目间仍须有逗号。内联表闭合后不能再给它补字段。点键定义过的表不能再用同名表头重开。重复定义、未知键或缺少必需字段都会失败。

支持 UTF-8 BOM、LF、CRLF、[带转义的键和字符串、字面串及多行值](bootstrap-strings.md)。包名解码后必须为 ASCII 标识符，排除关键字、类型和内建模块。版本库包的摘要包含清单原文，即使仅改变写法，已有摘要也会失效。

锁格式是 `format = 1` 和一组 `[[package]]`，每项要有名字、版本、来源及直接依赖数组。数组允许分行、注释和尾逗号。来源为根包 `.`、可编辑库 `path:相对位置` 或本地版本库 `vendor:包名/完整版本`。只有版本库有必填的 `checksum`。版本库在根目录的 `vendor/` 下。路径依赖相对声明它的清单计算，支持开头的 `../`、`./` 和重复斜杠。拒绝绝对依赖路径、指回根目录的路径和同一声明中普通目录名之后的 `..`，避免折叠未访问的目录。

完整版本按三个 `u64` 数字段、可选预发布标识和构建元数据解析。约束支持默认兼容范围、`^`、`~`、比较操作、部分版本、`*`、`x`、`X` 和最多 32 项逗号连接的比较。比较时忽略构建元数据，预发布需有同一数值版本的显式预发布请求。清单身份与锁中版本仍逐字节比较。

## 图顺序与源码位置

先检查锁中每个包名唯一，每条直接边按名严格递增且只能指向更早的包。再以显式栈从根出发，按名深度优先遍历，完成顺序必须与锁完全一致。这样能拒绝脱离根的额外包和错误的顺序。随后逆序检查根及各依赖。只有先核准所有请求者对某个包的路径、版本、来源和直接边，才读取该包。源码按原文暂存，再按锁顺序封装。存储量随锁、边和源码总量增长。

输出以 `#!xeno-project-v1` 和包数各占一行。每个包先写一行包名、源码字节数、直接依赖数及对应的零起始包编号，各字段以单个空格分隔。随后写原文，再写一个 LF，无论原文是否本来就以换行结尾。前端中的下一个文件起点增加前一文件的字节数加一。没有依赖时直接以数量 `0` 结束该行。

[离线样例](../examples/offline)的输出共 301 字节。编号 0 为 `units`，编号 1 为 `scale` 且依赖 0，编号 2 为 `answer` 且依赖 1 和 0。直接边保留按包名排序的顺序。把锁中 `units` 的摘要首位改掉后，两个第二代编译器生成的加载程序都以状态 1 退出，只输出 `#error project vendor checksum mismatch for vendor:units/1.2.0` 和一个 LF。

## 复验和架构复查

### 点键和内联表

[锁定加载](../tests/bootstrap_project.rs)、[首次建锁](../tests/bootstrap_lock.rs)和[编辑](../tests/bootstrap_project/edit.rs)使用同一个解析器。复查发现按依赖名到最后一个字段整段删除会误删中间的包字段或其他依赖。现在解析器按原文记录各次声明的位置，编辑器仅替换相应范围。点键按包名索引，每次命中后逐字节核对。刻意让 `Aa` 和 `BB` 使用相同散列值并交错声明时，路径和版本仍各自对应正确的依赖。锁格式、版本选择、路径检查和摘要输入均保持原样。

[命令行回归](../tests/selfhost/edits.rs)对三种清单分别建锁、删除和加回路径库与版本库。每步都与种子比较清单内容和锁字节，再交叉读取对方的锁。16 种非法声明分别经 `check --locked`、`remove`、`update` 拒绝，原清单和锁保持不变。

```sh
cargo test --locked --offline --test bootstrap_project --test bootstrap_lock
cargo test --locked --offline --test selfhost edits::
CC=clang cargo test --locked --offline --test bootstrap_project --test bootstrap_lock both_second_generation
```

在 `9a7e652` 加上本轮项目模块改动后，[七包工具链](bootstrap-toolchain.md)连续三代与保留对象后独立链接的程序逐字节相同。将这份工具链的根依赖分别改成点键和多行内联表，六个依赖包改用内联表。每种写法以独立空缓存连续构建两次，四个程序仍与原程序一致。离线样例改用点键根清单和内联表路径库后，`verify --total` 通过 8 条标量义务，直接原生、解释器、JIT 和独立 Wasm 均输出 `42`。

### 原始加载器的复验

在 Linux x86-64 的仓库根目录运行。需要可离线构建的种子依赖、Python、GNU binutils、C 编译器和[项目回归所用工具](../README.md)。

```sh
set -eu
cargo fmt --check
cargo clippy --release --locked --offline --test bootstrap_project -- -D warnings
cargo test --release --locked --offline --test bootstrap_project --test project --test project_deps \
    --test project_driver --test project_libraries --test project_tests
CC=clang cargo test --release --locked --offline --test bootstrap_project both_second_generation
```

本轮 16 项[加载器回归](../tests/bootstrap_project.rs)与 96 项种子项目回归通过。跨代用例先用种子生成第一代，再用它编译本身，分别用直接 ELF 二代和 C 二代编译加载器。实际运行时 `PATH=/nonexistent`，宿主另行编译生成的 C。GCC 与 Clang 都通过。另在本机将 19 个完整版本与 770 条约束组合，共 14,630 组，通过种子解释器运行加载器，接受或拒绝均与种子 `semver` 结果一致。该组为额外抽样，回归中保留通配、预发布、越界及组合比较的代表例。

架构复查发现逐包扫描包名和逐边扫描清单请求在宽图中会重复比较。改为在读取锁时创建包名索引，冲突时逐字节确认，清单请求在已排序的直接边上二分查找。故意取消精确比较时，`Aa` 与 `BB` 的回归会误报重名。恢复比较后，两个库即使清单顺序反转仍匹配各自的版本和源文件。极端的散列碰撞仍可能退化。错误边回归给夹具只提供根文件，防止无效的锁引发额外依赖读取。

## 加载耗时

[测量程序](../benchmarks/bootstrap_project.py)生成一个应用和零至 383 个直接路径库。各包版本为 `1.0.0`，约束为 `^1.0`。逐组交替运行索引前的 `471900a` 和索引后的 `90ac6d8`，各预热一次，再测 31 次，逐次对照完整输出。下表为实际耗时中位数，单位为毫秒。三列区分用哪一代编译器构建加载程序，均运行同一个 Xeno 加载算法。

| 总包数 | 种子直接 ELF，前 → 后 | 自举二代直接 ELF，前 → 后 | 自举二代 C 经 GCC -O3，前 → 后 |
| ---: | ---: | ---: | ---: |
| 1 | 2.501 → 2.364 | 2.456 → 2.962 | 4.683 → 3.768 |
| 8 | 4.205 → 4.579 | 5.537 → 6.168 | 3.051 → 3.531 |
| 32 | 11.211 → 10.990 | 15.554 → 13.081 | 4.146 → 3.530 |
| 128 | 61.502 → 36.815 | 54.280 → 39.332 | 5.461 → 3.532 |
| 384 | 180.311 → 109.177 | 238.864 → 119.338 | 15.169 → 6.974 |

机器为 i5-14490F，Linux x86-64，逻辑 CPU 4，rustc 1.99.1，GCC 15.2。小图存在退步。并发构建期间耗时波动较大，384 包二代直接 ELF 范围从 184.704–468.047 变为 71.073–362.275 毫秒，对应子进程用户态与内核态合计 CPU 时间中位数从 182.678 变为 71.066 毫秒。测量包含启动、从标准输入读取夹具和输出源码包，不含实际目录查找、版本库摘要计算及后续编译。这个对照不能说明与 Rust 的编译速度差距。

在含上述两个提交的仓库中运行以下命令。按机器可用 CPU 调整 `taskset` 参数。

```sh
set -eu
cargo build --release --locked --offline --bin xeno
seed="${CARGO_TARGET_DIR:-target}/release/xeno"
d=$(mktemp -d "${CARGO_TARGET_DIR:-target}/project-loader.XXXXXX")
scripts/bootstrap-native-source.py > "$d/elf.xeno"
scripts/bootstrap-native-source.py --c > "$d/c.xeno"
for mode in elf c; do
    "$seed" build "$d/$mode.xeno" -o "$d/$mode-1"
done
PATH=/nonexistent "$d/elf-1" < "$d/elf.xeno" > "$d/elf-2"
chmod +x "$d/elf-2"
PATH=/nonexistent "$d/c-1" < "$d/c.xeno" > "$d/c-2.c"
gcc -std=c11 -O3 -Isrc/backends/c "$d/c-2.c" -o "$d/c-2"
for rev in 471900a 90ac6d8; do
    git show "$rev:bootstrap/project.xeno" > "$d/loader.xeno"
    cat tests/bootstrap_project/files.xeno tests/bootstrap_project/bundle.xeno >> "$d/loader.xeno"
    "$seed" build "$d/loader.xeno" -o "$d/seed-$rev"
    PATH=/nonexistent "$d/elf-2" < "$d/loader.xeno" > "$d/elf-$rev"
    chmod +x "$d/elf-$rev"
    PATH=/nonexistent "$d/c-2" < "$d/loader.xeno" > "$d/loader.c"
    gcc -std=c11 -O3 -Isrc/backends/c "$d/loader.c" -o "$d/c-$rev"
done
for mode in seed elf c; do
    taskset -c 4 python3 -B benchmarks/bootstrap_project.py "$d/$mode-471900a" "$d/$mode-90ac6d8"
done
```
