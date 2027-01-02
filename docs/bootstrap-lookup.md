# 自举前端的函数名查找

[核心诉求](requirements.md)中的编译速度、编译器分层和自举共用一项改进。直接自举编译器重建同一份七包工具链源码的中位耗时由 1,156 毫秒降至 709 毫秒。下面比较 `05c35bb` 和 `244d243`。数据只说明这一处前端改动的效果，尚不足以判定 V03 的跨语言目标已经达到。

## 哪一步重复做了工作

先用[函数基准](../benchmarks/bench.py)生成单文件程序。每个辅助函数都声明一次、调用一次。旧前端为每次查重和调用从头遍历变长签名。辅助函数从 128 个增到 512 个时，完整名称比较次数增长到原来的 15.46 倍。下表是 GCC 插桩的最小驱动运行一次 `check` 的调用数，统计整个过程，包括其他语法结构触发的同类调用。

| 操作 | 旧版 128 | 旧版 512 | 新版 128 | 新版 512 |
| --- | ---: | ---: | ---: | ---: |
| `same_name` | 17,153 | 265,217 | 829 | 3,347 |
| `next_function` | 17,157 | 265,221 | 773 | 3,077 |
| 仅声明 C 导入和空入口时的 `same_name` | 16,384 | 262,144 | 355 | 259 |

位置对照使用另一组输入。2,048 个函数都返回参数加一，依次调用全部函数后再重复调用 `f0000` 共 2,048 次。只移动 `f0000` 的声明，输入长度、调用和结果相同。旧工具把首个声明移到最后使检查中位数由 709.95 增至 1,455.98 毫秒，新工具为 52.57 和 53.37 毫秒。两版分开采样，宜看每版内部的位置差。

## 架构复查与处理

`improve-codebase-architecture` 复查后保留了原签名表以及所有后端共用的偏移和声明顺序。以下改动都在前端和局部状态实现内，未改变目标配置、链接、C ABI、验证语义或预算。

1. [声明扫描](../bootstrap/frontend/declarations.xeno)按命名空间和名称建立临时索引。[标准库选择](../bootstrap/frontend/libraries.xeno)沿用它解析所需函数，再按原顺序复制签名。此时偏移会变，旧索引随即丢弃。[检查函数体](../bootstrap/frontend/functions.xeno)前利用原有的遍历按最终偏移重建。这让[调用](../bootstrap/frontend/calls.xeno)可以查到前向与互递归函数，可见性仍由原规则判断。
2. 所有函数体共享这一份只读名称索引。[局部表](../bootstrap/ir/locals.xeno)在每次进入函数时重新设置解析头部，包括借用、所有权错误、旧值和表达式预算，在索引之后添加局部桶与绑定。离开函数时只弹出这部分。这样无需为每个函数复制整张表。
3. 单文件用命名空间 0，包和标准库用正数。另用内部的 −1 记录所有包的 C 导入和导出，仍先检查 FFI 授权再按声明顺序查重。缺少导入时不会进入该命名空间。仅优化普通函数时，512 个 C 导入仍触发 131,201 次名称比较，因此也要处理链接名称。
4. 桶数从 8 起倍增，直到不小于当前源码向量长度除以 64 的整数商。每个条目存放命名空间、名称起点、签名偏移和前一条目的位置，链长没有固定上限。命中桶后仍核对命名空间和完整拼写。局部与字段索引保持原有乘数 31。函数名改用 131，取低 32 位并折叠后再选择桶，避免 `Aa` 和 `BB` 的等长组合天然同值。512 个组合的名称比较由中间版本的 263,681 次降为 2,363 次。

额外空间随源码长度和声明数增长。桶数按字节规模估算，比较次数会随名称分布与桶数跳变，因此 C 导入样本的比较次数可以随规模下降。刻意制造长冲突链仍可能让总成本达到二次。现有样本没有给出最坏情况的时间保证。

## 冷检查与构建

Linux x86-64，Intel Core i5-14490F，固定到逻辑 CPU 4。每次新进程、新源码路径与输出目录，预热两轮，再交替先后顺序各测八轮，列出中位毫秒。冷构建包括链接，操作系统页缓存保留。每个构建的可执行文件都比较 SHA-256，并用输入 17、59 复核运行结果。机器同时承担其他工作，短任务波动尤其明显。

| 辅助函数数 | 旧检查 | 新检查 | 检查加速 | 旧构建 | 新构建 | 构建加速 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 0.59 | 0.52 | 1.12× | 2.17 | 2.58 | 0.84× |
| 64 | 3.19 | 2.55 | 1.25× | 5.32 | 4.74 | 1.12× |
| 256 | 13.88 | 9.35 | 1.48× | 26.00 | 18.58 | 1.40× |
| 512 | 47.57 | 19.95 | 2.39× | 57.18 | 30.49 | 1.88× |
| 1,024 | 104.60 | 31.76 | 3.29× | 136.40 | 51.48 | 2.65× |
| 2,048 | 454.44 | 81.00 | 5.61× | 412.13 | 105.79 | 3.90× |
| 4,096 | 1,404.00 | 152.36 | 9.21× | 1,650.33 | 224.29 | 7.36× |

一个辅助函数的构建在这八轮中变慢。另预热四轮测 96 轮，检查 0.76 → 0.78 毫秒，构建 2.60 → 2.50 毫秒。微型输入没有稳定的速度优势。将两版工具分别转成 C 再由 Clang `-O3` 编译，4,096 个函数的检查为 227.70 → 31.89 毫秒，构建为 282.01 → 55.67 毫秒。这组编译器与上表的直接自举二进制不同。

也用两版工具交替构建 `244d243` 组装出的同一项目，源码共 1,533,743 字节。清空环境后只设置临时目录和不可用的 `PATH`，使用 `build --locked --offline`，每次写新路径。预热两轮、测八轮的中位数为 1,155.86 → 709.23 毫秒，约 1.63 倍。所有 1,667,072 字节的可执行文件逐字节相同。

## 等价性检查

- [回归用例](../tests/bootstrap/modules.rs)覆盖跨包同名、短名与前缀、私有调用、互递归、标准库、同桶的 `A` 与 `BB` 以及全局 C 重名。临时变体分别去掉全名比较、命名空间比较、C 查重或所有权错误复位，这四个变体都被对应样本识别。
- 差分检查另覆盖 70 个错误输入和 8 个合法输入。最小驱动的退出码和两路输出完全相同。完整工具的用户诊断 `#error byte`、字节位置和退出码不变，附带的 `assertion failed` 指向编译器自身源码，偏移随实现变化。合法样本另比较 32 份原生、对象、C 和 Wasm 输出。
- [应用](../examples/verified)和[证明样本](../proof/examples)各 16 个。两版的 144 份输出逐字节相同，包括原生程序、对象、头文件、C、Wasm 以及 `verify --total` 交给 Z3 的 1,871 项 SMT 查询。可执行样本经解释和原生执行均输出 42。查询一致仅覆盖这些样本，机器码证明另由 Lean 反射测试核验。
- [多包自举](bootstrap-toolchain.md)从种子启动、跨代重建、独立对象再链接和 GCC、Clang 通过 C 重建都得到相同的原生工具。其 SHA-256 为 `0504f6936515b3f142b78513f1a580e34a9ad1291707966f1bba75d61b03fb15`。GCC 调试与 Clang 发布配置分别运行 18 个相关测试目标，每套各过 250 项，包括单独运行的机器码反射用例。

## 复现

在两个指定版本的源码根目录分别运行 [`scripts/bootstrap-toolchain.sh`](../scripts/bootstrap-toolchain.sh) 并用 `-o` 保存为不同的新文件。将两个工具的绝对路径设为 `OLD` 和 `NEW`。在包含两个提交的仓库根目录运行以下命令，`TMPDIR` 指向已挂载的 iSCSI 工作目录。两版直接自举工具执行相同的基准。

```sh
taskset -c 4 python3 -B - "$OLD" "$NEW" <<'PY'
import hashlib, json, sys, tempfile
from pathlib import Path
from statistics import median
sys.path.insert(0, "benchmarks")
import bench
old, new = map(Path, sys.argv[1:])
for n in [1,64,256,512,1024,2048,4096]:
    sources, expected = bench.functions(n)
    for stage in ("check", "build"):
        rows = [[], []]
        images = set()
        for sample in range(-2,8):
            for i in ([0,1] if sample % 2 == 0 else [1,0]):
                with tempfile.TemporaryDirectory() as td:
                    src, exe = Path(td)/"main.xeno", Path(td)/"app"
                    src.write_text(sources["xeno"])
                    cmd = bench.build_cmd("xeno", src, exe, stage)
                    cmd[0] = (old,new)[i]
                    elapsed, out, err = bench.run(cmd)
                    assert not out and not err
                    if stage == "build":
                        images.add(hashlib.sha256(exe.read_bytes()).hexdigest())
                        for seed, answer in zip(bench.SEEDS,expected):
                            bench.execute(exe,seed,answer)
                    if sample >= 0:
                        rows[i].append(elapsed)
        assert len(images) == (stage == "build")
        a,b = map(median, rows)
        print(json.dumps([n,stage,a,b,a/b,expected,sorted(images),rows]),flush=True)
PY
```

以下命令复现普通函数的两项调用计数。根据这两个版本的 `driver.xeno` 和 `driver.c` 声明顺序，`same_name` 对应 `f247`，`next_function` 对应 `f764`。生成名称随实现变化，复验其他版本时需重新对照。

```sh
set -eu
d=$(mktemp -d)
PYTHONPATH=benchmarks python3 -B - "$d" <<'PY'
from pathlib import Path
import bench, sys
for n in (128, 512):
    (Path(sys.argv[1])/f"{n}.xeno").write_text(bench.functions(n)[0]["xeno"])
PY
for version in 05c35bb 244d243; do
    mkdir "$d/$version"
    git archive "$version" | tar -xf - -C "$d/$version"
    (
        cd "$d/$version"
        "$NEW" pack --driver -o driver.xeno
        "$NEW" build driver.xeno --emit c -o driver.c
        gcc -std=c11 -O0 -pipe -fno-inline -pg driver.c -o driver
        for n in 128 512; do
            ./driver check "../$n.xeno"
            gprof -p -b driver | awk -v n="$n" -v rev="$version" \
                '$7=="f247" || $7=="f764" {print rev, n, $7, $4}'
        done
    )
done
```

## 优化工具链合流复测

比较 `dd6194a` 与 `6a42045`。沿用第一段复现脚本，把处理器编号从 4 改为 5。直接工具由旧驱动升级，两版另分别通过 `--release --cc` 生成 GCC 和 Clang 工具。三对工具都构建普通开发 ELF。每对、每档、每个阶段按交替顺序预热两轮、计时八轮。每个输出都验证输入 17 和 59 的运行结果，并核对相同输入下的可执行文件摘要。另存[编译器摘要、产物摘要和全部样本](../benchmarks/results/lookup-merged.json)。

下表为毫秒中位数，箭头从旧版指向新版。检查和含链接的构建独立计时。这组对照只比较两版 Xeno。机器还有其他并发负载。

| 生成编译器的路径 | 单个辅助函数构建 | 4,096 个函数检查 | 4,096 个函数构建 |
|---|---:|---:|---:|
| 直接自举 | 3.40 → 4.69 | 1,448.37 → 168.17 | 1,328.51 → 199.88 |
| GCC | 2.70 → 2.29 | 152.63 → 24.24 | 172.37 → 43.88 |
| Clang | 3.13 → 3.93 | 141.20 → 21.08 | 157.03 → 32.56 |

合流后的七包 Xeno 源码为 1,558,020 字节。从旧工具升级与种子启动的三代、另一次重建和对象重链均得到 1,691,648 字节的编译器，SHA-256 为 `d635f8c0ea55971ad5c20d06fde679987cb4883bbeb5e3d9f1cda653941bd909`。GCC 与 Clang 交叉复验的 C11 文本摘要前缀为 `0e68050470ab`。宿主负载较高时首次复核有一项 Lean 超时，保持原 30 秒单次上限，重新执行整个自举脚本通过。
