# 从已知所有者借用一段连续元素

系统代码经常从长度不同的报文里读取同一个字段。若函数只能接收定长数组，就得为每个长度准备函数，或复制输入并承担额外的栈空间。借用切片把对存储的访问与类型里的固定长度分开，调用者依旧拥有原值。

## 语义取舍

借鉴 [Rust 切片类型](https://doc.rust-lang.org/reference/types/slice.html)和 [Zig 切片](https://ziglang.org/documentation/master/#Slices)，使用运行时长度和已知元素类型。Vela 选择 `&[T]` 作为只读形参，`&a[lo..hi]` 表示相对于当前视图的半开区间。来自调用者的形参还能继续借给下一层。所有来源都可追到当前函数的局部绑定或形参，不允许借用临时值、把借用存入值或通过返回传出。这个词法边界足以在当前语言里确定存活期，无需显式标记。将来支持存储引用时必须重新论证。

[Rust 的别名规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html)和 [split_at_mut](https://doc.rust-lang.org/std/primitive.slice.html#method.split_at_mut)说明了为何仅有下标检查还不够。共享视图允许重复出现。独占形参 `&mut [T]` 在调用期间需要唯一访问，允许缩小范围或临时降低权限。任何按值副本在后续写入前都必须取得独立的值语义。调用者的 `modifies` 限制子区间内可能发生的写入，借出的视图可以更大。两个静态不相交的字段也可能属于同一个可被整体替换的变量。当前由根绑定决定冲突，分离证明可留给以后的细化。

## 接口与可信边界

[切片布局](https://doc.rust-lang.org/reference/type-layout.html#slice-layout)及各后端对借用值的表示不能代替 C ABI 约定。Vela 的内部原生调用使用地址和长度。公开 C 参数可以[显式拆分为类型化指针和元素数](0008-c-buffers.md)。C 调用者可以按值传入公开结构体，再由 Vela 从其数组成员借用。Wasm 仅在模块内部持有 GC 引用、起点和长度。编译器拒绝把这些表示作为可移植的布局查询或 C 签名。

[SMT-LIB 定长位向量](https://smt-lib.org/theories-FixedSizeBitVectors.shtml)表达定长数组，切片使用携带长度的逻辑读函数。将一个区间定义为对其来源的索引变换，避免为每个切片复制或枚举所有元素。严格先证明源区间合法，再证明局部下标合法。切片长度上界与定长数组容量共享同一条规则。未来若允许其他来源，必须同时审查长度上界、可构造性和证明缓存，重新验证依赖这一界限的代码。证明依赖前端与验证器，还需独立测试后端的数据表示和错误位置。详见[语言规则与复验](../slices.md)。
