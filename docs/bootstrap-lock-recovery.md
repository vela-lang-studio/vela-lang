# 离线更新时恢复历史锁

在 `1341d1a` 上，旧锁里的包名一旦成为保留字，即使开发者已改正全部清单和源码，自举工具仍会拒绝 `update`。含大写十六进制摘要的锁也有相同问题。`94d09ed` 让[自举项目驱动](bootstrap-driver.md)能在显式 `update` 时读完这两类旧图，按当前清单、路径库和本地版本库重新求解。本文记录 [V10、V11、V12、V16、V18](requirements.md) 的验收范围。

## 何时运行更新

先核对项目清单和 `vendor/` 内容。包改名时要同步改写依赖键、包自己的 `name`、源码引用和相应的版本库目录。随后运行 `xeno update 项目目录 --offline`。更新会重选整个依赖图，也会接受同版本库文件的内容变动。若变动不在预期内，应先恢复供应包文件。成功后用 `xeno check 项目目录 --locked --offline` 核对新锁。更新命令只使用本地文件，省略 `--offline` 也不会联网。

以下命令从仓库根目录执行，`X` 指向含本次修改的统一自举工具绝对路径。`TMPDIR` 选用仓库之外的构建盘。示例直接改写临时副本中的锁，模拟已经完成源码改名、旧依赖路径也已消失的状态。

```sh
set -eu
d=$(mktemp -d)
cp -R examples/offline "$d/demo"
export XENO_CACHE_DIR="$d/cache"
mkdir -m 700 "$XENO_CACHE_DIR"
sed -i -e 's/name = "answer"/name = "mem"/' -e 's/path:scale/path:missing/' "$d/demo/Xeno.lock"
cp "$d/demo/Xeno.lock" "$d/old"
if "$X" check "$d/demo" --locked --offline > "$d/error" 2>&1; then exit 1; fi
grep -F '#error project invalid package name' "$d/error"
cmp "$d/old" "$d/demo/Xeno.lock"
"$X" update "$d/demo" --offline
cmp examples/offline/Xeno.lock "$d/demo/Xeno.lock"
cmp examples/offline/Xeno.toml "$d/demo/Xeno.toml"
"$X" check "$d/demo" --locked --offline
test "$("$X" run "$d/demo" --locked --offline)" = 42
```

## 接受与拒绝矩阵

下表描述自举工具。恢复旧锁的各项都假定所列条件以外的输入有效。命令不修改库内容。`add` 和 `remove` 只在一次完整编辑成功后才发布清单与锁。

| 当前清单和本地包 | 现有锁 | 常规检查与编辑 | 显式 `update` |
| --- | --- | --- | --- |
| 当前包名均合法，旧路径已失效 | 旧名符合 ASCII 标识符拼写，但现为保留字 | `check`、`lock`、`--locked`、`add` 和 `remove` 均拒绝并保留原文 | 接受旧标识符，按当前清单重新确定名称、路径与直接依赖 |
| 包和源文件未变 | 64 个十六进制字符，含 `A–F` | 不作为有效摘要使用 | 读取当前文件并重算小写摘要 |
| 供应包文件已经变化 | 旧摘要为合法十六进制串 | 锁定构建拒绝。保留该供应包的依赖编辑同样不能接受旧摘要 | 用当前文件重算。测试核对新摘要与改动前的小写摘要不同 |
| 当前清单含保留字或非法版本约束 | 旧锁在其他方面可恢复 | 拒绝 | 拒绝，原锁和清单不变 |
| 当前清单合法 | 包名含斜杠、绝对路径、供应来源错配、非十六进制或长度错误的摘要、非法版本、无序直接边 | 拒绝 | 拒绝，原锁和清单不变 |
| 图与文件仍匹配，重新求解未改变选择 | 有效锁带注释或非规范空白 | 可锁定读取 | 保留原锁字节及注释 |

`update --locked` 仍然冲突。与 [Rust 种子](packages.md)有几处差异。种子在常规解析和依赖编辑时也能读取符合标识符拼写的旧名。自举工具只允许显式更新处理这些旧名。自举的显式编辑现在也能读取所有包可达且每个依赖都在使用者之前的其他排列。普通加载仍要求规范顺序。格式号允许 `+1`、`0x1` 等整数写法。详见[锁格式号和包排列](bootstrap-lock-format.md)。

## 版本选择与复验

`add dep --path dep` 不指定版本时，可以接入 `1.2.3-rc.2+local` 这样的路径库。显式 `--version '*'` 或 `--version '1.2'` 会排除该预发布版。`>=1.2.3-rc.1, <1.2.3` 接受它，`>=1.2.3-rc.10` 拒绝它。`=1.2.3-rc.2+other` 匹配时忽略构建元数据，锁中保留实际包的完整版本。

[依赖编辑回归](../tests/selfhost/edits.rs)从命令行对照种子和三代重建的驱动，交叉检查生成的锁。成功后删除依赖并核对原始锁。失败时核对状态、原因和原文件。[恢复回归](../tests/selfhost/edits/recovery.rs)还把旧图改成只能通过路径库间接访问供应包的形状，检查更新后恢复当前清单要求的直接边。

```sh
cargo test --offline --locked --test selfhost edits::
cargo test --offline --locked --test bootstrap_lock --test bootstrap_project --test bootstrap_project_native --test bootstrap_project_tests --test project --test project_deps --test project_driver --test project_libraries --test project_tests
cargo test --offline --locked --test packaging
CC=clang cargo test --offline --locked --test bootstrap_lock --test bootstrap_project both_second_gen
```

在 Linux x86-64 上，前三组共 190 项通过，Clang 另外复跑 5 项。额外做了 2,192 组本地版本约束抽样，包含部分版本、通配符、预发布、构建元数据、版本字段溢出和比较项数量边界。修改前后均有 703 组双方生成的锁逐字节相同，1,489 组双方拒绝。抽样未覆盖全部输入。旧版统一工具启动[三代重建](bootstrap-rebuild.md)并独立再打包构建，四次映像均为 1,617,920 字节，SHA-256 前缀为 `8d89106ddbe7`。直接原生、GCC、Clang 三款工具通过[日用验收](bootstrap-readiness.md)，九份产物逐字节相同。

## 架构复查

[锁解析器](../bootstrap/project/graph.xeno)保留统一的字段、图、来源和版本检查。常规读取只走严格入口。[更新规划器](../bootstrap/project/edit.xeno)仅在显式更新时允许旧拼写，旧图用于验证和最终字节保留判断。此时传给[依赖解析器](../bootstrap/project/lock.xeno)的旧版本选择表为空，旧路径不参与读取。当前清单和新锁的名字、摘要仍走严格检查。独立复核检查了这条调用链、依赖图可达性和直接边变化。未增加平台、外部依赖或新的锁格式。现有证据覆盖命令与文件行为，未证明任意依赖图上的求解正确性，也不能用内容摘要判断供应方身份。
