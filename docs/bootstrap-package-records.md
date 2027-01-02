# 自举编译器的跨包结构体

[多包输入](bootstrap-modules.md)中的用户包可以声明按值结构体。库可以只包含类型。应用或库可以用 `包名::类型名` 引用直接依赖的公开结构体，既能写在字段、形参、返回值和局部类型中，也能用于构造、循环条件、契约以及 `mem` 布局查询。单文件程序仍按原方式编译。

## 例子

下面的应用仅直接依赖 `calc`。它能复制并更新收到的嵌套值。若直接写出 `base::Code`，应用也必须在自身依赖中列出 `base`。

```xeno
// base
pub struct Code { n: u16 }

// calc
pub struct Packet { code: base::Code, count: i64 }
pub fn make(n: u16) -> Packet
    ensures result.code.n == n;
{
    return Packet { code: base::Code { n: n }, count: 40 };
}

// app
fn main() -> i64 {
    let input: calc::Packet = calc::make(u16(3));
    let mut copy = calc::Packet { count: input.count, code: input.code };
    copy.code.n = u16(2);
    assert input.code.n == u16(3);
    assert mem::offset_of(calc::Packet, count) == 8;
    return copy.count + i64(copy.code.n);
}
```

三段分别是独立文件。按依赖顺序传入时，它们的直接依赖序号依次为空、`0`、`1`。两种二代产物运行后都输出 `42`。

## 类型与可见性

- 同一个包中不能重复定义结构体。相同拼写或相同布局不会让不同包声明的类型相等。若本包的 `Token` 传给要求依赖包类型的函数，编译器会报告 `expected calc::Token, found Token`。
- 公开结构体的字段及公开函数的签名不能泄漏私有结构体。依赖可以在公开接口中转交更早的公开类型。调用者可以使用推断出的值、读取字段、将值传回，显式写出包名仍需直接依赖。
- 布局按已完成的声明计算。嵌套的结构体和定长数组按值复制，返回值与原值互不影响。大小、对齐、嵌套字段偏移和布局上限与[单文件结构体](bootstrap-records.md)共用实现。

架构复查将声明归属限定在[共享前端](../bootstrap/xenoc.xeno)。包表的源码起点严格递增，按声明或使用位置二分定位所属包。局部名称查找只接受同包的声明。限定名称先查直接依赖，再查目标包和公开性。标准库正文位于用户文件之后，无法反向取用用户声明。两个发射器继续按唯一的布局表索引传递类型，避免在后端再次按名字绑定。循环扫描先跳过限定构造器的字段初始化，再由正常表达式解析器检查可见性和类型。

## 验证与升级

下列命令对应实现 `3872028`，基线为 `9c99e8d`。

```sh
set -eu
cargo build --locked --bin xeno
export XENO="${CARGO_TARGET_DIR:-target}/debug/xeno"
for cc in gcc clang; do
    CC="$cc" cargo test --locked --test bootstrap --test project_driver --test project_libraries \
        --test records --test arrays --test entry_values --test slices --test mut_slices
    CC="$cc" scripts/bootstrap.sh
    CC="$cc" scripts/bootstrap-native.sh --cross
done
```

在 Linux x86-64 上，GCC 和 Clang 各通过 98 项测试。[多包回归](../tests/bootstrap/modules.rs)覆盖同名不同包、私有类型、转交值、32 字节含数组返回值、入口观察、限定构造和错误位置。脚本比较二代与三代，再交叉重建。移除临时种子后，基线的两种二代都能直接编译新版打包源码。旧版在例子的第一处结构体声明报错，两条过渡路径均能编译新版、离线应用、跨包示例与七个单文件示例。过渡代和后续两轮重建均与同工具链的独立二代逐字节相同。

| 产物 | 字节 | SHA-256 |
| --- | ---: | --- |
| 直接 ELF | 142,830 | `b6b78dce5b44c36f9f4b8612058b5fc80a8ed4b96f5988218e5c8695c878cc10` |
| C 源码 | 436,180 | `08b56dad94330e2b42a55cdb8d88efcc81cad5d8e04af37affd7f8b9b959f1d0` |
| GCC 15.2.0 编译的 C 发射器 | 139,080 | `a26cd3766e598fd23dc58853ebf44d51764b9af8f20f1a6b2099c52667d4a7f3` |
| Clang 21.1.8 编译的 C 发射器 | 158,624 | `60bcc4de6f24e8318e9617d7326d27b6c17df293fe797da35af1832b2bd01d95` |

额外本地差分构造 3,197 个三包项目。直接二代、由它生成的 C 发射器、GCC 和 Clang 编译的发射器各接受 676 例，拒绝 2,521 例，与种子接受结果及首错字节一致。Clang 地址与未定义行为检查下重建两个发射器，固定点相同。用 256 个输入字节逐一更新八种整数宽度的嵌套字段数组，检查副本、原值、前后字段与输出，两条路径均通过。

上述测试不能排除共享缺陷，多错输入的报错顺序仍可能不同。当前结构体查找在已完成的声明中顺序扫描。项目加载、解析清单、外部 C 链接、独立库产物及静态证明属于其他工作。
