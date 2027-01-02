# 自举清单和锁中的 TOML 字符串

[项目加载器](bootstrap-project.md)和[编辑器](bootstrap-edits.md)共享字符串规则。这里覆盖 V05、V10、V11、V12 的本地项目输入，仍只接受清单、格式 1 的锁和已有版本约束所需的 TOML 子集。

## 示例

```toml
["p\x61ckage"]
"n\u0061me" = "a\x70p"
version = """0.\
    1.0"""

[dependencies]
"u\x6eits"."pa\u0074h" = "\xFF\u4f60\U0001F31F"
units.version = "^0.1"
```

根包为 `app 0.1.0`。两个依赖字段都属于 `units`，读取目录 `ÿ你🌟`。若再声明 `units.path` 会报字段重复。目录名字按 UTF-8 字节传给文件系统，不做 Unicode 规范化。

- 基本字符串和带双引号的键接受 `\"`、`\\`、`\b`、`\t`、`\n`、`\f`、`\r`、`\e` 以及恰好含 2、4、8 个十六进制数字的 `\x`、`\u`、`\U` 转义。三种数字形式都按 Unicode 标量编码，`\xFF` 产生字节 `C3 BF`。单引号中的反斜杠保持原样。
- 字符串值可用三个同类引号包围，键只能单行。紧跟开始引号的第一个 LF 或 CRLF 会被移除。多行基本字符串中，行末反斜杠连同后面的空格、制表、换行和下一段内容前的空白被移除。其余换行保留原始字节。四个或五个连续的结束引号分别保留一或两个引号作为内容。
- 拒绝未知转义、截断、代理码点、超过 `U+10FFFF` 的数、裸 CR、未闭合字符串和 NUL。制表符可用于 TOML 空白，在版本约束内只有 ASCII 空格可作为分隔。路径仍执行[相对路径限制](bootstrap-project.md#清单和锁的范围)，例如 `\x2f` 解码后位于路径开头会触发拒绝。

## 原文与解码值

[字符串扫描器](../bootstrap/project/strings.xeno)每次返回 `pkg_token`。`span` 指向当前文档的解码字节，`after` 指向原文中完整记号后的第一个字节。解码得到的引号、点、换行和 `#` 只作为内容使用。原文保持只读。

| 操作 | 采用的字节 |
| --- | --- |
| 包名、点键合并、去重、版本、来源、打开路径、缓存目录隔离 | 解码值。锁图解析同时返回其节点引用的字节向量 |
| 插入、删除和注释保留 | 原文位置。删除时按同一规则跳过完整引号区域，保留真实注释 |
| 版本库校验和、原子替换前核对、构建缓存键和会话锁比较 | 原始输入。仅改变版本库清单中的转义拼写也会使旧摘要失效 |
| 已有锁的固定版本与无变化更新 | 比较解码后的节点和边。图未变时返回原锁，包括原有转义和注释 |

[新增依赖和生成锁](../bootstrap/project/quote.xeno)共用一种写法选择逻辑。种子为含换行的路径写出三引号锁值，因此读取多行字符串也是互读这些锁的条件。清单其他部分仍按原文拷贝。项目读取错误和[源码位置](bootstrap-diagnostics.md)统一把路径里的 ASCII 控制字节、DEL 和反斜杠显示为 `\xhh`，各自的输出流不变。

## 复验和架构复查

在 `b4bdd04` 上按 `improve-codebase-architecture` 复查。主要风险是把收缩后的值长度当成删除位置，或把锁节点偏移应用到另一份文件。现在[扫描器](../bootstrap/project/manifest.xeno)单独记录原文中的声明范围，[锁解析](../bootstrap/project/graph.xeno)统一构造并返回解码值。散列表容量仍按原文总长度计算。新建向量占用随文档长度线性增长，每个字节用一个 `i64` 保存。后续若要避免普通字符串的拷贝，须保留两个位置的区别并重测实际耗时。

- [读取](../tests/bootstrap_project.rs)、[编辑](../tests/bootstrap_project/edit.rs)、[跨工具操作](../tests/selfhost/edits.rs)、[路径诊断](../tests/selfhost/diagnostics.rs)和[缓存隔离](../tests/selfhost/toolchain/cache.rs)覆盖重名、错误锁、跨行续写、BOM、CRLF、交错声明、旧锁保留与升级。无效输入不能覆盖清单或锁。
- Linux x86-64 上另对 1,084 个目录名做种子和二代 `add` 对照，包括引号、反斜杠、换行、制表、ESC、DEL、空格和非 ASCII 字符的组合。写出的清单、锁逐字节相同，种子可锁定读取，删除后还原原清单。独立复查另对 225 种组合检查锁和增删。仅限这些样本。
- 直接自举、GCC 和 Clang 优化版重建七包工具链。把七份清单改成 BOM、CRLF、带转义的键和多行值，将 `c` 包改放到含汉字、双引号、反斜杠、制表、LF 与 `#` 的目录。三工具的首锁与种子一致，改用等价的转义锁后 `update` 逐字节保留该锁。普通构建和两轮会话均与原工具相同，第二轮各复用 2,450 个函数。三代和重链 ELF 的 SHA-256 为 `76e9572aab2b48f9fe73ff687a925673611572d635af931cdd9f5c81fe82fc04`。[日用验收](bootstrap-readiness.md)九种产物在三工具间逐项相同。

[加载基准](../benchmarks/bootstrap_project.py)对同一普通清单夹具交替运行两版加载器，预热后各取 31 次。固定逻辑 CPU 4，测试期间存在并行构建。每次核对完整源码帧，耗时包括进程启动和夹具读写，未计磁盘项目查找或后续编译。多数档位出现额外耗时，单轮墙钟波动较大。

| 包数 | 墙钟中位数，毫秒，旧 → 新 | 子进程 CPU 中位数，毫秒，旧 → 新 |
| --- | --- | --- |
| 1 | 2.688 → 2.190 | 0.506 → 0.554 |
| 8 | 5.111 → 5.928 | 1.670 → 1.747 |
| 32 | 15.747 → 18.520 | 5.302 → 5.319 |
| 128 | 70.296 → 73.552 | 22.988 → 24.018 |
| 384 | 194.035 → 197.779 | 65.881 → 66.388 |

从仓库根目录复测，`XENO` 指向同一个自举工具，`TMPDIR` 位于构建卷。按机器可用 CPU 调整 `taskset`。

```sh
set -eu
cargo test --offline --locked --test bootstrap_project --test bootstrap_lock
cargo test --offline --locked --test selfhost -- edits:: diagnostics:: private_cache_directories
d=$(mktemp -d "$TMPDIR/project-strings.XXXXXX")
for rev in 3a539c6 b4bdd04; do
    {
        git show "$rev:bootstrap/project/sources" |
            while read -r file; do git show "$rev:bootstrap/project/$file"; done
        cat tests/bootstrap_project/files.xeno tests/bootstrap_project/bundle.xeno
    } > "$d/$rev.xeno"
    "$XENO" build "$d/$rev.xeno" -o "$d/$rev"
done
taskset -c 4 python3 -B benchmarks/bootstrap_project.py "$d/3a539c6" "$d/b4bdd04"
```

## 合流复验

在 `a732cbf` 上，种子与自举工具针对 1,084 组目录名逐项检查建锁、编辑与恢复。另将七包编译器一个依赖的目录名改为包含中文、制表、换行、双引号、反斜杠和 `#` 的名字。清单使用 BOM、CRLF、转义键值和多行续写。种子和三种自举工具得到相同的锁和依赖树，等价转义的锁经 `update` 后原文未变。直接版、GCC 版和 Clang 版在第二轮会话构建均复用 2,453 个函数，程序 SHA-256 均为 `a62162a0512b5a8fb709698f758f7e5e5fec5947a258fd051b966d5d330b04b7`。该摘要对应这份七包源码，修改编译器后会变化。
