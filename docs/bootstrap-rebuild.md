# 用 Xeno 一次重建三代工具链

在 Linux x86-64 的源码仓库根目录，用已有的自举 `xeno` 或[最小项目驱动](bootstrap-driver.md)运行 `bootstrap --rebuild -o 新目录`。三次打包、编译和链接都由 Xeno 完成。可安装文件是新目录下的 `xeno`，可单独移出目录运行。只需要生成七包源码时仍用 `bootstrap -o 新目录`。

[引入 `io::write_err` 后的升级](error-stream.md#升级)需要先组装含有新内建函数的最小驱动。`bootstrap --rebuild` 已包含这一步。只执行 `bootstrap -o` 得到新项目后继续用旧工具编译，遇到新内建函数时会失败。

只在需要重放三个受证函数时使用另一个入口 [`bootstrap --replay-core`](bootstrap-replay-core.md)。它需要统一工具和 Lean，每次生成一代。

## 复现

`X` 应指向支持这条命令的自举程序。没有现成工具时，先用 [Rust 种子冷启动](bootstrap-toolchain.md#构建和复验)。若只有较老的自举工具，可先按[逐代升级](bootstrap-output.md)组装当前提交的项目驱动。冷启动、独立复验和常规重建的依赖不同。

```sh
set -eu
d=$(mktemp -d)
env -i PATH=/nonexistent "$X" bootstrap --rebuild -o "$d/新工具"
r="$d/新工具"
for i in 2 3; do
    diff -r "$r/stage1/project" "$r/stage$i/project"
    cmp "$r/stage1/xeno.o" "$r/stage$i/xeno.o"
    cmp "$r/stage1/xeno" "$r/stage$i/xeno"
done
cmp "$r/stage3/xeno" "$r/xeno"
env -i PATH=/nonexistent "$r/xeno" build "$r/stage3/project" --locked --offline -o "$d/next"
cmp "$r/xeno" "$d/next"
test "$(env -i PATH=/nonexistent "$d/next" run examples/offline --locked)" = 42
```

第一条 Xeno 命令在成功时打印 `rebuilt xeno (3 identical generations)`。后面的 `diff` 和 `cmp` 独立检查实际文件，第四代改走默认应用构建以对照显式链接。`env`、外壳和文件对照工具只用于这个示例。重建命令本身不查找外部程序。

## 代际关系

| 运行中的工具 | 负责生成的内容 |
| --- | --- |
| 已有自举工具 | 读取当前检出的模块清单，生成 `driver.xeno`，编译并链接成 `driver` |
| 新的 `driver` | 在 `stage1` 中组装[七包项目](../bootstrap/toolchain)、生成 `xeno.o`，再独立链接成 `xeno` |
| `stage1/xeno` | 从检出的模块重新生成 `stage2`，与第一代逐项对照 |
| `stage2/xeno` | 重新生成 `stage3`，同样与第一代对照 |
| 已有自举工具 | 仅在全部一致后，将刚核对的第三代映像用 [`fs::create`](host.md#路径和发布) 独占发布到顶层 |

[编排代码](../bootstrap/cli/rebuild.xeno)只通过参数列表启动刚生成的程序。每代显式执行 `bootstrap -o`、`build --locked --offline --emit obj -o` 和 `link --emit exe -o`。这条路径不读取应用缓存。子进程应成功退出且标准输出为空。核对范围为根清单、根锁、应用源码、清单中各库的清单和源码、完整目标文件与完整程序。重建的最小驱动可以与启动工具不同，允许更新编译器。

## 结果和边界

在 `0a72f5e` 上，从最小驱动、直接自举工具、GCC 和 Clang 优化过的工具分别开始，四次都与独立生成的项目一致。输出路径带有中文、空格和末尾斜杠。运行环境没有可用的工具搜索路径。每次还比较了第四代，运行离线项目得到 42。另用[冷启动脚本及两种 C 编译器](bootstrap-toolchain.md)交叉检查重建结果。以下摘要仅适用于该次源码和工具组合。

| 产物 | 字节数 | SHA-256 |
| --- | ---: | --- |
| 每代 `xeno.o` | 1,589,360 | `5dea48dc2ae352ab0dd4ea98ec4c780087a3690732f0fe4287ed1a2dbf972da7` |
| 最终 `xeno` | 1,589,248 | `1e3446e47b1e9d1b7c3682469faa019261d66abd0706efa3043a7568a815c49e` |

- [回归测试](../tests/selfhost/toolchain/rebuild.rs)覆盖旧目录、缺失源码、错误参数和库源码漂移。即使只多了一个空行，也会报告不一致的文件并终止。失败时已生成的阶段保留，重新尝试需换一个新目录。
- 使用可信且在重建期间稳定的检出目录、起始工具和私有输出路径。阶段程序会被执行。各阶段的源文件按需重读，没有对抗并发写入或证明启动工具可信。独占发布只针对最后一个文件，整个目录没有断电事务。
- 这次验证了原生工具链的自举固定点。首次从零构建仍须引入种子。JIT、求解、手证和经 C 优化分别依赖 Node、Z3、Lean 及其资源限制工具、宿主 C 编译器。参见[日用能力](bootstrap-readiness.md)、[受证范围检查](bootstrap-verified-core.md)和[完整需求](requirements.md)。
