# 自举工具的源码定位

从 `64d7885` 起，[文件驱动](bootstrap-driver.md)和[七包工具链](bootstrap-toolchain.md)的 `check` 可以把前端错误定位到实际读取的源文件。`beb4524` 将它接到直接原生构建与[构建会话](bootstrap-session.md)。`0e6b9eb` 将编码错误的报告移到失败分支，并按照原始帧长度检查十进制字段。

## 查看依赖里的错误

在仓库根目录执行。将 `X` 设为自举工具的绝对路径。下面只改动临时项目，保留原锁和依赖图。

```sh
set -eu
d=$(mktemp -d)
cp -R examples/offline "$d/demo"
printf '// changed\r\npub fn twice() -> i64 {\r\n  return absent;\r\n}\n' > "$d/demo/scale/src/lib.xeno"
if "$X" check "$d/demo/Xeno.toml" --locked > "$d/out" 2> "$d/err"
then
    exit 1
else
    test "$?" -eq 1
fi
head -n 1 "$d/err"
printf '\n#error byte 113 unknown local\n' | cmp - "$d/out"
cmp examples/offline/Xeno.lock "$d/demo/Xeno.lock"
```

标准错误第一行是 `$d/demo/scale/src/lib.xeno:3:10`，其中 `$d` 会替换成临时目录。第 3 行第 10 列指向 `absent` 的 `a`。标准输出保留 `#error byte 113 unknown local` 和原来的前后换行。113 包括先出现的 `units` 库、两个包之间的一个分隔位置以及 `scale` 源文件中出错字符前的字节。标准错误后面的断言位置属于编译器本身。

## 位置的含义和适用范围

- 文件路径沿用打开文件时的拼写，包括调用者提供的相对目录。诊断中的 ASCII 控制字节、DEL 和反斜杠写为 `\xhh`，其余 UTF-8 字节保留。路径含空格或多个同名的 `src/lib.xeno` 时也能区分。
- 行和列从 1 开始。LF 换行，CRLF 只换一次行。列按 Unicode 标量计数，制表符占一列，组合字符各计一列。终端显示宽度可能不同。文件末尾也有位置。单文件编码错误可能落在截断序列中，这时用 `路径:byte N` 给出从 0 开始的文件内字节位置。
- `check`、`check --lib`、直接原生 `build`、`--emit obj|header|static|shared` 与 `build --session` 的词法、解析、名称、类型和借用检查可以使用这份映射。项目没有入口函数时指向本轮所选根文件的开头。真正生成代码、运行、链接、校验证据或执行外部工具时仍可能只有原诊断。
- 清单、锁、校验和及读取失败发生在前端检查之前。项目文件编码错误由[项目加载器](../bootstrap/project/text.xeno)报告文件名。内嵌标准库错误保留组合后的原始字节位置。以上情况都不会猜测用户文件的行列。
- `run`、`test`、`verify`、优化与独立 C、Wasm、受证对象等入口中的其他编译包仍使用原诊断。`build --verified` 和 `build --total` 会先经过验证包，可能在进入直接原生前端前失败。未新增源码摘录或插入符。标准错误不可写时，退出状态和原始标准输出仍可用于判断失败。

## 快照、流和缓存

[项目加载器](../bootstrap/project/loader.xeno)按根包优先的顺序检查清单和来源，读取所选入口与依赖源码，同时保存路径、路径字节数和源码字节数。前端收到的源按依赖顺序排列。失败时[文件驱动](../bootstrap/cli/diagnostics.xeno)反向遍历同一批文件记录，匹配从文件首字节到文件末尾的闭区间。它只在命中的文件中扫描位置以前的字符。报告错误无需再次打开源码或读取锁。

驱动只在文件检查、直接原生前端和会话入口把记录附在内存向量的 EOF 后。所有记录编码为负数，末字标明附表占用的长度，能够常数时间取得源码长度。[项目帧解码](../bootstrap/frontend/modules.xeno)保留每个包独立的 EOF，[标准库选择](../bootstrap/frontend/libraries.xeno)在追加库源码前暂存附表，保持被跳过的模块原有位置。文件表没有标准库记录。

[流式入口](../bootstrap/frontend/stream.xeno)只接收原始字节和[现有项目帧](bootstrap-modules.md)，没有文件名，也不增加宿主写入操作。用户输入的字节不能构造负数记录。文件驱动的无参数入口同样保持原协议。[缓存](bootstrap-cache.md)和验证器收到原始快照，[会话](../bootstrap/backends/x86_64/session/reuse.xeno)仅为基线保留源码字节和原有 EOF。路径长度不改变符号索引、代码位置和缓存输入。

## 复查和复验

按 `improve-codebase-architecture` 复查了 [V01、V02、V03、V05、V09、V10、V11、V12、V16 和 V18](requirements.md)。将路径显示和标准错误写入留在文件驱动，共享前端只在出错时传递当前源码与位置。流式编译器继续独立构建。复查中修正了截断 UTF-8 的列号、项目数字字段的大小上限与会话保存的源码长度。后续可继续扩展其他编译包的诊断传递。此改动没有新增证明，验证强度和可信基沿用原工具。

```sh
cargo test --offline --locked --test selfhost -- diagnostics:: session:: cache::
cargo test --offline --locked --test bootstrap_native_session --test bootstrap_project --test bootstrap_wasm_self --test packaging
```

[定位回归](../tests/selfhost/diagnostics.rs)检查三个同名库、双入口、非 ASCII 路径和源码、截断编码、包末尾、空入口、块深度限制、过期校验和和内嵌库错误。[会话回归](../tests/selfhost/toolchain/session.rs)先复用原有机器码，再引入依赖源错误。构建保留上次发布的可执行文件，停止处理后续请求。

Linux x86-64 上，`0e6b9eb` 三代直接重建、保留对象再链接和 GCC、Clang 优化版重建的直接 ELF 逐字节相同，SHA-256 为 `14aca8876f8ca249c14c984b8263647444ba2cae3d72161bf66565de1db9ce83`。[重建脚本](../scripts/bootstrap-toolchain.sh)复验了 92 项序列义务和两条 Lean 路径。[离线日用验收](bootstrap-readiness.md)的九份产物在三套工具间逐项相同。

另外用 772 份含 UTF-8 边界字节和截断序列的单文件与 `1840937` 对照，194 份通过，578 份被拒绝，退出状态和标准输出相同。一次锁定项目检查中，监听到入口的只读描述符关闭后立即替换入口，旧快照仍报告原位置，下一次检查通过。限制地址空间为 64 MiB、描述符上限为 12 时，三套工具分别对 `check` 和 `build` 复验普通错误、标准错误写满、坏编码和坏锁，共 24 次。这些是特定样本。

### 七包项目的检查成本

对同一份 `beb4524` 项目源码交替使用 `1840937` 和待测的直接自举工具。关闭应用缓存，每款预热一次，交替先后次序。构建使用新的显式输出路径，逐份核对字节。表中为墙钟中位数，单位毫秒。

| 版本 | 每款每项样本 | 旧版检查 | 新版检查 | 旧版构建 | 新版构建 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `beb4524` | 8 | 551.8 | 553.0 | 531.4 | 568.7 |
| `0e6b9eb` | 12 | 786.1 | 766.5 | 738.7 | 682.8 |

首轮构建中位耗时增加 7.0%。随后把编码诊断调用移到错误分支。第二轮未观察到相同回退。共享主机负载有明显变化，样本不足以断言普遍提速。直接自举工具由 1,671,168 字节增至 1,687,552 字节。
