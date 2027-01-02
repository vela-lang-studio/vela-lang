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
- 解释器 `run` 也会定位上述前端错误、C 导入、仅有 C 导出时缺少入口、断言和契约失败，以及算术、下标、切片和参数越界。调用栈、帧内存和指令上限会使用当前指令的位置。堆、工作量和程序大小上限仍可能只有字节位置。
- `run --jit` 为 JIT 返回的程序陷阱提供源码位置。Node 启动失败、无效事件和没有源码位置的宿主错误不会指向用户文件。
- `verify`、`verify --total`、`build --verified` 和 `build --total` 为需要诊断重放的首个失败证明义务提供位置，包括反例和求解器回答 `unknown`。缺少求解器、非预期协议回复和前置条件不一致等直接拒绝仍有原来的诊断。
- `verify`、`verify --total`、`build --verified`、`build --total`、`run --jit` 和 `build --emit wasm` 已接入[相同的前端定位](#验证与-wasm-前端)。[输出 C、优化构建、无宿主和机器码证书](bootstrap-c-diagnostics.md)的共享前端也已接入。自动证书的首条失败义务按受检快照定位。`test` 的各个测试包仍使用原诊断。未新增源码摘录或插入符。标准错误不可写时，退出状态和原始标准输出仍可用于判断失败。

## 查看解释器的运行时错误

将 `X` 设为自举工具的绝对路径。下面的程序先输出一个四字节的 Unicode 字符，随后在 `+` 处触发有符号 8 位溢出。

~~~sh
set -eu
d=$(mktemp -d)
(
cd "$d"
printf 'fn main() {\r\n io::print("🌱"); let x = i8(127) + i8(1);\r\n return;\r\n}' > overflow.xeno
if "$X" run overflow.xeno >stdout 2>stderr; then exit 1; else test "$?" -eq 1; fi
test "$(head -n 1 stderr)" = 'overflow.xeno:2:34'
printf '🌱\n#error byte 49 integer overflow\n' | cmp - stdout
)
~~~

[解释器](../bootstrap/backends/interpreter/execute.xeno)把检查时保留的源码借给需要报告错误的运算。只有失败时才查找路径和计算行列。指令已经记录组合字节位置，未单独记录位置的指令沿用所属函数名的位置。资源上限的行列说明哪条指令或哪次函数调用被拒绝，不推断是哪条早先的语句耗尽了资源。

[命令测试](../tests/selfhost/toolchain/diagnostics.rs)让一个三包程序在执行中清空自己的依赖源文件，再触发十种越界或空向量错误。每次都核对原始文件、行列、标准输出、退出状态和锁。另有递归深度、宽调用帧和一百万条指令边界的样例。用以下命令重跑。

~~~sh
cargo test --locked --offline --test bootstrap_interpreter
cargo test --locked --offline --test selfhost -- toolchain::diagnostics::interpreter
~~~

## 快照、流和缓存

[项目加载器](../bootstrap/project/loader.xeno)按根包优先的顺序检查清单和来源，读取所选入口与依赖源码，同时保存路径、路径字节数和源码字节数。前端收到的源按依赖顺序排列。失败时[文件驱动](../bootstrap/cli/diagnostics.xeno)反向遍历同一批文件记录，匹配从文件首字节到文件末尾的闭区间。它只在命中的文件中扫描位置以前的字符。报告错误无需再次打开源码或读取锁。

文件检查、直接原生前端、会话、解释器、验证、Wasm、JIT、C 和证书入口都能把记录附在内存向量的 EOF 后。路径先按上述转义规则保存，定位模块可以独立输出字节。所有记录编码为负数，末字标明附表占用的长度，能够常数时间取得源码长度。[项目帧解码](../bootstrap/frontend/modules.xeno)保留每个包独立的 EOF，[标准库选择](../bootstrap/frontend/libraries.xeno)在追加库源码前暂存附表，保持被跳过的模块原有位置。文件表没有标准库记录。

[流式入口](../bootstrap/frontend/stream.xeno)只接收原始字节和[现有项目帧](bootstrap-modules.md)，没有文件名，也不增加宿主写入操作。用户输入的字节不能构造负数记录。文件驱动的无参数入口同样保持原协议。[缓存](bootstrap-cache.md)和验证器收到原始快照，[会话](../bootstrap/backends/x86_64/session/reuse.xeno)仅为基线保留源码字节和原有 EOF。路径长度不改变符号索引、代码位置和缓存输入。

## 运行和验证共用原快照

`9f905fb` 让解释器复用[驱动的定位代码](../bootstrap/cli/diagnostics.xeno)。`8e88452` 将同一份声明检查后的源码保留到解释执行结束，只在谓词失败时输出位置。没有额外调用 `check`。流式解释器本身支持宿主操作，标准输入没有文件记录，因而仍只输出原字节错误。

`c11f0ae` 在[验证包](../bootstrap/verification/library.xeno)保留原 `inspect` 的同时提供 `inspect_at`。两者经过相同的检查。`inspect_at` 仅在首个失败义务需要重放时，另行返回验证器已记录的原始字节位置。驱动在收到重放回复后，用同一次读取的帧和文件记录还原位置，没有再读磁盘、重新类型检查或解析 SMT 注释。验证成功路径不复制源码来定位。位置说明哪条义务需要诊断，重放的反例及错误仍须通过原有校验。

`e1b6e27` 在 [Wasm 包](../bootstrap/backends/wasm/library.xeno)中让调用方提供空模块输出向量，并返回编译时已有的组合源码。这样 `run --jit` 在 Node 进程结束后仍能使用原快照。既有 `for_execution`、`for_test` 和独立 `--emit wasm` 路径沿用同一个发射器。JIT 和解释器现在会保留源码到执行结束，大文件的驻留内存可能增加。

验证、Wasm 和证书包仍可独立编译成 Wasm。统一工具把文件表交给当前被调用的前端，避免预先多跑一次检查，也不会改变首个错误的选择。

### 复现

`X` 指向自举工具。以下样例在两种引擎及验证器中都指向 `bad.xeno:3:9`。程序实际运行时先输出 `ok`。验证只处理受支持的纯函数，所以另写一个等行列的纯函数。

~~~sh
set -eu
d=$(mktemp -d)
printf 'fn main(){\r\n io::println("ok");\r\n assert false;\r\n return;}' > "$d/bad.xeno"
for mode in "" --jit; do
    if "$X" run "$d/bad.xeno" $mode >"$d/out" 2>"$d/err"; then exit 1; else test "$?" -eq 1; fi
    printf 'ok\n\n#error byte 41 assertion failed\n' | cmp - "$d/out"
    head -n 1 "$d/err" | grep -Fx "$d/bad.xeno:3:9"
done
printf 'fn main(){\r\n // pure\r\n assert false;\r\n return;}' > "$d/bad.xeno"
if "$X" verify "$d/bad.xeno" --total >"$d/out" 2>"$d/err"; then exit 1; else test "$?" -eq 1; fi
head -n 1 "$d/err" | grep -Fx "$d/bad.xeno:3:9"
grep -F 'assertion obligation counterexample in main()' "$d/out"
~~~

[统一工具测试](../tests/selfhost/toolchain/diagnostics.rs)同时检查路径转义、多包锁、求解器和 Node 在运行中覆盖原文件、旧 stdout 字节、宿主错误及失败时未发布产物。在 `8e88452` 上，三代直接编译、独立重链和两款优化工具重建的 ELF 完全相同，SHA-256 为 `e9e42c4c55eab56552a550b1326a4a772905aabd781d23e2531447b470ae9167`。种子和自举工具分别将验证、Wasm、证书包及流式 Wasm 编译器生成八份模块，均经 Node 实例化前的模块检查。[命令对照](bootstrap-parity.md)和[日用项目验收](bootstrap-readiness.md)均通过。

### 运行与验证的复查

按 `improve-codebase-architecture` 复查了 [V05、V06、V07、V09、V10、V11、V12、V16 和 V18](requirements.md)。文件路径和行列归驱动处理，包只交付已有的位置或源码，独立验证器和 Wasm 发射器不依赖文件系统诊断。首错的计算、求解器回复检查和 JIT 事件检查仍各由原模块负责。对照 `5ac92ff`，三代工具、独立重链与两款优化版各运行 40 个样例，240 次检查的 stdout 逐字节一致。这里的基点已经包含解释器的前端定位和动态序列反例。

在 `8e88452` 上完成 16 组 338 项回归，另有 1 项独立包 Wasm 测试通过。没有在本轮重跑 Lean 专项。共享主机上直接自举工具交替运行同一输入，每版预热两次后各取十次。以 `5ac92ff` 为对照，解释运行同一个七包工具的 `--help` 耗时中位数为 404.54 和 381.24 毫秒，`verify std/math.xeno --total` 为 199.74 和 176.76 毫秒，JIT 执行 `packed_frame.xeno` 为 34.67 和 34.27 毫秒。三组成功输出均相同。此次只核查常见操作是否明显回退，样本不足以推断一般性能。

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

### 解释器运行时错误的复查

`a96c9c3` 对照 `d38e5f4`，按 `improve-codebase-architecture` 复查了 [V02、V03、V05、V06、V07、V09、V10、V12、V16 和 V18](requirements.md)。解释器直接借用同一份源码，原有文件映射仍负责路径和行列。向量读写和弹出只在失败时进入诊断函数。独立流式入口保持原字节输出。纯验证库和 Wasm 包没有引入宿主操作。

Linux x86-64 上七组 79 项回归通过。直接自举三代和重新组装后构建的 ELF 均为 1,630,208 字节，SHA-256 为 `6d3ba0bce5df114a1cd8b704b165db7ec9b4d334ee49ce6deaae17a235edd811`。另用八种整数宽度和符号组合的边界值对照 Python 整数结果、新旧解释器及流式解释器。1,700 组中有 452 个预期陷阱，90 组另与 JIT 对照。验证、证书和 Wasm 包分别用种子和自举工具编成六个通过 Node 模块校验的 Wasm 文件。

共享主机上交替运行[解释器负载](../benchmarks/interpreter_dispatch.py)，九组各八次的进程 CPU 时间中位数变化在 −12.9% 至 +6.5% 之间。另在两个逻辑 CPU 上分别打乱执行顺序，标量、向量和紧凑数据每种各取 60 个样本。新版向量读取与写入的中位耗时分别低 3.9% 和 5.4%，紧凑数据在 1% 以内波动。未据此推断一般性能。

## 验证与 Wasm 前端

从 `376ce9a` 起，[验证包](../bootstrap/verification/library.xeno)的 `generate_at` 把位置表附在生成证明查询所需的那份源码副本上。原始字节继续用于缓存、复核求解器回复以及定位失败的证明义务。`verify` 和 `build --verified` 等入口的前端错误能够在启动求解器前指向文件。[Wasm 入口](../bootstrap/cli/toolchain/entry.xeno)把表附到原输入后再编译，JIT 继续保留检查后的源码用于陷阱定位。

[位置显示](../bootstrap/cli/diagnostics.xeno)只负责把文件表和位置变成消息。驱动和解释器通过[批量接口](../bootstrap/cli/stderr.xeno)提交。验证和 Wasm 的库入口只使用[单字节写入](../bootstrap/cli/portable.xeno)，不需要访问文件或获取程序参数。[独立 Wasm 编译器](../bootstrap/backends/wasm/stream.xeno)没有文件表，依旧只导入 `xeno.read` 和 `xeno.write`。组装自定义驱动时用[库入口](../bootstrap/backends/wasm/library.xeno)替换完整的流式入口。编译为 Wasm 的带文件定位接口还需 `xeno.write_err`。前端的字节位置和行列属于同一次读取，宿主不能写入这条消息时仍保留标准输出的诊断及失败状态。

在本页第一个示例的临时项目中，把 `check` 依次换成 `verify`、`run --jit` 和 `build --emit wasm`，均在第 3 行第 10 列报告 `absent`，不会生成目标文件。`--lib` 选择根库时，错误路径是 `src/lib.xeno`，与应用入口分开。截断的 UTF-8 仍给文件内字节位置。

[定位测试](../tests/selfhost/toolchain/diagnostics.rs)覆盖两个输出流、锁和文件保留，[导入测试](../tests/bootstrap_wasm_self.rs)检查自定义入口和独立入口的真实模块。[日用对照](../scripts/bootstrap-parity.py)最初在种子、直接自举和两款优化编译器上核对七种命令。另加入 C、优化、无宿主和受证构建后为十一种。对照 `30efae1` 的三款自举工具，23 个样例分别运行六种命令，414 次的退出码和标准输出不变，位置与本轮 `check` 一致。另将标准错误重定向到 `/dev/full` 复核 36 次。直接自举工具对 16 份验证样例和三份标准库重建 Wasm，并各运行 `verify --total --emit-smt`，共 3,082 条查询、1,088,145 字节的 SMT 文件。前后两版的 Wasm、SMT 和验证摘要逐份相同。

自举包之间使用受信任的内存协议。`Vec<i64>` 表示的源码是原始字节，只有驱动按当前快照构造文件表。接口不接受调用者伪造的负值记录。独立流式工具从 `io::read` 接收非负字节，结束符不计入源码。[Wasm 绑定表](../bootstrap/backends/wasm/program.xeno)只为实际源码位置留槽。复查发现此前会给文件路径也留一份槽，`6455aa4` 改为使用 `source_length`，附加 1,024 字节的测试路径不再改变槽数。
