//! Synthetic reader inputs. Each test opens one document at a time.

pub const GUIDE: &str = r##"# 航行指南

海蓝刻度　来自当前范围说明。实测波长 $\lambda=2\pi/k$。

## 测量方法

收起这节时，下面的推导和两个三级标题都应隐藏。

### 校准

$$
\int_0^1 2x\,dx=1
$$

### 校准

第二个同名标题的专属词为「雾笛回声」。行内代码 `$x^2$` 保持原样。

## 附录

这一节保持可见。
"##;
pub const LOG: &str = r##"# 当班记录

## 容器

### 读数

海蓝刻度。中文与标点相连，海蓝刻度。
第一组是 $a_1=2$，第二组是 $a_2=4$。

| 取样 | 数量 |
|---|---|
| 浅水 | $2^3$ |

## 注记

```text
## 看似标题
费用 $9 和 $18
$$
a_1
$$
```

坏式测试 $\frac{1}{$。后文的标记是「晚潮未退」。
"##;
pub const INDEX: &str = r##"# 索引

## 罕见字

🌿海蓝刻度与潮汐。只有孙范围记录了「蓝鲸换气」。
"##;
pub const TYPST: &str = r##"= 近岸
#let sample = 3
$ sum_(i=1)^3 i = 6 $
原生标识「桅顶星光」。
"##;

pub const REPAIRS: &str = r##"# 维修清单

相同词根「海蓝」，没有所查整词。
"##;

pub const OUTPOST: &str = r##"# 旁站

海蓝刻度。界外孤帆。
"##;

pub const SEALED: &str = r##"# 封存备件

海蓝刻度。封存铆钉。
"##;
