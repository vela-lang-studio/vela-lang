# 自举项目初始化、依赖编辑和版本更新

[Xeno 编辑器](../bootstrap/project/edit.xeno)为项目驱动生成清单、入口文件和锁文件内容。所有入口只返回新字节。这里验收 [V10、V11、V12](requirements.md) 的项目逻辑。目录创建、持锁、文件替换和回滚由调用者负责，文件发布需另外验证。

## 输入与输出

参数默认使用 `&Vec<i64>` 表示 UTF-8 字节，每个字节占一个元素。两个开关 `library` 和 `update` 为 `bool`。各函数返回 `Vec<i64>`。错误先输出 `#error project` 和具体原因，随后终止。

| 入口 | 工作 |
| --- | --- |
| `project_init_manifest(name)` | 检查包名，生成版本 `0.1.0` 和空依赖表 |
| `project_init_source(library)` | 生成显式返回 `42` 的应用，或带 `ensures result == 42;` 的公开库函数 |
| `project_previous(root)` | 枚举根目录，仅确认缺少 `Xeno.lock` 时返回 `[-1]`，存在则读取原始字节 |
| `project_add(manifest, name, path, requirement)` | 新增一个直接依赖，返回新清单。空路径表示版本库，非空路径允许留空版本约束 |
| `project_remove(manifest, name)` | 只删除已存在的直接依赖及其字段，返回新清单 |
| `project_plan(root, manifest, previous, update)` | 验证旧锁并从给定清单计算完整可达图，返回锁内容 |

初始化时应在验证包名后检查目标目录，保护已有清单、锁和两种源码入口。其余编辑先保存原始清单和旧锁，使用增删函数生成候选清单，再用该候选和原始旧锁调用 `project_plan`。只有完整计划成功后才能发布。调用者不得把读取错误转换成缺锁标记。项目层不会再次从磁盘打开根清单，也不会依据旧锁路径打开未被新图请求的包。

## 清单

编辑器使用[锁定加载器的语法范围](bootstrap-project.md#清单和锁的范围)。已有表格位置和依赖范围来自同一个清单解析器。重复引用、非法包名、错误版本和未知字段都会阻止编辑。新增项写入现有 `[dependencies]`，缺少时在末尾创建。普通键、内联依赖和独立的 `[dependencies.name]` 都可删除。被删除条目内部和行末的注释移到文件末尾，保留路径字符串中的字面 `#` 和注释的区别。统一的 LF 或 CRLF、UTF-8 BOM 以及末尾有无换行的习惯保留。注释位置和表格周围的空白可能与种子不同。

支持相对根清单目录的路径，包括前导 `../`、空格、重复斜杠和 `./`。拒绝指回根目录、绝对路径及在普通目录名后使用 `..`。直接写入的路径暂不支持控制字符、双引号或反斜杠。命令行应拒绝显式提供的空路径或空版本，避免和省略参数混淆。单次清单编辑不检查库文件是否存在，完整计划会检查新图中的所有包。

## 版本选择

- `update = false` 首先固定仍满足约束的已有版本，穷尽新依赖的可行选择后才放宽旧版本。第二轮仍优先尝试原选择。若先尝试的版本较低，拒绝它后还要检查高版本，再依次向下选取。两轮共用读过的目录、包信息与摘要。
- `update = true` 同样检查旧锁的结构、来源、版本、摘要格式、顺序和可达性，然后重新选择兼容版本，允许更新本地版本库内容的摘要。没有已有锁时，两种工作方式都使用[首次建锁](bootstrap-lock.md)的选择规则。
- 普通解析选中相同版本库来源时，原清单和源码的摘要必须匹配。兼容旧版本缺失、读取失败、格式错误或摘要不符都会终止。删除失效依赖后不再可达的目录无需读取。路径库保持可编辑。
- 图未变时返回原始锁字节，包括自定义注释。图变化时重新写出确定的包顺序与直接边。程序仍须另行检查或验证，锁文件只说明包的选择。

例如已有 `units 1.0.0`，而 `zoom 1.2.0` 要求 `units 1.9`，`zoom 1.1.0` 允许 `units 1`。添加 `zoom@1` 会选 `zoom 1.1.0`，保留 `units 1.0.0`。指定 `zoom@=1.2.0` 才需要重新选择 `units`。

## 复验与架构复查

在 Linux x86-64 的仓库根目录运行。需要可离线构建的种子、Python、GNU binutils、GCC、Clang 和项目测试用的 Z3。

```sh
set -eu
cargo fmt --check
cargo clippy --release --locked --offline --test bootstrap_lock --test bootstrap_project -- -D warnings
cargo test --release --locked --offline --test bootstrap_lock --test bootstrap_project \
    --test project --test project_deps --test project_driver --test project_libraries --test project_tests
CC=clang cargo test --release --locked --offline --test bootstrap_lock --test bootstrap_project both_second_generation
```

本轮共 145 项通过，Clang 另行复跑五项跨代测试。[编辑测试](../tests/bootstrap_project/edit.rs)对照种子模板、路径规范化、锁字节和实际的版本回退。直接 ELF 和经 C 构建的二代编译器分别生成编辑与解析程序。从初始化到恢复依赖的完整序列重建了[离线样例清单](../examples/offline/Xeno.toml)。替换被锁定的源码后，两个产物都只输出摘要错误，并以状态 1 退出。

额外本地抽样让五个版本库各提供 `1.0.0`、`1.5.0` 和 `1.9.0`，先固定两个叶子库的版本，再增加含版本冲突和环的请求。通过种子解释器运行 Xeno 解析器，按实际请求提供临时目录中的内容。2,048 组里有 1,400 组保留两个旧版本，454 组需要放宽，合计 1,854 份锁与种子逐字节相同，其余 194 组双方均拒绝。此抽样没有纳入日常回归。

架构复查将清单定位放回已有解析器，把锁更新和首次建锁收敛到同一份候选选择与回退逻辑。复查还发现空的 `path:` 和绝对路径原本可以进入后续文件读取，现在在锁结构检查中直接拒绝。此处没有证明搜索完备性、终止上界或文件系统并发正确性。极端冲突仍可能触发组合搜索。
