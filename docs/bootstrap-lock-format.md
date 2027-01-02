# 锁格式号和包排列

`Xeno.lock` 的格式号仍为整数 1。自举工具读取种子接受的等值 TOML 整数，生成新锁时统一写 `format = 1`。非规范包排列仍会阻止普通构建，需要先检查旧图、清单和本地包，再决定是否运行显式编辑或更新。

## 格式号

| 输入 | 结果 |
| --- | --- |
| `1`、`+1` | 接受 |
| `0b1`、`0o01`、`0x000_01`、`0b0_0_1` | 接受。进制前缀须用小写，前导零之间和末位 1 前可有单个下划线 |
| `01`、`0_1`、`+0x1`、`0X1`、`0b_1`、`0o0__1`、`0x1_` | 拒绝。符号、前导零、前缀或下划线位置非法 |
| `-1`、`0`、`2`、`0x10000000000000001`、`1.0`、`1e0`、`"1"`、`true` | 拒绝。只接受数值为 1 的整数 |

[解析器](../bootstrap/project/graph.xeno)直接扫描这个值允许的字符序列，再按原规则检查行尾、空白和注释。没有将输入先转成定宽整数的步骤。超长整数不会因截断而被当成 1。

若包、版本、来源、摘要、依赖边和规范排列都未变化，`--locked` 和无变化的 `update` 保留原始锁字节，包括拼写、注释、制表符和 CRLF。已有[缓存](../bootstrap/cli/toolchain/cache/project.xeno)和[会话](../bootstrap/cli/session.xeno)按锁原文识别快照。只把 `1` 改成 `+1` 也会更换缓存键并重置会话复用。再次构建同一快照可以复用。

## 什么情况下可以重排

根包必须是最后一项。每条边的目标必须已经出现，每个包的直接依赖按名称严格递增，包名不得重复。普通读取还要求从根按依赖名深度优先遍历时，完成各包的先后顺序与锁中的记录一致。

| 命令 | 只有排列不同且仍是完整拓扑序时的行为 |
| --- | --- |
| `check`、`tree`、`lock`、`build` 加 `--locked` | 种子和自举都拒绝，保留原锁 |
| 上述命令不加 `--locked` | 自举拒绝改写已有锁。种子在重新解析成功后会写回规范顺序 |
| `add`、`remove` | 显式修改清单后重新解析，仍按原策略优先保留满足约束的供应包版本，并检查该来源的原摘要 |
| `update --offline` | 按当前清单与本地目录重新选版、重算摘要并生成规范顺序。原来固定的版本可能改变 |

[编辑规划器](../bootstrap/project/edit.xeno)只把旧锁用作历史记录。旧图必须全部可达。因为依赖只能指向更早的包，只要每个非根包都至少有一个更晚的使用者，沿使用者向后就一定到达唯一的根。检查只需逐条标记直接依赖，再检查所有非根包。无序或重复的直接边、环、孤立包、错误来源和非法摘要仍会阻止编辑。新路径来自当前清单和版本库，旧的本地路径不会用于打开文件。

[历史拼写的限制](bootstrap-lock-recovery.md)仍然适用。旧名成为保留字或旧摘要含大写十六进制字符时，自举只允许显式更新处理。实测删除供应包的最后一条引用时，种子可以移除大写摘要的旧项，自举在读取旧锁时即拒绝。仍要使用的同一来源内容已变化时，两个工具的增删命令都拒绝。`update` 会采用当前内容，执行前应自行核实来源。

## 复验

从仓库根目录执行。`X` 指向自举工具的绝对路径，`TMPDIR` 选用仓库之外的构建盘。例子只处理副本，包排列的变动仅交换两个互不依赖的包。

```sh
set -eu
d=$(mktemp -d)
cp -R examples/offline "$d/demo"
(
    cd "$d/demo"
    sed -i 's/format = 1/format = 0x0_1 # keep/' Xeno.lock
    cp Xeno.lock saved
    "$X" check --locked --offline
    "$X" update --offline
    cmp saved Xeno.lock
    "$X" init --lib alpha
    "$X" add alpha --path alpha --offline
    cp Xeno.lock ordered
    python3 -B - <<'PY'
from pathlib import Path
path = Path("Xeno.lock")
parts = path.read_text().split("[[package]]")
assert 'name = "alpha"' in parts[1] and 'name = "units"' in parts[2]
parts[1], parts[2] = parts[2], parts[1]
path.write_text("[[package]]".join(parts))
PY
    cp Xeno.lock swapped
    if "$X" check --locked --offline >out 2>err
    then
        exit 1
    fi
    cmp swapped Xeno.lock
    "$X" update --offline
    cmp ordered Xeno.lock
    test "$("$X" run --locked --offline)" = 42
)
```

[整数验收](../tests/selfhost/edits/format.rs)同时运行种子和重建后的自举驱动。[旧图验收](../tests/selfhost/edits/order.rs)还提供兼容的新版供应包，检查固定版本缺失或内容变动时的拒绝行为。按[测试约定](testing.md)隔离缓存后运行。

```sh
cargo test --offline --locked --test selfhost -- edits:: toolchain::cache:: toolchain::session:: toolchain::a_locked_multi_package an_independent_driver_rebuilds_itself a_second_generation_driver_resolves_then_reopens
cargo test --offline --locked --test bootstrap_lock --test bootstrap_project --test bootstrap_project_native --test bootstrap_project_tests --test project --test project_deps --test project_driver --test project_libraries --test project_tests --test packaging
CC=clang cargo test --offline --locked --test bootstrap_lock --test bootstrap_project both_second_gen
```

2027-01-02 在 Linux x86-64 上前两组通过 216 项，Clang 另复跑 5 项。旧工具启动的三代重建和独立再打包构建得到相同映像，SHA-256 前缀为 `e608f5ee3933`。直接原生、GCC、Clang 构建的三种工具通过[日用验收](../scripts/bootstrap-daily.py)，九种产物逐字节一致。

额外差分包括 3,934 种格式输入，种子和自举都接受其中 118 种。[穷举回归](../tests/selfhost/edits/order.rs)固定五个包的先后次序，枚举十条可能前驱边的全部 1,024 种组合，独立从根遍历得到 315 个全可达图和 709 个不可达图。两个工具的显式更新结果与遍历一致，失败时未改原文。三种自举工具还分别与种子对照 48 套项目状态下的三项显式编辑，退出状态、清单和锁字节都一致。另外在精简驱动和三种工具中运行 28 个构建会话，共完成 168 次有效请求，随后 28 次非法格式请求都使会话停止，且保留上次成功产物。这些样本不涵盖上文单列的历史拼写差异，也不构成任意依赖图或任意 TOML 的正确性证明。
