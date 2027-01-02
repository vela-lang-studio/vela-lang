# 添加和移除离线依赖

`xeno add` 和 `xeno remove` 编辑根包的 `Xeno.toml`，解析完整依赖图并同步 `Xeno.lock`。命令成功时安静退出。用 `xeno tree --locked` 查看结果，用 `xeno check --locked` 检查源码。所有依赖都来自本机，`--offline` 可省略。

```text
xeno add NAME --path DIR [--version REQ] [--project PATH] [--offline]
xeno add NAME@REQ [--project PATH] [--offline]
xeno add NAME --version REQ [--project PATH] [--offline]
xeno remove NAME [--project PATH] [--offline]
```

- `--project` 接受应用目录、[库目录](project-libraries.md)或该目录中的 `Xeno.toml`，省略时使用当前目录。每次处理一个直接依赖。`--locked` 用于读取已锁定的项目，不能和增删操作同时使用。
- `--path` 接受绝对路径，或相对于**根清单所在目录**的路径。保存时换算为同一卷上的相对路径。路径库可以另设版本约束。以 `-` 开头的目录名可写成 `./-lib`。
- 版本依赖从根包的 `vendor/NAME/VERSION/` 查找。`'units@1.2'` 按 semver 选择兼容版本，`'units@=1.2.0'` 精确指定版本。含比较符或空格时给整个要求加引号，如 `xeno add units --version '>=1.1, <2'`。
- 两类库都要事先备好 `Xeno.toml` 和 `src/lib.xeno`，清单中的包名必须等于 `NAME`。添加已有的直接依赖会失败。需要调整已有约束时可直接编辑清单，再运行 `xeno lock`。
- `remove` 仅删除根包的直接依赖声明。其他包仍需使用的库保留在锁中，不可达的包移出锁。库目录和用户源码都保留。其他包仍依赖某个库时，根包若也要调用它，就得保留自己的直接声明。

## 复验真实项目

从仓库根目录运行，使用单独的临时副本。首次删除 `units` 后，`scale` 仍依赖它。在项目图里还能看到它，但应用的源代码已经不能直接调用它。恢复两项依赖后，`run` 输出 `42`，锁文件与[原样例](../examples/offline/Xeno.lock)逐字节相同。

```sh
set -eu
cargo build --release --offline --locked
xeno="${CARGO_TARGET_DIR:-$PWD/target}/release/xeno"
demo=$(mktemp -d)
cp -R examples/offline/. "$demo"
"$xeno" remove units --project "$demo"
"$xeno" tree "$demo" --locked
"$xeno" add 'units@^1.0' --project "$demo" --offline
"$xeno" remove scale --project "$demo"
"$xeno" add scale --path scale --version '^1.0' --project "$demo/Xeno.toml"
"$xeno" tree "$demo" --locked
"$xeno" run "$demo" --locked --offline
cmp examples/offline/Xeno.lock "$demo/Xeno.lock"
```

## 版本选择和校验

编辑前先检查原清单和已有锁文件的结构。编辑后在内存中解析新的根清单和完整可达图。删除已经缺失的直接依赖时，只要新图不再需要它，就无需先恢复它的目录。图解析负责确认来源、版本、文件、摘要和环，源码的语法、类型、公开性与契约由检查或验证命令处理。

默认解析先固定仍需使用的已锁定版本，按确定顺序尝试新依赖的候选。举例来说，已锁定 `units 1.0.0` 时，若 `zoom 1.2.0` 要求 `units 1.9`，而 `zoom 1.1.0` 允许 `units 1`，添加 `zoom@1` 会选 `zoom 1.1.0` 并保留 `units 1.0.0`。精确要求 `zoom@=1.2.0` 可能迫使 `units` 同步升级。

只有固定旧版本无解时才重新选择旧包，仍优先取兼容的锁定版本。回退搜索可能代价较高，不保证全局改动的包数最少。能满足要求的锁定版本缺失、已锁定内容的摘要不符、无效清单或损坏的候选文件都直接报错。若要接受经过核对的版本库内容变化，显式运行 `xeno update`。路径包允许直接编辑。摘要的计算方式与信任边界见[锁文件](packages.md#锁文件)。

## 冲突与回退

解析器跟踪每次选择的请求链。若下游要求发生版本冲突，重试的候选来自当前请求链、首次要求该版本的包及先前拒绝其他候选的原因。两个来源冲突要保留两条链。环和路径版本不满足则从所涉及的祖先重试。这样可以跳过无关兄弟包的未选版本。首个被实际选中但内容损坏的候选仍然会中止解析。

[集成测试](../tests/project_deps.rs)包括调整最先访问的包才能消除的来源冲突、跳过无关损坏目录、仅在固定旧图无解后升级。Linux 上另对照 1,500 个版本图和 1,000 个混合图，独立枚举 620,500 种分配。其中 1,400 个项目保留旧锁，272 个需要放宽，828 个无解，分类均和命令行一致。这是有限图实验，没有给出所有输入的完备性证明或时间上界。

## 文件和并发边界

清单编辑保留未修改的条目和注释。删除键时附着在它上面的独立或行末注释会移至文件末尾，字符串内部的 `#` 按字符串处理。保留 UTF-8 BOM、统一的 LF 或 CRLF 及文件末尾有无换行的习惯。混合换行可能统一为 CRLF，表格附近的空白可能变化。编辑器可能增加显式的表头或调整使用点号的键的排列顺序。独立测试的 160 种合法清单都能解析和编辑，其中 24 种在往返后有这类格式变化。锁文件由工具生成，图变化时重新序列化。

Unix 上，各个 Xeno 进程通过同一根目录的文件句柄协调解析。增删依赖和可能改锁的解析持有独占锁，`--locked` 持有共享锁。文件系统需要支持目录加锁。无需创建锁标记文件，进程结束时系统释放锁。`tree --locked` 和解释执行 `run --locked` 可在只读项目中运行。构建产物仍需要可写的输出位置。非 Unix 平台没有这项进程间互斥，需由调用方串行执行。初始化、其他项目根目录和外部编辑器都不参与同一把锁。

根目录和依赖目录经过符号链接时拒绝操作，清单、锁、源码目录与源码文件也拒绝符号链接。待替换的文件必须是可写的普通文件，Unix 上还拒绝多重硬链接。替换时复制原文件的权限位，所有者、ACL 和扩展属性可能改变。请在可信目录操作，并避免其他工具同时改写依赖或替换目录。写入前核对原内容不能消除外部进程抢先改写文件的所有竞争。

解析成功后才在同一目录暂存待替换的文件。两个文件都要改动时，先另存原清单，再分别发布清单和锁。锁发布失败时检查清单是否仍是刚写入的内容，符合时恢复原清单。如果恢复也失败，尽量保留原清单备份并在错误中报告路径，供人工比对。请保管好包含项目内容的备份。

单文件替换是原子的，跨两个文件没有事务保证。强制终止、断电或持续的存储故障可能留下临时文件或不同步的清单和锁。排除故障后先检查清单、锁文件和可用备份，运行 `xeno tree --locked`。如需保留新清单，请核对内容后执行 `xeno lock` 并审阅变更。若需撤销，用版本控制或已核对的备份还原原文件。

## 回归与故障复现

```sh
cargo test --offline --locked --test project_deps --test project --test project_driver
```

[依赖命令测试](../tests/project_deps.rs)使用临时项目和真实 CLI，覆盖不同清单写法、无外部工具的离线操作、锁定运行、版本选择、回退、诊断以及拒绝写入时两个文件的原始字节。Unix 用例还覆盖只读项目、链接路径和 16 个并发进程添加各自的依赖。项目驱动测试需要 Z3。

以下是 Linux x86-64 上用 `strace` 注入 I/O 错误的额外复验。接着前面的临时项目运行，要求本机支持跟踪并注入系统调用错误，且当前文件替换使用 `renameat`。第一次替换失败时清单保持原样，第二次失败时清单回滚，第二次及之后都失败时由脚本核对并恢复命令报告的备份。

```sh
cp "$demo/Xeno.toml" "$demo/original.toml"
for when in 1 2 2+; do
    status=0
    strace -qq -e trace=renameat -e inject=renameat:error=EIO:when=$when \
        "$xeno" remove units --project "$demo" 2>"$demo/log" || status=$?
    test "$status" = 1
    grep -q INJECTED "$demo/log"
    cmp examples/offline/Xeno.lock "$demo/Xeno.lock"
    if test "$when" = 2+; then
        backup=$(find "$demo" -maxdepth 1 -name '.tmp*')
        test -n "$backup"
        grep -qF "original manifest saved to $backup" "$demo/log"
        cmp "$demo/original.toml" "$backup"
        mv "$backup" "$demo/Xeno.toml"
    fi
    cmp "$demo/original.toml" "$demo/Xeno.toml"
    "$xeno" tree "$demo" --locked
done
```
