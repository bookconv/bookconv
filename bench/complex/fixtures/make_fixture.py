#!/usr/bin/env python3
"""Write a small EPUB 3 whose every construct has a known expected Markdown rendering."""
import base64
import sys
import zipfile

PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==")
SVG = '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><title>Plate</title><rect width="10" height="10"/></svg>'

def doc(title, body):
    return f'''<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" lang="en">
<head><title>{title}</title><style>p.x {{ color: red; margin: 0 }}</style></head>
<body>
{body}
</body>
</html>'''

C1 = doc("Tables", '''<h1 id="tables">Tables</h1>
<style>.leak { font-size: 12px; display: none }</style>
<script>var leakedScript = 1;</script>
<p>Simple table follows.</p>
<table><caption>Caption One</caption><thead><tr><th>Name</th><th>Qty</th></tr></thead>
<tbody><tr><td>Alpha</td><td>1</td></tr><tr><td>Beta | pipe</td><td>2</td></tr></tbody></table>
<p>Spanning table follows.</p>
<table><tr><th colspan="2">Wide Header</th></tr><tr><td rowspan="2">Tall</td><td>R1</td></tr><tr><td>R2</td></tr></table>
<p>Headerless table follows.</p>
<table><tr><td>h1c1</td><td>h1c2</td></tr><tr><td>h2c1</td><td>h2c2</td></tr></table>
<p>Block-content table follows.</p>
<table><tr><th>Item</th><th>Notes</th></tr><tr><td><p>Para one</p><p>Para two</p></td><td><ul><li>li-a</li><li>li-b</li></ul></td></tr></table>
<p>Nested table follows.</p>
<table><tr><td>Outer</td><td><table><tr><td>InnerA</td><td>InnerB</td></tr></table></td></tr></table>
<p>See <a href="c2.xhtml#fn1">the first note</a> and <a href="#tables">this heading</a> and <a href="c2.xhtml">chapter two</a>.</p>''')

C2 = doc("Notes", '''<h1 id="notes">Notes and code</h1>
<p>Claim one.<a epub:type="noteref" href="#fn1" id="r1"><sup>1</sup></a> Claim two.<sup><a epub:type="noteref" href="c3.xhtml#en2">2</a></sup> H<sub>2</sub>O and x<sup>2</sup>.</p>
<aside epub:type="footnote" id="fn1"><p>Footnote one text. <a href="#r1">back</a></p></aside>
<pre>plain pre line 1
    indented line 2
&lt;tag&gt; line 3</pre>
<pre class="snippet" data-language="javascript"><span class="kw">let</span> total = <a id="c1" href="#c1"></a>0;
while (count &lt;= 10) {
  total += count;
}</pre>
<pre><code class="language-rust">fn main() {
    println!("```");
}</code></pre>
<p>Inline <code>a `b` c</code> and <kbd>Ctrl</kbd>.</p>
<dl><dt>Term A</dt><dd>Definition A</dd><dt>Term B</dt><dd>Definition B</dd></dl>
<ol start="3"><li>three<ul><li>nested bullet<ol><li>deep</li></ol></li></ul></li><li>four</li></ol>
<blockquote><p>Quote line</p><blockquote><p>Nested quote</p></blockquote></blockquote>
<div class="poem"><p class="line" style="white-space: pre-wrap">Verse line one<br/>Verse line two<br/>    Verse line three</p></div>
<p><ruby>漢<rt>kan</rt>字<rt>ji</rt></ruby> and <span dir="rtl">שלום</span> and literal * _ [ ] # chars &amp; &lt;angle&gt;.</p>
<hr/>
<figure><img src="img/dot.png" alt="A dot"/><figcaption>Figure caption text</figcaption></figure>
<p><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1 1"><style>.s{fill:#000;font-size:9px}</style><image width="1" height="1" xlink:href="img/dot.png"/><text>SvgText</text></svg></p>
<p>Math: <math xmlns="http://www.w3.org/1998/Math/MathML" alttext="x squared plus one"><msup><mi>x</mi><mn>2</mn></msup><mo>+</mo><mn>1</mn></math> end.</p>
<h7>not a heading</h7>
<p style="display:none">HiddenText</p>
<details><summary>Summary line</summary><p>Details body</p></details>''')

C3 = doc("Endnotes", '''<section epub:type="endnotes" role="doc-endnotes"><h2>Endnotes</h2>
<ol><li id="en2" epub:type="endnote"><p>Endnote two text.</p></li></ol></section>
<p>Last paragraph.</p>''')

NAV = doc("Contents", '''<nav epub:type="toc"><h2>Contents</h2><ol><li><a href="c1.xhtml">Tables</a></li><li><a href="c2.xhtml">Notes and code</a></li><li><a href="c3.xhtml">Endnotes</a></li></ol></nav>''')

OPF = '''<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:11111111-2222-3333-4444-555555555555</dc:identifier>
<dc:title>Torture: "Quoted" Title</dc:title><dc:creator>A. Tester</dc:creator><dc:language>en</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata>
<manifest>
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="c1" href="c1.xhtml" media-type="application/xhtml+xml" properties="scripted"/>
<item id="c2" href="c2.xhtml" media-type="application/xhtml+xml" properties="svg mathml"/>
<item id="c3" href="c3.xhtml" media-type="application/xhtml+xml"/>
<item id="plate" href="img/plate.svg" media-type="image/svg+xml"/>
<item id="page" href="img/page.png" media-type="image/png" fallback="c3"/>
<item id="dot" href="img/dot.png" media-type="image/png"/>
</manifest>
<spine><itemref idref="c1"/><itemref idref="plate"/><itemref idref="c2"/><itemref idref="page"/><itemref idref="c3"/></spine>
</package>'''

with zipfile.ZipFile(sys.argv[1], "w") as z:
    z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip")
    z.writestr("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
    z.writestr("OEBPS/content.opf", OPF)
    for name, text in (("nav", NAV), ("c1", C1), ("c2", C2), ("c3", C3)):
        z.writestr(f"OEBPS/{name}.xhtml", text)
    z.writestr("OEBPS/img/dot.png", PNG)
    z.writestr("OEBPS/img/page.png", PNG)
    z.writestr("OEBPS/img/plate.svg", SVG)
