---
title: "Torture: \"Quoted\" Title"
author: "A. Tester"
language: en
---

# <a id="tables"></a>Tables

Simple table follows.

Caption One

| Name | Qty |
| --- | --- |
| Alpha | 1 |
| Beta \| pipe | 2 |

Spanning table follows.

| Wide Header |  |
| --- | --- |
| Tall | R1 |
| R2 |  |

Headerless table follows.

<table><tbody><tr><td>h1c1</td><td>h1c2</td></tr><tr><td>h2c1</td><td>h2c2</td></tr></tbody></table>

Block-content table follows.

Item

Notes

Para one

Para two

*   li-a
*   li-b

Nested table follows.

Outer

InnerA

InnerB

See [the first note](#fn1) and [this heading](#tables) and [chapter two](#chapter-2).

![](known-answer_images/plate.svg)

<a id="chapter-2"></a>

# Notes and code

Claim one.<a id="r1"></a>[<sup>1</sup>](#fn1) Claim two.<sup>[2](#en2)</sup> H<sub>2</sub>O and x<sup>2</sup>.

<a id="fn1"></a>

Footnote one text. [back](#r1)

```
plain pre line 1
    indented line 2
<tag> line 3
```

```javascript
let total = 0;
while (count <= 10) {
  total += count;
}
```

````rust
fn main() {
    println!("```");
}
````

Inline ``a `b` c`` and Ctrl.

Term A Definition A

Term B Definition B

3.  three
    *   nested bullet
        1.  deep
4.  four

> Quote line
> 
> > Nested quote

Verse line one  
Verse line two  
 Verse line three

漢kan字ji and שלום and literal \* \_ \[ \] # chars & \<angle>.

* * *

![A dot](known-answer_images/dot.png)

Figure caption text

![](known-answer_images/dot.png)SvgText

Math: x2\+1 end.

not a heading

HiddenText

Summary line

Details body

![](known-answer_images/page.png)

## Endnotes

1.  <a id="en2"></a>

    Endnote two text.

Last paragraph.

