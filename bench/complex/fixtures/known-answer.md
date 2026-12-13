---
title: "Torture: \"Quoted\" Title"
author: "A. Tester"
language: en
---

# <a id="tables"></a>Tables

Simple table follows.

<table><caption>Caption One</caption><thead><tr><th>Name</th><th>Qty</th></tr></thead>&#10;<tbody><tr><td>Alpha</td><td>1</td></tr><tr><td>Beta | pipe</td><td>2</td></tr></tbody></table>

Spanning table follows.

<table><tbody><tr><th colspan="2">Wide Header</th></tr><tr><td rowspan="2">Tall</td><td>R1</td></tr><tr><td>R2</td></tr></tbody></table>

Headerless table follows.

<table><tbody><tr><td>h1c1</td><td>h1c2</td></tr><tr><td>h2c1</td><td>h2c2</td></tr></tbody></table>

Block-content table follows.

<table><tbody><tr><th>Item</th><th>Notes</th></tr><tr><td><p>Para one</p><p>Para two</p></td><td><ul><li>li-a</li><li>li-b</li></ul></td></tr></tbody></table>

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

<dl><dt>Term A</dt><dd>Definition A</dd><dt>Term B</dt><dd>Definition B</dd></dl>

3.  three
    *   nested bullet
        1.  deep
4.  four

> Quote line
> 
> > Nested quote

<div class="poem"><p class="line" style="white-space: pre-wrap">Verse line one<br>Verse line two<br>    Verse line three</p></div>

<ruby>漢<rt>kan</rt>字<rt>ji</rt></ruby> and <span dir="rtl">שלום</span> and literal \* \_ \[ \] # chars & \<angle>.

* * *

![A dot](known-answer_images/dot.png)

Figure caption text

![SvgText](known-answer_images/inline-figure-0001.svg)

Math: <math xmlns="http://www.w3.org/1998/Math/MathML" alttext="x squared plus one"><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><mn>1</mn></math> end.

not a heading

Summary line

Details body

![](known-answer_images/page.png)

## Endnotes

1.  <a id="en2"></a>

    Endnote two text.

Last paragraph.

