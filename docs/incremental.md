# 按包增量构建开发 ELF

在 Linux x86-64 上，`vela build` 先查整个应用的缓存。整图输入发生变化时，可以复用未改变的包中已经检查过的函数体和相应机器码。以下命令在[离线示例](../examples/offline)的临时副本上移动应用的源码起点，原项目和锁文件不变。

```sh
cargo build --release --locked --offline
vela="${CARGO_TARGET_DIR:-target}/release/vela"
d=$(mktemp -d)
cp -R examples/offline "$d/demo"
export VELA_CACHE_DIR="$d/cache"
"$vela" build "$d/demo" --locked
printf '\n// new source offset\n' >> "$d/demo/scale/src/lib.vela"
"$vela" build "$d/demo" --locked
"$d/demo/.vela/answer"
"$vela" build "$d/demo" --verified --locked
```

首次构建报告 `ELF packages compiled=3 reused=0 checked_functions=3`。修改后报告 `compiled=1 reused=2 checked_functions=1`，程序仍输出 `42`。最后一次命令重新验证了 8 个查询，然后命中整个应用。计数只包括清单中的包，`checked_functions` 统计本次重新检查正文的函数数。整应用命中时只打印 `cached` 和路径。

## 复用条件

1. [项目解析](packages.md)照常读取清单、源码和锁，检查锁定的版本库内容。沿依赖图变化的应用指纹仍决定最终产物能否复用。版本更新可以改变链接目标，仍沿用同名包在一张图中只选一个版本的规则。
2. [前端](../src/parse.rs)逐包分词，重新收集签名。对于源码中的每处跨包引用，从当前直接依赖和所选标准库中解析公开符号。包内名字、限定名和调用顺序已包含在源码中。[片段缓存键](../src/project/elf.rs)同时包括当前编译器摘要、包名、版本、完整源码和按首次引用顺序排列的参数及返回类型。重复调用同一目标共用一个导入槽。公有函数缺失、变成私有、参数或返回类型变化会导致调用方重新检查。仅改变被调函数的实现或契约不改变调用约定。前置和后置条件由被调函数检查。
3. 新正文须通过原有的语法、类型和所有权检查，包括入口未调用的函数。整图检查通过后才写出各包片段。只有与已检查输入相同的包可以跳过正文。所有包仍参加入口和符号检查。[标准库裁剪](../src/stdlib.rs)保留已复用包引用的操作及其传递调用，重新计算全局函数编号。
4. [开发后端](../src/fast/fragment.rs)按声明次序记录本地调用，按当前解析的引用重定位跨包调用。函数入口、字符串地址、运行时相对跳转、算术陷阱、向量操作和 I/O 诊断携带的源码字节位置都随新布局调整。应用入口、选中的隐式标准库函数和最终 ELF 重新生成。

`--verified`、`--total` 在查整应用缓存之前重新构造完整 IR 并验证，整应用未命中时从该 IR 直接发射。解释、JIT、Wasm、C 和机器码证书也不消费按包片段。片段无法作为验证证据，开发后端和缓存目录仍在可信基中。

## 文件发布与失效

复用与[项目缓存](packages.md)相同的受信任目录。在该目录下，每个 `.part` 文件封装一个包的机器码、调用位置、字面量、重定位表和绑定文件名的 SHA-256 校验值。只从当前用户拥有、组和其他用户不可写的普通文件读取。校验失败时重新检查正文并发射代码，临时文件在同目录原子替换损坏的普通文件。符号链接不会用作片段或被覆盖。多个进程可能重复生成同一片段，每次读取都消费同一份已校验字节。片段保存失败时本次仍可使用刚发射的代码。

缓存不能抵御可以一起改写片段和校验值的进程。编译器变化使旧缓存失效，清理由缓存目录所有者负责。成功构建后才[发布应用](../src/cli/output.rs)，失败保留旧输出。

## 回归与测量

`cargo test --offline --locked --test incremental` 运行[真实项目测试](../tests/incremental.rs)。对照路径调用 `Project::compile().emit_elf()` 的完整检查与直接发射，并逐字节比对产物。用例覆盖共享依赖、同名函数、跨包可见性和所有权、定宽整数符号、返回向量契约、字符串与源码偏移、标准库裁剪、版本更新、并发写入、损坏缓存及验证失败。

[测量脚本](../benchmarks/incremental.py)复用[四包工作负载](../benchmarks/bench.py)。应用调用两个库，两库各含同等数量的辅助函数，共同依赖叶子库。每轮用独立目录和已经生成的锁，分别构建首次输入、原输入、修改叶子库私有实现后的输入、恢复的原输入。各阶段都以运行时输入 21 检查结果，依次应为 42、42、44、42。计时后另外删除私有函数，核对这次只检查一个函数体、重建一个包、复用三个包，增量与干净 ELF 一致并输出 46。

在仓库根目录可按下列命令复现。使用两个独立的种子构建目录，避免不同版本共用宿主工具产物。要重现表中版本，在 [1b1b761](https://github.com/vela-lang-studio/vela-lang/commit/1b1b761) 上运行。

```sh
d=$(mktemp -d)
mkdir "$d/before"
git archive ae1f411 | tar -x -C "$d/before"
CARGO_TARGET_DIR="$d/base-target" cargo build --release --offline --locked \
    --manifest-path "$d/before/Cargo.toml"
CARGO_TARGET_DIR="$d/new-target" cargo build --release --offline --locked
VELA="$d/new-target/release/vela" taskset -c 2 python3 -B benchmarks/incremental.py \
    "$d/base-target/release/vela" --sizes 64 256 2048 > "$d/incremental.json"
```

Linux x86-64，Intel Core i5-14490F，逻辑 CPU 2，powersave，rustc 与 Cargo 1.99.1。每档 2 次预热后 12 次实测，每种工具排序各出现两次。下表为包含进程启动、项目解析和链接或产物恢复的中位耗时，单位毫秒。输入生成、锁文件预置、种子工具编译、程序运行和结果核对不计入。两侧均离线，Cargo 开启增量编译，系统页缓存未清空。[原始样本及工具摘要](../benchmarks/results/incremental.json)

| 每库辅助函数 | 工具 | 首次 | 无编辑 | 修改共享库 | 恢复原内容 |
| ---: | --- | ---: | ---: | ---: | ---: |
| 64 | Vela ae1f411 | 2.575 | 2.174 | 2.375 | 2.065 |
| 64 | Vela 1b1b761 | 2.665 | 2.210 | 2.381 | 2.094 |
| 64 | Cargo 与 rustc | 143.444 | 33.442 | 109.841 | 111.488 |
| 256 | Vela ae1f411 | 3.435 | 2.238 | 3.268 | 2.112 |
| 256 | Vela 1b1b761 | 3.684 | 2.264 | 2.848 | 2.186 |
| 256 | Cargo 与 rustc | 193.013 | 32.937 | 124.002 | 125.498 |
| 2,048 | Vela ae1f411 | 12.743 | 3.475 | 12.181 | 3.274 |
| 2,048 | Vela 1b1b761 | 13.629 | 3.485 | 7.843 | 3.292 |
| 2,048 | Cargo 与 rustc | 701.799 | 34.434 | 265.713 | 268.013 |

在这三个负载上，首次构建写入额外片段，中位耗时增加 3.5% 至 7.2%。修改共享库后，最小项目没有测到收益，另外两档中位耗时分别减少 12.8% 和 35.6%。未编辑和恢复原内容时仍走整应用缓存。每次编辑仍需读取并核对源码、分词、检查签名和链接，较小项目中这些固定开销占比高。

这些测量只覆盖本机四包标量项目开发构建。更大的依赖图、签名密集变化、优化编译和验证成本需要分别评估。这里没有假设两个工具的语言覆盖面、标准库、运行时或编译工作量完全相等。对应[核心诉求](requirements.md) V02、V03、V05、V09、V11 和 V12。
