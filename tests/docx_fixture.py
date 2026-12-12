#!/usr/bin/env python3
"""Generate an original DRM-free DOCX fixture without third-party packages."""

import argparse
import base64
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

WORD = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PKG = "http://schemas.openxmlformats.org/package/2006/relationships"
DC = "http://purl.org/dc/elements/1.1/"
PNG = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNgYGBgAAAABQABpfZFQAAAAABJRU5ErkJggg=="
)


def relationships(items):
    return f'<Relationships xmlns="{PKG}">' + "".join(items) + "</Relationships>"


def fixture(path):
    document = f"""<w:document xmlns:w="{WORD}" xmlns:r="{REL}"
        xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
        xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
        xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
    <w:body>
      <w:p><w:pPr><w:pStyle w:val="CustomChapter"/></w:pPr><w:r><w:t>Field Notes</w:t></w:r></w:p>
      <w:p><w:r><w:t xml:space="preserve">This is </w:t></w:r>
       <w:r><w:rPr><w:b/><w:i/></w:rPr><w:t>important</w:t></w:r>
       <w:r><w:t xml:space="preserve">. See </w:t></w:r>
       <w:hyperlink w:anchor="results"><w:r><w:t>results</w:t></w:r></w:hyperlink>
       <w:r><w:t xml:space="preserve"> and </w:t></w:r>
       <w:hyperlink r:id="web"><w:r><w:t>the reference site</w:t></w:r></w:hyperlink>
       <w:r><w:footnoteReference w:id="2"/></w:r>
       <w:del w:id="5" w:author="A. Reader"><w:r><w:delText>Removed draft text.</w:delText></w:r></w:del>
       <w:ins w:id="6" w:author="A. Reader"><w:r><w:t xml:space="preserve"> Revised.</w:t></w:r></w:ins></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:bookmarkStart w:id="1" w:name="results"/>
       <w:r><w:t>Results</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>
      <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
       <w:r><w:t>First observation</w:t></w:r></w:p>
      <w:p><w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr></w:pPr>
       <w:r><w:t>Supporting detail</w:t></w:r></w:p>
      <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
       <w:r><w:t>Next observation</w:t></w:r></w:p>
      <w:tbl>
       <w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/></w:tblPr>
       <w:tblGrid><w:gridCol w:w="2100"/><w:gridCol w:w="2100"/></w:tblGrid>
       <w:tr><w:trPr><w:tblHeader/></w:trPr>
        <w:tc><w:p><w:r><w:t>Observation</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Count</w:t></w:r></w:p></w:tc></w:tr>
       <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr>
        <w:p><w:r><w:t>Two samples</w:t></w:r></w:p></w:tc></w:tr>
       <w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr>
        <w:p><w:r><w:t>Combined group</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Morning</w:t></w:r></w:p></w:tc></w:tr>
       <w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc>
        <w:tc><w:p><w:r><w:t>Evening</w:t></w:r></w:p></w:tc></w:tr>
      </w:tbl>
      <w:p><w:r><w:drawing><wp:inline><wp:extent cx="9525" cy="9525"/>
       <wp:docPr id="1" name="Sample" descr="Sample diagram"/>
       <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
       <pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="sample.png"/><pic:cNvPicPr/></pic:nvPicPr>
       <pic:blipFill><a:blip r:embed="picture"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
       <pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9525" cy="9525"/></a:xfrm>
       <a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>
       </wp:inline></w:drawing></w:r></w:p>
      <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Discussion</w:t></w:r></w:p>
      <w:p><w:r><w:t>Figures count once.</w:t><w:footnoteReference w:id="2"/></w:r></w:p>
      <w:sectPr/>
    </w:body></w:document>"""
    styles = f"""<w:styles xmlns:w="{WORD}">
     <w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val="en-GB"/></w:rPr></w:rPrDefault></w:docDefaults>
     <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
     <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>
     <w:style w:type="paragraph" w:styleId="CustomChapter"><w:name w:val="Chapter"/><w:basedOn w:val="Heading1"/></w:style>
    </w:styles>"""
    numbering = f"""<w:numbering xmlns:w="{WORD}">
     <w:abstractNum w:abstractNumId="0">
      <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
      <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="•"/></w:lvl>
     </w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/>
      <w:lvlOverride w:ilvl="0"><w:startOverride w:val="3"/></w:lvlOverride></w:num></w:numbering>"""
    notes = f"""<w:footnotes xmlns:w="{WORD}" xmlns:r="{REL}">
     <w:footnote w:id="2"><w:p><w:r><w:footnoteRef/><w:t xml:space="preserve"> Raw data were checked twice.</w:t></w:r>
      <w:hyperlink r:id="source"><w:r><w:t> Source log</w:t></w:r></w:hyperlink></w:p></w:footnote></w:footnotes>"""
    core = f"""<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="{DC}">
      <dc:title>Field journal</dc:title><dc:creator>A. Reader</dc:creator></cp:coreProperties>"""
    types = """<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
      <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
      <Default Extension="png" ContentType="image/png"/>
      <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
      <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
      <Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
      <Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>
      <Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>
    </Types>"""
    with ZipFile(path, "w") as archive:
        def add(name, data):
            entry = ZipInfo(name)
            entry.compress_type = ZIP_DEFLATED
            archive.writestr(entry, data)


        add("[Content_Types].xml", types)
        add("_rels/.rels", relationships([
            f'<Relationship Id="main" Type="{REL}/officeDocument" Target="word/document.xml"/>',
            f'<Relationship Id="core" Type="{PKG}/metadata/core-properties" Target="docProps/core.xml"/>',
        ]))
        add("word/document.xml", document)
        add("word/_rels/document.xml.rels", relationships([
            f'<Relationship Id="{name}" Type="{REL}/{name}" Target="{name}.xml"/>'
            for name in ("styles", "numbering", "footnotes")
        ] + [
            f'<Relationship Id="web" Type="{REL}/hyperlink" TargetMode="External" Target="https://example.org/reference"/>',
            f'<Relationship Id="picture" Type="{REL}/image" Target="media/sample.png"/>',
        ]))
        add("word/_rels/footnotes.xml.rels", relationships([
            f'<Relationship Id="source" Type="{REL}/hyperlink" TargetMode="External" Target="https://example.org/source"/>',
        ]))
        add("word/styles.xml", styles)
        add("word/numbering.xml", numbering)
        add("word/footnotes.xml", notes)
        add("docProps/core.xml", core)
        add("word/media/sample.png", PNG)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    fixture(parser.parse_args().output)
