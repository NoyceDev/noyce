"""Writes the documents beside it: `python3 make.py`. Nothing in them comes from a real file.

Each holds one of everything Noyce reads in its format; crates/daemon/src/documents/tests.rs
says what has to come out, and web/e2e/documents.spec.ts attaches them.
"""

import struct
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).parent
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
MAIN = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
DRAW = "http://schemas.openxmlformats.org/drawingml/2006"
SLIDE = "http://schemas.openxmlformats.org/presentationml/2006/main"
SHEET = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
THREADS = "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments"


def png(red, green, blue):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    size = 24
    rows = (b"\0" + bytes([red, green, blue]) * size) * size
    head = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    start = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head)
    return start + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def rels(**targets):
    """`rId1="styles styles.xml"`: the kind of part and where it is."""
    out = "".join(
        f'<Relationship Id="{name}" Type="{OFFICE}/{it.split()[0]}" Target="{it.split()[1]}"/>'
        for name, it in targets.items()
    )
    space = "http://schemas.openxmlformats.org/package/2006/relationships"
    return f'<Relationships xmlns="{space}">{out}</Relationships>'


def write(name, main, kind, parts):
    types = "http://schemas.openxmlformats.org/package/2006/content-types"
    content = (
        f'<Types xmlns="{types}">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Default Extension="png" ContentType="image/png"/>'
        f'<Override PartName="/{main}" ContentType="application/vnd.openxmlformats-officedocument.{kind}.main+xml"/>'
        "</Types>"
    )
    parts = {"[Content_Types].xml": content, "_rels/.rels": rels(r1=f"officeDocument {main}")} | parts
    with zipfile.ZipFile(HERE / name, "w", zipfile.ZIP_DEFLATED) as out:
        for path, data in parts.items():
            entry = zipfile.ZipInfo(path, (2026, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            if isinstance(data, str):
                data = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n' + data
            out.writestr(entry, data)


def chart(title, series, names, values):
    def points(all, kind):
        inner = "".join(f'<c:pt idx="{at}"><c:v>{it}</c:v></c:pt>' for at, it in enumerate(all))
        return f"<c:{kind}Ref><c:f>Sheet1!A1</c:f><c:{kind}Cache>{inner}</c:{kind}Cache></c:{kind}Ref>"

    return (
        f'<c:chartSpace xmlns:c="{DRAW}/chart" xmlns:a="{DRAW}/main"><c:chart>'
        f"<c:title><c:tx><c:rich><a:p><a:r><a:t>{title}</a:t></a:r></a:p></c:rich></c:tx></c:title>"
        f"<c:plotArea><c:barChart><c:ser><c:tx>{points([series], 'str')}</c:tx>"
        f"<c:cat>{points(names, 'str')}</c:cat><c:val>{points(values, 'num')}</c:val>"
        "</c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"
    )


def word():
    def run(text):
        return f'<w:r><w:t xml:space="preserve">{text}</w:t></w:r>'

    def p(inner, look=""):
        return f"<w:p>{f'<w:pPr>{look}</w:pPr>' if look else ''}{inner}</w:p>"

    def item(text, level, number):
        look = f'<w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{number}"/></w:numPr>'
        return p(run(text), look)

    def cell(text, look=""):
        return f"<w:tc><w:tcPr>{look}</w:tcPr>{p(run(text))}</w:tc>"

    table = (
        f"<w:tbl><w:tr>{cell('Item')}{cell('Cost')}{cell('Paid by')}</w:tr>"
        f"<w:tr>{cell('Shelves')}{cell('400')}" + cell("Ana", '<w:vMerge w:val="restart"/>') + "</w:tr>"
        f"<w:tr>{cell('Paint')}{cell('120')}" + cell("", "<w:vMerge/>") + "</w:tr>"
        "<w:tr>" + cell("Total 520", '<w:gridSpan w:val="3"/>') + "</w:tr></w:tbl>"
    )
    picture = (
        f'<w:r><w:drawing><wp:inline xmlns:wp="{DRAW}/wordprocessingDrawing">'
        '<wp:docPr id="1" name="Picture 1" descr="The shop front"/>'
        f'<a:graphic xmlns:a="{DRAW}/main"><a:graphicData><pic:pic xmlns:pic="{DRAW}/picture">'
        '<pic:blipFill><a:blip r:embed="rImage"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>'
        "</wp:inline></w:drawing></w:r>"
    )
    body = (
        p(run("Shop plan"), '<w:pStyle w:val="Title"/>')
        + p(run("Opening"), '<w:pStyle w:val="Heading1"/>')
        + p(
            run("We open on ")
            + '<w:del w:id="1" w:author="Ben"><w:r><w:delText>3 March</w:delText></w:r></w:del>'
            + f'<w:ins w:id="2" w:author="Ana">{run("10 March")}</w:ins>'
            + run(" in ")
            + '<w:commentRangeStart w:id="0"/>'
            + run("Mill Road")
            + '<w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r>'
            + run(".")
            + '<w:r><w:footnoteReference w:id="2"/></w:r>'
        )
        + item("Order the shelves", 0, 1)
        + item("White ones", 1, 1)
        + item("Call the painter", 0, 2)
        + table
        + p(picture)
    )
    levels = '<w:lvl w:ilvl="0"><w:numFmt w:val="{0}"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="{0}"/></w:lvl>'
    numbers = "".join(
        f'<w:abstractNum w:abstractNumId="{at}">{levels.format(it)}</w:abstractNum>'
        for at, it in enumerate(["bullet", "decimal"])
    )
    numbers += '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>'
    space = f'xmlns:w="{MAIN}" xmlns:r="{OFFICE}"'
    write(
        "brief.docx",
        "word/document.xml",
        "wordprocessingml.document",
        {
            "word/document.xml": f"<w:document {space}><w:body>{body}</w:body></w:document>",
            "word/_rels/document.xml.rels": rels(
                rStyles="styles styles.xml",
                rNumbers="numbering numbering.xml",
                rComments="comments comments.xml",
                rNotes="footnotes footnotes.xml",
                rHeader="header header1.xml",
                rFooter="footer footer1.xml",
                rImage="image media/image1.png",
            ),
            "word/styles.xml": f"<w:styles {space}>"
            '<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>'
            '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style></w:styles>',
            "word/numbering.xml": f"<w:numbering {space}>{numbers}</w:numbering>",
            "word/comments.xml": f'<w:comments {space}><w:comment w:id="0" w:author="Ben">'
            f"{p(run('Is the lease signed?'))}</w:comment></w:comments>",
            "word/footnotes.xml": f'<w:footnotes {space}><w:footnote w:id="2">'
            f"{p(run('Number 12, next to the bakery.'))}</w:footnote></w:footnotes>",
            "word/header1.xml": f"<w:hdr {space}>{p(run('Draft for Ana'))}</w:hdr>",
            "word/footer1.xml": f"<w:ftr {space}>{p(run('Shop plan 2027'))}</w:ftr>",
            "word/media/image1.png": png(40, 120, 200),
        },
    )


def powerpoint():
    space = f'xmlns:p="{SLIDE}" xmlns:a="{DRAW}/main" xmlns:r="{OFFICE}"'

    def shape(kind, *lines):
        text = "".join(f"<a:p>{look}<a:r><a:t>{it}</a:t></a:r></a:p>" for look, it in lines)
        holder = f'<p:ph type="{kind}"/>' if kind else ""
        return (
            f'<p:sp><p:nvSpPr><p:cNvPr id="2" name="Shape"/><p:cNvSpPr/><p:nvPr>{holder}</p:nvPr></p:nvSpPr>'
            f"<p:spPr/><p:txBody><a:bodyPr/>{text}</p:txBody></p:sp>"
        )

    def slide(inner, look=""):
        return f"<p:sld {space}{look}><p:cSld><p:spTree>{inner}</p:spTree></p:cSld></p:sld>"

    def notes(text):
        return f"<p:notes {space}><p:cSld><p:spTree>{shape('body', ('', text))}</p:spTree></p:cSld></p:notes>"

    def cell(text):
        return f"<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></a:txBody></a:tc>"

    picture = (
        '<p:pic><p:nvPicPr><p:cNvPr id="4" name="Picture" descr="Plan of the shop"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>'
        '<p:blipFill><a:blip r:embed="rImage"/></p:blipFill><p:spPr/></p:pic>'
    )

    def frame(kind, inner):
        return (
            '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Frame"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>'
            f'<a:graphic><a:graphicData uri="{DRAW}/{kind}">{inner}</a:graphicData></a:graphic></p:graphicFrame>'
        )

    table = f"<a:tbl><a:tr>{cell('Day')}{cell('Hours')}</a:tr><a:tr>{cell('Monday')}{cell('9 to 5')}</a:tr></a:tbl>"
    graph = f'<c:chart xmlns:c="{DRAW}/chart" r:id="rChart"/>'
    write(
        "talk.pptx",
        "ppt/presentation.xml",
        "presentationml.presentation",
        {
            # The second file is shown first.
            "ppt/presentation.xml": f'<p:presentation {space}><p:sldIdLst><p:sldId id="256" r:id="rB"/>'
            '<p:sldId id="257" r:id="rA"/><p:sldId id="258" r:id="rC"/></p:sldIdLst></p:presentation>',
            "ppt/_rels/presentation.xml.rels": rels(
                rA="slide slides/slide1.xml",
                rB="slide slides/slide2.xml",
                rC="slide slides/slide3.xml",
                rAuthors="commentAuthors commentAuthors.xml",
            ),
            "ppt/commentAuthors.xml": f'<p:cmAuthorLst {space}><p:cmAuthor id="0" name="Ben"/></p:cmAuthorLst>',
            "ppt/slides/slide2.xml": slide(
                shape("body", ("", "Fresh bread"), ('<a:pPr lvl="1"/>', "Every morning"))
                + shape("title", ("", "Why a shop"))
                + shape("sldNum", ("", "1"))
                + picture
            ),
            "ppt/slides/_rels/slide2.xml.rels": rels(
                rNotes="notesSlide ../notesSlides/notesSlide1.xml",
                rComments="comments ../comments/comment1.xml",
                rImage="image ../media/image1.png",
            ),
            "ppt/notesSlides/notesSlide1.xml": notes("Bring samples of the rye bread."),
            "ppt/comments/comment1.xml": f'<p:cmLst {space}><p:cm authorId="0"><p:text>Shorter title?</p:text></p:cm></p:cmLst>',
            "ppt/slides/slide1.xml": slide(
                shape("title", ("", "Sales")) + frame("chart", graph) + frame("table", table)
            ),
            "ppt/slides/_rels/slide1.xml.rels": rels(rChart="chart ../charts/chart1.xml"),
            "ppt/charts/chart1.xml": chart("Loaves sold", "2026", ["Spring", "Summer"], [1200, 950]),
            "ppt/slides/slide3.xml": slide(
                shape("title", ("", "Backup")) + shape("", ("", "Only if somebody asks")), ' show="0"'
            ),
            "ppt/media/image1.png": png(200, 120, 40),
        },
    )


def excel():
    space = f'xmlns="{SHEET}" xmlns:r="{OFFICE}"'
    words = ["Item", "Price", "Count", "Total", "Bought", "Flour", "Yeast", "Open until the end of March"]
    first = (
        '<row r="1">' + "".join(f'<c r="{c}1" t="s"><v>{at}</v></c>' for at, c in enumerate("ABCDE")) + "</row>"
        '<row r="2"><c r="A2" t="s"><v>5</v></c><c r="B2"><v>12.5</v></c><c r="C2"><v>4</v></c>'
        '<c r="D2"><f t="shared" ref="D2:D3" si="0">B2*C2</f><v>50</v></c><c r="E2" s="1"><v>46381</v></c></row>'
        '<row r="3"><c r="A3" t="s"><v>6</v></c><c r="B3"><v>0.30000000000000004</v></c><c r="C3"><v>10</v></c>'
        '<c r="D3"><f t="shared" si="0"/><v>3</v></c></row>'
        '<row r="4"><c r="D4"><f>SUM(Totals)</f></c></row>'
        '<row r="6"><c r="A6" t="s"><v>7</v></c></row>'
    )
    many = "".join(
        f'<row r="{at}"><c r="A{at}"><v>{at}</v></c><c r="B{at}" t="inlineStr"><is><t>visit {at}</t></is></c></row>'
        for at in range(1, 451)
    )
    drawing = f'<c:chart xmlns:c="{DRAW}/chart" r:id="rChart"/>'
    write(
        "budget.xlsx",
        "xl/workbook.xml",
        "spreadsheetml.sheet",
        {
            "xl/workbook.xml": f'<workbook {space}><sheets><sheet name="Costs" sheetId="1" r:id="r1"/>'
            '<sheet name="Visits" sheetId="2" r:id="r2"/><sheet name="Margins" sheetId="3" state="hidden" r:id="r3"/></sheets>'
            '<definedNames><definedName name="Totals">Costs!$D$2:$D$3</definedName>'
            '<definedName name="_xlnm.Print_Area">Costs!$A$1</definedName></definedNames></workbook>',
            "xl/_rels/workbook.xml.rels": rels(
                r1="worksheet worksheets/sheet1.xml",
                r2="worksheet worksheets/sheet2.xml",
                r3="worksheet worksheets/sheet3.xml",
                rStyles="styles styles.xml",
                rWords="sharedStrings sharedStrings.xml",
                rPeople="person persons/person.xml",
            ),
            "xl/styles.xml": f'<styleSheet {space}><numFmts><numFmt numFmtId="164" formatCode="d\\ mmmm\\ yyyy"/></numFmts>'
            '<cellXfs><xf numFmtId="0"/><xf numFmtId="164"/></cellXfs></styleSheet>',
            "xl/sharedStrings.xml": f"<sst {space}>" + "".join(f"<si><t>{it}</t></si>" for it in words) + "</sst>",
            "xl/persons/person.xml": f'<personList xmlns="{THREADS}"><person displayName="Ben" id="b1"/></personList>',
            "xl/worksheets/sheet1.xml": f'<worksheet {space}><dimension ref="A1:E6"/><sheetData>{first}</sheetData>'
            '<mergeCells><mergeCell ref="A6:E6"/></mergeCells><drawing r:id="rDrawing"/></worksheet>',
            "xl/worksheets/_rels/sheet1.xml.rels": rels(
                rDrawing="drawing ../drawings/drawing1.xml",
                rTalk="threadedComment ../threadedComments/threadedComment1.xml",
            ),
            "xl/threadedComments/threadedComment1.xml": f'<ThreadedComments xmlns="{THREADS}">'
            '<threadedComment ref="B2" personId="b1" id="c1"><text>Cheaper at the mill?</text></threadedComment></ThreadedComments>',
            "xl/drawings/drawing1.xml": f'<xdr:wsDr xmlns:xdr="{DRAW}/spreadsheetDrawing" xmlns:r="{OFFICE}">'
            f'<xdr:graphicFrame><xdr:cNvPr id="2" name="Chart 1"/>{drawing}</xdr:graphicFrame></xdr:wsDr>',
            "xl/drawings/_rels/drawing1.xml.rels": rels(rChart="chart ../charts/chart1.xml"),
            "xl/charts/chart1.xml": chart("Costs so far", "Total", ["Flour", "Yeast"], [50, 3]),
            "xl/worksheets/sheet2.xml": f"<worksheet {space}><sheetData>{many}</sheetData></worksheet>",
            "xl/worksheets/sheet3.xml": f'<worksheet {space}><sheetData><row r="7"><c r="C7" t="b"><v>1</v></c></row></sheetData></worksheet>',
        },
    )


def pdf(pages, extra):
    """`pages` are drawing instructions; `extra` are the objects after the pages, from 4 + 2 per page."""
    first = 4
    kids = " ".join(f"{first + 2 * at} 0 R" for at in range(len(pages)))
    outline, fields, notes = extra
    outline = outline and f"/Outlines {outline}"
    form = fields and f"/AcroForm<</Fields[{fields}]>>"
    objects = [
        f"<</Type/Catalog/Pages 2 0 R{outline}{form}>>",
        f"<</Type/Pages/Count {len(pages)}/Kids[{kids}]>>",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    ]
    for at, page in enumerate(pages):
        asides = f"/Annots[{notes}]" if at == 0 and notes else ""
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents {first + 2 * at + 1} 0 R{asides}>>"
        )
        objects.append(f"<</Length {len(page)}>>stream\n{page}\nendstream")
    return objects


def save(name, objects):
    out = b"%PDF-1.4\n"
    places = []
    for number, it in enumerate(objects, 1):
        places.append(len(out))
        out += f"{number} 0 obj\n{it}\nendobj\n".encode("latin-1")
    table = f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n" + "".join(f"{it:010} 00000 n \n" for it in places)
    end = f"trailer<</Size {len(objects) + 1}/Root 1 0 R>>\nstartxref\n{len(out)}\n%%EOF\n"
    (HERE / name).write_bytes(out + table.encode() + end.encode())


def pdfs():
    # Lines moved by Td inside one text object, as LaTeX writes them, and a small table.
    one = "BT /F1 18 Tf 72 700 Td (Lease) Tj /F1 12 Tf 0 -30 Td (The rent is 900 a month,) Tj 0 -14 Td (due on the first.) Tj ET"
    two = "BT /F1 12 Tf 1 0 0 1 72 700 Tm (Year) Tj 1 0 0 1 272 700 Tm (Rent) Tj 1 0 0 1 72 680 Tm (2027) Tj 1 0 0 1 272 680 Tm (10,800) Tj ET"
    objects = pdf([one, two], ("8 0 R", "11 0 R", "10 0 R 11 0 R"))
    objects += [
        "<</Type/Outlines/First 9 0 R/Last 9 0 R/Count 1>>",
        "<</Title(Rent by year)/Parent 8 0 R/Dest[6 0 R/Fit]>>",
        "<</Type/Annot/Subtype/Text/Rect[300 600 320 620]/T(Ben)/Contents(Ask for 850.)>>",
        "<</Type/Annot/Subtype/Widget/FT/Tx/T(tenant)/V(Ana Mill)/Rect[72 500 200 520]>>",
    ]
    save("lease.pdf", objects)
    save("scan.pdf", pdf(["0.8 g 72 72 468 648 re f"], ("", "", "")))


word()
powerpoint()
excel()
pdfs()
