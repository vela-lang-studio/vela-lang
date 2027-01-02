# C 构建与受证对象的源码位置

统一自举工具把共享前端错误的原文件位置写到标准错误。标准输出保留原来的 `#error byte N`。其中 `N` 是前端看到的字节偏移，多包输入会计入前面的依赖源码及分隔符。按行查错时应使用文件名、行和列。

| 入口 | 可以定位的输入 | 仍然优先的检查 |
| --- | --- | --- |
| `build --emit c`、`build --release` | 单文件、带锁项目、实际依赖 | 导入 C 需要显式授权。发布版还要求应用入口和导入函数的实现 |
| `build --emit freestanding` | 单文件、`--lib` 选中的库、实际依赖 | 目标需要 C 导出，继续拒绝导入及不支持的类型 |
| `build --emit certified-obj`、`verify --object` | 一个 Xeno 源文件的共享前端错误和自动验证反例 | 保留原有的对象、链接映像、证明输入和输出路径检查 |

位置格式沿用[源码定位](bootstrap-diagnostics.md)。有效 UTF-8 的行、列从 1 开始，列按 Unicode 标量值计数。路径中的反斜杠和控制字符按字节转义。单文件非法 UTF-8 报 `路径:byte N`。项目装载器对非法编码的依赖会先报告文件路径。没有文件条目的标准库生成区间、宿主工具报错、证明模型限制和后端的占位字节不推测源码行列。

## 复现单文件错误

将 `X` 设为统一自举工具的绝对路径。下面的输入包含 CRLF，编译会在启动宿主 C 编译器之前失败。

```sh
set -eu
d=$(mktemp -d)
(
    cd "$d"
    printf 'pub extern "C" fn demo()->i64{\r\n  return absent;\r\n}' > demo.xeno
    if "$X" build demo.xeno --emit freestanding -o demo.o >out 2>err
    then
        exit 1
    fi
    printf '\n#error byte 41 unknown local\n' | cmp - out
    test "$(head -n 1 err)" = "demo.xeno:2:10"
    test ! -e demo.o
)
```

## 一份快照，两个输出通道

[构建入口](../bootstrap/cli/toolchain/entry.xeno)在验证及缓存查询后，把已读取的文件表附加到本次构建的源码向量。命中缓存时不用附表。精简驱动在自己的原生入口做同一件事。C 头文件和翻译单元使用同一快照，没有额外的 `check` 进程或源码重读。

[证书入口](../bootstrap/cli/toolchain/evidence.xeno)沿用候选对象生成、反射、Lean 检查和公理报告审计。文件表在入口选择受证命令后附加一次。[源码摘要](../bootstrap/verification/certificate/index.xeno)只取前端记录的实际源码区间。自动验证沿用总正确性检查和原来的反例查询。即使求解器改写了源文件，反例仍对应首次读取的内容。

C 和证书目标共用[位置计算](../bootstrap/cli/diagnostics.xeno)和[字节输出](../bootstrap/cli/portable.xeno)。流式适配器没有文件表，库适配器只通过 `io::write_err` 输出附加位置。自行组装时请使用[清单](../bootstrap/toolchain)指定的正式库入口，避免复制缺少诊断操作的入口实现。无文件表的调用继续使用原始字节协议。

## 验收

在仓库根目录按[测试约定](testing.md)隔离缓存。前两条命令覆盖带锁依赖、双入口、原始诊断、两轮 SMT 查询、无文件表的库与流式入口，以及 Wasm 导入。最后一条使用真实 Lean 和 Z3 比较种子与自举的对象、证明文本、已链接函数，并检查篡改和不合规证明会被拒绝。

```sh
cargo test --offline --locked --test selfhost -- toolchain::diagnostics:: assembled_verification_packages
cargo test --offline --locked --test bootstrap_c_library --test bootstrap_verify -- a_late_type_error a_locked_consumer certificates_are_available
cargo test --offline --locked --test selfhost toolchain::evidence::issued_object_and_independent_lean_file_match_the_seed_and_can_be_rechecked
```

2027-01-02 在 Linux x86-64 上与 `28ab041` 对照。16 个样例的流式候选对象、手写及自动反射文本逐字节一致。把相同源放在不同路径下，用旧工具和三种新工具将 128 份待检文本送给只记录摘要并返回失败的接收器，摘要与流式结果一致，失败后均未发布对象或证明。这项对照只检查文本传递，真实 Lean 重放另用上面的验收命令。

另外对三种新工具抽查 996 组错误输入与命令组合，覆盖 UTF-8、CRLF、缺少右花括号、类型错误、未声明变量和锁定的同名依赖源文件。标准输出与旧命令一致，位置与 `check` 一致。失败后没有新产物，原锁未变。

三代工具和重新组包后离线构建的副本逐字节一致。直接原生、GCC 和 Clang 构建的工具通过[日用回归](../scripts/bootstrap-daily.py)，九种产物一致。种子和自举生成的 C、验证与证书库 Wasm 模块只导入 `xeno.read`、`xeno.write` 和 `xeno.write_err`，独立 C 流式模块只导入前两项。
