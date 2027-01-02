# 用 Xeno 解释执行程序

[独立解释器](../bootstrap/backends/interpreter/)由 Xeno 编写。共享前端检查完整输入，后端在内存中生成带源码位置的指令，并在检查成功后执行。解释期间无需生成机器码、调用外部工具或启动即时编译器。这里记录 [V05、V06、V08、V10、V14 和 V16–V18](requirements.md) 的进展。

## 从二代编译器构建

在 Linux x86-64 仓库根目录执行。准备好 Cargo 的离线依赖、Python 3 和 GNU binutils。也可从已有的[自举打包器](bootstrap-pack.md)选择 `interpreter` 目标。下列三个程序均输出 `42`。

```sh
set -eu
cargo build --release --locked --offline
seed="${CARGO_TARGET_DIR:-target}/release/xeno"
work=$(mktemp -d)
scripts/bootstrap-native-source.py > "$work/compiler.xeno"
"$seed" build "$work/compiler.xeno" -o "$work/stage1"
PATH=/nonexistent "$work/stage1" < "$work/compiler.xeno" > "$work/stage2"
chmod +x "$work/stage2"
scripts/bootstrap-native-source.py --interpreter > "$work/interpreter.xeno"
PATH=/nonexistent "$work/stage2" < "$work/interpreter.xeno" > "$work/interpret"
chmod +x "$work/interpret"
PATH=/nonexistent "$work/interpret" < examples/verified/inline_frame.xeno
PATH=/nonexistent "$work/interpret" < examples/verified/vector_window.xeno
printf '%s\n' 'fn main()->i64{let s=env::arg(0);return i64(vec::get(&s,0));}' | PATH=/nonexistent "$work/interpret" '*'
wc -c "$work/interpreter.xeno" "$work/interpret"
```

[目标清单](../bootstrap/targets/interpreter)仅选择共享前端、解释器及其流入口。驱动可改选自己的入口文件，保留除流入口以外的清单项，然后调用 `interpret_source(input: Vec<i64>, skip_args: i64)`。输入为完整的单文件源码字节或 [`#!xeno-project-v1` 应用帧](bootstrap-modules.md)，每个字节占一个元素。应用帧的包顺序、直接依赖和可见性由共享前端检查。需要锁定来源时先调用[项目加载器](bootstrap-project.md)，解释器直接消费已组装的帧。

`skip_args` 是驱动消耗的参数个数，从 0 到 `env::count()`，不计可执行文件名。程序的 `env::arg(0)` 读取剩余的第一个参数。流入口读取标准输入到 EOF 并传入 0。程序若需标准输入，应让驱动预先从文件取得源码，或从流中仅读取明确长度的源码。后续字节由程序的 `io::read()` 读取。

## 执行与诊断

- 支持八种定宽整数、受检算术与转换、位移、短路、循环、递归、UTF-8 文本、字节流及共享标准库。无值入口不追加输出，返回 `i64` 的入口输出十进制结果并换行。
- 结构体和数组按值传递。布局来自共享类型表，解释器使用单元索引和长度保存聚合值与切片。一个整数占一个解释器单元。结构体预留与声明字节数相等的单元数量，字段使用声明偏移。数组成员在字段区域内连续占用单元。向量移动后清空原绑定，借用共享同一描述符。窗口的 64 KiB 上限按元素声明宽度计算。
- 运行时检查 `assert`、`requires`、`ensures`、`old` 和循环不变式。`modifies` 和 `decreases` 由前端检查，执行时不求值。静态证明与终止性义务另见[自举验证器](bootstrap-verification.md)。
- 宿主操作由 [host.xeno](../bootstrap/backends/interpreter/host.xeno) 转发。文件路径、参数和文件内容按字节复制，读取失败保留原向量。[子进程](process.md)传递原始参数、标准输入和退出状态，启动失败或严格模式检测到标准错误时保留原输出。`fs::replace` 仅在宿主核对文件内容与预期相符后尝试发布替换。每次执行只能释放自己取得的目录锁，正常返回时自动释放仍持有的锁。驱动与程序共用宿主的锁名额，驱动可在进入解释器之前主动释放锁。请只运行可信程序，文件操作使用当前进程的权限。允许调用程序内定义的 C 导出，拒绝带 C 导入或没有可运行入口的程序。
- 运行时错误使用 `#error byte N`，`N` 为从 0 开始的源码字节位置。项目按源文件之间各占一字节计算。没有细粒度位置的指令回退到函数名。流入口在标准输出已有内容后报告失败，调用方必须检查进程状态。宿主读写故障还可能由宿主运行时直接报告。

[指令读取与分派](interpreter-dispatch.md)包含优化前后的步数对照、执行时延和超限前输出检查。

## 资源边界

每次执行拥有独立的帧、堆和计数器。指令不作为公开文件格式接受。以下限制保护解释器内部资源，前端解析、宿主文件缓冲、系统调用耗时和进程本身另计。

| 资源 | 每次执行的上限 |
| --- | --- |
| 指令、函数表及内联数据 | 1,048,576 个 `i64`，[每个字面量单元最多八个字节](bootstrap-compact-vm.md) |
| 总调用深度 | 192 个活动帧，含入口 |
| 活动寄存器 | 262,144 个，每个保留值和可复用块索引 |
| 堆 | 524,288 个 `i64`，含分配器元数据 |
| 已执行指令 | 1,000,000 条 |
| 批量工作 | 4,194,304 个单元或字节，计入帧初始化、数组填充、复制、文本输出及宿主字节转换 |

堆按二的幂次复用完整块。作用域结束释放向量，函数返回释放帧持有的聚合值块。向量扩容期间新旧块短暂共存。不同大小的空闲块无法直接拼接，因此申请空间可能早于逻辑数据量达到堆上限时失败。一般操作超限时终止执行，已完成的输出和文件操作仍然有效。

`env::var`、`fs::read_private` 和 `process::image` 在宿主取得结果后，先确认客体能容纳整个向量。堆空间或返回字节的工作量不足时返回 `false`，保留原向量。每个字节占一个单元，单块至多容纳 262,144 字节，其他分配会降低实际容量。失败的传输也按结果长度扣费，最多扣完剩余工作量。扣完后可检查旧向量，下一次需要更多工作量的操作仍会触发上限。以上限制不约束宿主取得结果时的临时缓冲。普通 `fs::read` 等操作也按[完整结果大小](interpreter-bytes.md)一次申请，超出客体堆或工作量上限时仍在调用处报错。

## 对照与复查

```sh
cargo test --release --offline --locked --test bootstrap_interpreter --test bootstrap_interpreter_stages --test packaging
CC=clang cargo test --release --offline --locked --test bootstrap_interpreter_stages
```

[语义回归](../tests/bootstrap_interpreter.rs)逐项对照 Rust 解释器的输出和陷阱位置。另用真实二进制验证无限循环、深递归、宽栈帧、反复释放和大数组批量操作。[跨代回归](../tests/bootstrap_interpreter_stages.rs)以直接 ELF 和 C 两条路径各自构建二代编译器，再用它们编译解释器，执行离线三包应用、`examples/verified` 下所有源码和正反例。C 路径需要宿主 C 编译器。解释程序时 `PATH` 为 `/nonexistent`。

在提交 `d9bb310` 上，直接二代生成的解释器为 162,094 字节。以独立子进程各执行 31 次，包含启动、检查、解释和输出，`integers`、`verified/packet`、`verified/vector_window` 的墙钟中位数依次为 0.539、1.214 和 2.285 毫秒。测量仅反映本次环境。复查合并了指令解码与堆复制的重复路径，保留后端自己的入口及宿主适配，未引入平台开关。跨代对照仍可能遗漏各路径共有的错误。
