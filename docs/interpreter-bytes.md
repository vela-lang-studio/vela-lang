# 自举解释器接收完整的宿主字节

[复制示例](../examples/copy.xeno)现在能在自举解释器里完整复制 256 KiB 的文件。基线 `353ad9f` 只能复制到 128 KiB。三种工具解释执行相同的 128 KiB 复制示例，中位耗时缩短 14.6% 至 48.5%。重复加载并用标准库读取网络字节序字段的耗时缩短 59.7% 至 71.7%。这是 [V06、V08 和 V14](requirements.md) 的解释执行结果，不能用来判定 V04 的优化原生运行速度。

## 容量、工作量和失败

宿主取得文件、参数或子进程结果后，长度已经确定。原先普通读取会清空解释器向量，再逐次调用 `vm_push`。每次扩容另行申请一个两倍大的块，复制旧前缀，释放旧块。空闲块按大小分类，不能拼接。一个空向量增长到 131,073 个字节时，历次申请的容量合计为 1 + 2 + … + 262,144 = 524,287 个单元。再加上块头和向量描述符会超过 [524,288 个单元的堆上限](bootstrap-interpreter.md#资源边界)。

[整块替换](../bootstrap/backends/interpreter/vectors.xeno)先按结果长度扣除工作量。原块足够时直接复用，容量不足时一次申请完整的新块。成功后才释放旧块，按顺序把每个 `u8` 写入一个解释器单元，全部写完再记入新长度。空结果保留已有容量和所有者。每个输入字节仍计一次工作量。以前扩容时 `vm_copy` 额外计费的旧前缀复制已消除。客体到宿主的反向转换、普通 `vec::push`、数组复制和各项资源上限保持原状。

- 普通读取超出工作量或堆上限，依旧在客体调用处报错。独立复制示例能容纳 262,144 字节。更多活跃分配及空闲块碎片可能降低实际容量。
- `env::var`、`fs::read_private`、`process::image` 原本就先申请完整结果，现在也省去逐项压入。空间或工作量不足仍返回 `false`，保留旧内容。失败传输最多扣完剩余工作量。宿主取得结果之前的临时缓冲、系统调用和已经发生的外部效果仍在客体预算之外。
- [公开接口测试](../tests/bootstrap_interpreter/bytes.rs)先在旧实现的复制示例第 152 字节得到堆上限错误。新版覆盖空文件、131,073 和 262,144 字节。262,145 字节在同一位置拒绝且无输出文件。另测长缓冲接收短文件、空文件再压入和弹出。重复 15 次成功读取 256 KiB 后，第 16 次普通读取因工作量不足失败，可恢复读取保留原值 42，下一条需要接收参数字节的操作报告超限。
- [跨代测试](../tests/bootstrap_interpreter_stages.rs)用直接 ELF 和 C 两条路径读取 256 KiB，在末尾窗口用 `bytes::load_u16_le` 读取 `0xfffe`，再弹出 255。GCC、Clang 分别通过。三款七包工具还分别对照了 20 种文件长度，从 0 到 524,288 字节。原生复制示例全部成功，解释器在 262,145 和 524,288 两档按预期拒绝，其他档逐字节相同。

## 用户程序与编译成本

[实现提交](https://github.com/vela-lang-studio/vela-lang/commit/d96e9d0f92a71f0602d7d8d2fc65fedd3bda48d8)只改了自举解释器。两版直接自举工具、各自由 GCC 15.2 和 Clang 21.1.8 优化的四个工具均参与计量。Linux 7.0.0，Core i5-14490F，powersave，编译器、项目和临时输出在 iSCSI。主机有并行任务，一分钟负载约 22 至 27。未固定时钟频率或清空系统页缓存。

[脚本](../benchmarks/interpreter_bytes.py)用六种产物轮转并反向，每次启动独立进程，计入读取源码、检查、解释执行、I/O 和退出。[CPU 2](../benchmarks/results/interpreter-bytes-2.json)、[CPU 6](../benchmarks/results/interpreter-bytes-6.json)、[CPU 4](../benchmarks/results/interpreter-bytes-4.json) 各预热 2 次，计量 12、12、24 次。下表各格合并 48 个样本，按实际经过时间取中位数，单位毫秒。

| 工作量 | 直接自举工具旧 → 新 | GCC 工具旧 → 新 | Clang 工具旧 → 新 |
| --- | ---: | ---: | ---: |
| 复制 4 KiB | 2.691 → 2.412 | 2.843 → 3.056 | 2.631 → 2.753 |
| 复制 128 KiB | 11.187 → 5.762 | 5.491 → 4.690 | 6.315 → 4.708 |
| 28 次普通读取 | 88.342 → 25.001 | 15.855 → 6.072 | 20.897 → 5.946 |
| 28 次私有文件读取 | 83.657 → 24.443 | 14.963 → 6.028 | 20.747 → 6.082 |
| 锁定离线项目开发构建 | 5.727 → 5.562 | 4.783 → 4.235 | 4.732 → 5.238 |

复制应用逐次核对退出状态、两条输出流和目标文件内容。重复读取用同一个向量接收每次 128 KiB 的文件，再取偏移 `i * 913` 处的两字节窗口交给 `bytes::load_u16_be`。Python 独立计算 28 个字段之和。开发构建输出独占新建，关闭自举项目缓存，产物逐次与输出 42 的同一 ELF 比较。4 KiB 复制在 GCC 和 Clang 工具上的经过时间增加 7.5% 和 4.6%，进程 CPU 时间分别减少 10.9% 和 7.1%。Clang 工具的离线项目开发构建经过时间增加 10.7%，进程 CPU 时间增加 1.6%。

七包自举含链接，每轮与输入工具逐字节核对。[CPU 2](../benchmarks/results/interpreter-bytes-rebuild-2.json)、[CPU 6](../benchmarks/results/interpreter-bytes-rebuild-6.json)、[CPU 4](../benchmarks/results/interpreter-bytes-rebuild-4.json) 的经过时间分别变化 +7.0%、+4.8%、−2.6%。合并 48 个样本，经过时间中位数从 683.874 增至 702.445 毫秒，CPU 时间从 653.332 增至 660.199 毫秒。直接构建工具本身没有执行客体字节传输。这里保留这项回退，尚不能据此确定成因。

## 自举与复查

- 三款新版七包工具各自生成的直接 ELF 和 C11 源码分别逐字节一致，SHA-256 前缀分别为 `86702b1d68bd` 和 `60cc2e2c4b20`。新旧直接工具都是 1,675,264 字节。新版 C11 从 6,065,195 增至 6,065,983 字节。无工具搜索路径下，三种工具都能解释七包项目运行帮助、执行离线项目、把返回 42 的小程序编成与直接构建相同的 ELF。
- `improve-codebase-architecture` 复查 `353ad9f..170908a`。共享替换逻辑留在解释器向量模块，两条入口保留不同的超限策略。宿主适配、堆分配器、所有权、切片窗口、前端、其他后端和目标规则均未修改。独立复查后补上长短结果交替覆盖、空向量和再次压入的回归。临时报告 SHA-256 前缀为 `b6095d19fc96`。按单元压缩八个字节会影响窗口、预算与向量表示，未实施。这里没有对分配器或代码生成做一般性证明。

合流后用 `7109a7f` 与 `96adce2` 重跑 26 种长度。每版分别用直接、GCC、Clang 三种工具，输入名包含中文，输出路径包含空格。156 次运行逐次核对退出状态、成功输出字节和失败后文件是否不存在。131,073、181,817、262,143 和 262,144 字节这四种长度在三种工具上共 12 次由拒绝转为正确复制，262,145 和 262,400 字节仍在同一处拒绝。

## 复现

按[七包流程](bootstrap-toolchain.md)分别从 `353ad9f` 和 `170908a` 准备绝对目录 `before`、`after`，各含 `project`、`xeno` 及其 `--release --cc` 生成的 `gcc`、`clang`。在新版仓库根目录执行。按本机可用逻辑 CPU 调整编号，保留已配置的临时目录和种子构建缓存路径。

```sh
set -eu
cargo test --locked --offline --test bootstrap_interpreter --test bootstrap_interpreter_stages --test packaging
CC=clang cargo test --locked --offline --test bootstrap_interpreter_stages
for cpu in 2 6 4; do
    n=12
    if test "$cpu" = 4; then n=24; fi
    taskset -c "$cpu" python3 benchmarks/interpreter_bytes.py "$before" "$after" --samples "$n"
    taskset -c "$cpu" env -u XENO_CACHE_DIR python3 benchmarks/bootstrap_division.py "$before" "$after" rebuild --samples "$n"
done
```
