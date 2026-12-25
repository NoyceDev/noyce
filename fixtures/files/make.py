"""Writes the files beside it. Nothing in them comes from a real file.

    uv run --with pyarrow --with pillow --with pillow-heif --with py7zr --with xlwt python make.py

crates/daemon/src/documents/tests.rs says what has to come out of each, and
web/e2e/files.spec.ts attaches and opens them.
"""

import base64
import io
import json
import sqlite3
import tarfile
import zipfile
from email.message import EmailMessage
from pathlib import Path

HERE = Path(__file__).parent


def drawing(width, height):
    """A picture with a different color in each corner, so a wrong turn shows."""
    from PIL import Image, ImageDraw

    image = Image.new("RGB", (width, height), "#f4efe6")
    draw = ImageDraw.Draw(image)
    w, h = width // 3, height // 3
    draw.rectangle((0, 0, w, h), "#c0392b")
    draw.rectangle((width - w, 0, width, h), "#2874a6")
    draw.rectangle((0, height - h, w, height), "#1e8449")
    return image


def pictures():
    import pillow_heif
    from PIL import Image

    pillow_heif.register_heif_opener()
    image = drawing(120, 80)
    image.save(HERE / "photo.heic", quality=60)
    image.save(HERE / "photo.avif", quality=60)
    image.save(HERE / "photo.tiff", compression="tiff_lzw")
    image.save(HERE / "photo.bmp")
    image.resize((32, 32)).convert("RGBA").save(HERE / "icon.ico", sizes=[(32, 32)])
    # A phone saves what the sensor saw and says how to turn it.
    turned = image.rotate(90, expand=True)
    exif = Image.Exif()
    exif[0x0112] = 6
    turned.save(HERE / "turned.jpg", exif=exif, quality=80)


def notebook():
    from PIL import Image

    plot = io.BytesIO()
    drawing(90, 60).save(plot, "PNG")
    table = (
        "<style>td { color: red }</style><table><thead><tr><th></th><th>day</th><th>loaves</th></tr></thead>"
        "<tbody><tr><th>0</th><td>Monday</td><td>12</td></tr><tr><th>1</th><td>Tuesday</td><td>15</td></tr></tbody></table>"
    )

    def code(count, source, *outputs):
        return {"cell_type": "code", "execution_count": count, "metadata": {}, "source": source, "outputs": list(outputs)}

    cells = [
        {"cell_type": "markdown", "metadata": {}, "source": ["# Bakery\n", "\n", "Loaves sold **each day**."]},
        code(1, ["import pandas as pd\n", "sales = pd.read_csv('sales.csv')\n", "sales"],
             {"output_type": "execute_result", "execution_count": 1, "metadata": {},
              "data": {"text/html": [table], "text/plain": ["       day  loaves\n", "0   Monday      12"]}}),
        code(2, "sales.plot()",
             {"output_type": "display_data", "metadata": {},
              "data": {"image/png": base64.b64encode(plot.getvalue()).decode(), "text/plain": ["<Figure>"]}}),
        code(3, "for i in range(5000):\n    print('row', i)",
             {"output_type": "stream", "name": "stdout", "text": [f"row {i}\n" for i in range(5000)]}),
        code(4, "1 / 0",
             {"output_type": "error", "ename": "ZeroDivisionError", "evalue": "division by zero",
              "traceback": ["\u001b[0;31mZeroDivisionError\u001b[0m: division by zero"]}),
        code(None, "# not run yet"),
        {"cell_type": "raw", "metadata": {}, "source": "raw words"},
    ]
    book = {"cells": cells, "metadata": {"kernelspec": {"display_name": "Python 3", "language": "python", "name": "python3"},
            "language_info": {"name": "python"}}, "nbformat": 4, "nbformat_minor": 5}
    (HERE / "bakery.ipynb").write_text(json.dumps(book, indent=1), encoding="utf-8")


def database():
    path = HERE / "shop.db"
    path.unlink(missing_ok=True)
    db = sqlite3.connect(path)
    db.execute("PRAGMA page_size = 1024")
    db.executescript(
        """
        CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT NOT NULL, note TEXT, photo BLOB);
        CREATE TABLE "daily visits" (day TEXT, visitors INTEGER DEFAULT 0, person REFERENCES people(id));
        CREATE INDEX by_day ON "daily visits"(day);
        CREATE VIEW busy AS SELECT day FROM "daily visits" WHERE visitors > 40;
        CREATE TABLE empty (a, b);
        """
    )
    people = [(1, "Ana", "likes | rye", b"\0\1\2"), (2, "Ben", None, None), (3, "Zo\u00eb", "two\nlines", None)]
    db.executemany("INSERT INTO people VALUES (?, ?, ?, ?)", people)
    db.executemany('INSERT INTO "daily visits" VALUES (?, ?, ?)', [(f"day {i}", i % 60, i % 3 + 1) for i in range(1200)])
    db.commit()
    db.execute("VACUUM")
    db.close()


def parquet():
    import datetime

    import pyarrow as pa
    import pyarrow.parquet as pq

    count = 48_000
    start = datetime.datetime(2026, 1, 1, tzinfo=datetime.timezone.utc)
    table = pa.table({
        "id": pa.array(range(count), pa.int64()),
        "city": pa.array([["Leeds", "York", None][i % 3] for i in range(count)]),
        "price": pa.array([i % 7 * 1.5 for i in range(count)], pa.float64()),
        "sold": pa.array([start] * count, pa.timestamp("ms", tz="UTC")),
        "tags": pa.array([["new", "rye"]] * count, pa.list_(pa.string())),
    })
    pq.write_table(table, HERE / "visits.parquet", compression="zstd")


def texts():
    rows = "Name;Stadt;Preis\r\nJos\u00e9;K\u00f6ln;1,50\r\n\"Meyer; Sohn\";M\u00fcnchen;\"2\r\nzwei \"\"Zeilen\"\"\"\r\nZo\u00eb;D\u00fcsseldorf;3,25\r\n"
    (HERE / "prices.csv").write_bytes(rows.encode("cp1252"))
    (HERE / "wide.tsv").write_bytes(("day\tloaves\r\nMonday\t12\r\n").encode("utf-16"))
    (HERE / "page.html").write_text(
        "<!doctype html><html><head><title>Bread &amp; more</title><style>p{}</style><script>alert(1)</script></head><body>"
        "<h1>Bread &amp; more</h1><p>Fresh <b>every</b>\n day, see <a href='https://example.com/menu'>the menu</a>.</p>"
        "<ul><li>Rye<ul><li>dark</li></ul></li><li>Wheat</li></ul><ol><li>First</li></ol>"
        "<table><tr><th>Loaf</th><th>Price</th></tr><tr><td>Rye</td><td>3&nbsp;pounds</td></tr></table>"
        "<pre>  mix\n  bake</pre><img src='https://example.com/a.png' alt='A loaf'></body></html>",
        encoding="utf-8",
    )
    (HERE / "logo.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="240" height="120" viewBox="0 0 240 120">'
        "<title>Shop sign</title><desc>A blue sign with the name of the shop</desc>"
        '<rect width="240" height="120" rx="12" fill="#1f4e79"/><circle cx="40" cy="60" r="20" fill="#f1c40f"/>'
        '<image xlink:href="/etc/hostname" width="10" height="10"/>'
        '<text x="76" y="68" font-size="24" fill="#fff" font-family="sans-serif">Rye <tspan>and more</tspan></text></svg>\n',
        encoding="utf-8",
    )


def packed():
    """An archive with a file of each kind that is opened from one, a name that wants out, and folders."""
    import py7zr

    plot = io.BytesIO()
    drawing(90, 60).save(plot, "PNG")
    PLOT = plot.getvalue()
    WHEN = (2026, 1, 2, 3, 4, 6)
    GOODS = {
        "docs/brief.docx": (HERE / "../documents/brief.docx").read_bytes(),
        "docs/notes.md": b"# Notes\n\nBuy **flour**.\n",
        "photo.bmp": (HERE / "photo.bmp").read_bytes(),
        "shop.db": (HERE / "shop.db").read_bytes(),
        "../../escape.txt": b"This stays in the archive.\n",
        "blob.bin": bytes(range(256)) * 4,
    }
    with zipfile.ZipFile(HERE / "goods.zip", "w", zipfile.ZIP_DEFLATED) as out:
        out.writestr(zipfile.ZipInfo("docs/", WHEN), b"")
        for name, data in GOODS.items():
            info = zipfile.ZipInfo(name, WHEN)
            info.compress_type = zipfile.ZIP_DEFLATED
            out.writestr(info, data)
    with tarfile.open(HERE / "goods.tar.gz", "w:gz", format=tarfile.GNU_FORMAT) as out:
        for name, data in GOODS.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            out.addfile(info, io.BytesIO(data))
        long = tarfile.TarInfo("a/" + "very-long-folder-name/" * 6 + "end.txt")
        long.size = 5
        out.addfile(long, io.BytesIO(b"found"))
    with py7zr.SevenZipFile(HERE / "goods.7z", "w") as out:
        for name, data in GOODS.items():
            if not name.startswith(".."):
                out.writestr(data, name)

    inner = EmailMessage()
    inner["Subject"] = "The first question"
    inner["From"] = "cem@example.com"
    inner.set_content("How much is the rye?")
    letter = EmailMessage()
    letter["Subject"] = "Bread for M\u00fcnchen"
    letter["From"] = "Ana Mill <ana@example.com>"
    letter["To"] = "Ben <ben@example.com>, cem@example.com"
    letter["Date"] = "Fri, 02 Jan 2026 09:30:00 +0100"
    letter.set_content("Hello Ben,\n\nthe list is attached.\n\nAna")
    letter.add_alternative(
        "<p>Hello Ben,</p><p>the <b>list</b> is attached.</p><img src='cid:front' alt='The shop'><p>Ana</p>",
        subtype="html",
    )
    letter.get_payload()[1].add_related(PLOT, "image", "png", cid="<front>")
    letter.add_attachment((HERE / "prices.csv").read_bytes(), "text", "csv", filename="prices.csv")
    letter.add_attachment(GOODS["docs/brief.docx"], "application", "octet-stream", filename="brief.docx")
    letter.add_attachment(inner)
    data = letter.as_bytes()
    for at, part in enumerate(it for it in letter.walk() if it.is_multipart() and it.get_boundary()):
        data = data.replace(part.get_boundary().encode(), b"=-part-%d" % at)
    (HERE / "letter.eml").write_bytes(data)
    (HERE / "saved.mht").write_text(
        "From: <Saved by a browser>\nSubject: Opening hours\nMIME-Version: 1.0\n"
        'Content-Type: multipart/related; type="text/html"; boundary="-=part"\n\n'
        "---=part\nContent-Type: text/html\nContent-Location: https://example.com/hours\n\n"
        "<html><head><title>x</title></head><body><h1>Opening hours</h1><p>From seven.</p>"
        "<img src='https://example.com/a.png' alt='The door'></body></html>\n"
        "---=part\nContent-Type: image/png\nContent-Transfer-Encoding: base64\n"
        f"Content-Location: https://example.com/a.png\n\n{base64.b64encode(PLOT).decode()}\n---=part--\n"
    )


def opened(name, kind, files):
    """An OpenDocument file or a book: a zip whose first entry says what it is."""
    with zipfile.ZipFile(HERE / name, "w", zipfile.ZIP_DEFLATED) as out:
        def put(path, data, pack=zipfile.ZIP_DEFLATED):
            out.writestr(zipfile.ZipInfo(path, (2026, 1, 2, 9, 30, 0)), data, pack)

        put("mimetype", kind, zipfile.ZIP_STORED)
        for path, data in files.items():
            put(path, data)


def office():
    """OpenDocument, Rich Text, a book and an Excel 97 file."""
    import xlwt

    picture = io.BytesIO()
    drawing(60, 40).save(picture, "PNG")
    names = " ".join(
        f'xmlns:{it}="urn:oasis:names:tc:opendocument:xmlns:{it}:1.0"'
        for it in ("office", "text", "table", "draw", "presentation")
    ) + ' xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:xlink="http://www.w3.org/1999/xlink"'
    manifest = '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"/>'

    def content(body):
        return f'<office:document-content {names}><office:body>{body}</office:body></office:document-content>'

    frame = '<draw:frame draw:name="Front"><draw:image xlink:href="Pictures/front.png"/></draw:frame>'
    kind = "application/vnd.oasis.opendocument."
    opened("plan.odt", kind + "text", {
        "META-INF/manifest.xml": manifest,
        "Pictures/front.png": picture.getvalue(),
        "content.xml": content(
            '<office:text><text:h text:outline-level="1">Plan for München</text:h>'
            '<text:p>Rent<text:s text:c="3"/>first<text:note><text:note-citation>1</text:note-citation>'
            "<text:note-body><text:p>Paid in advance.</text:p></text:note-body></text:note>.<office:annotation>"
            "<dc:creator>Ana</dc:creator><text:p>Is this enough?</text:p></office:annotation></text:p>"
            "<text:list><text:list-item><text:p>Oven</text:p><text:list><text:list-item><text:p>Two trays</text:p>"
            "</text:list-item></text:list></text:list-item></text:list>"
            "<table:table><table:table-row><table:table-cell table:number-columns-spanned=\"2\"><text:p>Costs</text:p>"
            "</table:table-cell><table:covered-table-cell/></table:table-row><table:table-row><table:table-cell>"
            "<text:p>Oven</text:p></table:table-cell><table:table-cell><text:p>1,200</text:p></table:table-cell>"
            f"</table:table-row></table:table><text:p>{frame}</text:p></office:text>"
        ),
    })
    opened("pitch.odp", kind + "presentation", {
        "META-INF/manifest.xml": manifest,
        "Pictures/front.png": picture.getvalue(),
        "content.xml": content(
            "<office:presentation><draw:page><draw:frame><draw:text-box><text:p>A bakery on the corner</text:p>"
            f"</draw:text-box></draw:frame>{frame}<presentation:notes><draw:frame><draw:text-box>"
            "<text:p>Say hello first.</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>"
            "<draw:page><draw:frame><draw:text-box><text:list><text:list-item><text:p>Bread</text:p></text:list-item>"
            "</text:list></draw:text-box></draw:frame></draw:page></office:presentation>"
        ),
    })
    opened("costs.ods", kind + "spreadsheet", {
        "META-INF/manifest.xml": manifest,
        "content.xml": content(
            '<office:spreadsheet><table:table table:name="Costs"><table:table-row><table:table-cell '
            'office:value-type="string"><text:p>Flour</text:p></table:table-cell><table:table-cell '
            'office:value-type="float" office:value="42.5"><text:p>42.50</text:p></table:table-cell></table:table-row>'
            '<table:table-row><table:table-cell office:value-type="string"><text:p>Twice</text:p></table:table-cell>'
            '<table:table-cell table:formula="of:=[.B1]*2" office:value-type="float" office:value="85">'
            "<text:p>85</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet>"
        ),
    })
    (HERE / "note.rtf").write_bytes(
        rb"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Arial;}}{\*\generator Hand;}\pard Gr\'fc\'dfe aus M\u252?nchen"
        rb"\par {\b Open} from\~seven \emdash  every day.\par\trowd\cellx1000\cellx2000\pard\intbl Rye\cell 4.50\cell\row"
        rb"\trowd\cellx1000\cellx2000\pard\intbl Rolls\cell 0.80\cell\row\pard {\pict\pngblip 89504e47}Emoji: \u-10179?\u-8704?\par}"
    )
    page = '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>x</title></head><body>{}</body></html>'
    opened("bread.epub", "application/epub+zip", {
        "META-INF/container.xml": '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
        '<rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>',
        "OPS/book.opf": '<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/">'
        "<metadata><dc:title>The Bread Book</dc:title><dc:creator>Ana Mill</dc:creator><dc:language>en</dc:language>"
        '</metadata><manifest><item id="two" href="text/two.xhtml"/><item id="one" href="text/one%20first.xhtml"/>'
        '<item id="gone" href="text/gone.xhtml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/>'
        '<itemref idref="gone"/></spine></package>',
        "OPS/text/one first.xhtml": page.format("<h1>Flour</h1><p>Start with <b>rye</b>.</p>"
                                                 '<img src="../front.png" alt="A loaf"/>'
                                                 '<img src="https://example.com/spy.png" alt="Not fetched"/>'),
        "OPS/text/two.xhtml": page.format("<p>No heading here.</p><script>alert(1)</script>"),
        "OPS/front.png": picture.getvalue(),
    })
    book = xlwt.Workbook()
    sheet = book.add_sheet("Costs")
    sheet.write(0, 0, "Flour")
    sheet.write(0, 1, 42.5)
    sheet.write(1, 0, "Twice")
    sheet.write(1, 1, xlwt.Formula("B1*2"))
    sheet.write(2, 0, True)
    book.add_sheet("Notes").write(4, 2, "München")
    book.save(str(HERE / "costs.xls"))


def photoshop():
    """A Photoshop file: a packed picture, and a group with a text in it."""
    image = drawing(120, 80)

    def packed(row):
        # Copies of up to 128 bytes, and one run where the row has a single color.
        if len(set(row)) == 1:
            return bytes([257 - len(row), row[0]])
        return bytes([len(row) - 1]) + row

    rows = [packed(plane.tobytes()[y * 120:(y + 1) * 120]) for plane in image.split() for y in range(80)]
    picture = b"\0\1" + b"".join(len(it).to_bytes(2, "big") for it in rows) + b"".join(rows)

    def block(key, data):
        return b"8BIM" + key + len(data).to_bytes(4, "big") + data + b"\0" * (len(data) % 2)

    def words(text):
        return len(text).to_bytes(4, "big") + text.encode("utf-16-be")

    def layer(name, *more, flags=0):
        short = name.encode("ascii", "replace")
        extra = b"\0" * 8 + bytes([len(short)]) + short + b"\0" * (-(len(short) + 1) % 4)
        extra += block(b"luni", words(name)) + b"".join(more)
        head = b"\0" * 16 + b"\0\0" + b"8BIMnorm" + bytes([255, 0, flags, 0])
        return head + len(extra).to_bytes(4, "big") + extra

    group = [(it).to_bytes(4, "big") for it in (3, 1)]
    text = block(b"TySh", b"\0\1head" + b"Txt TEXT" + words("Fresh\rfrom München\0"))
    layers = [
        layer("Background"),
        layer("</Layer group>", block(b"lsct", group[0])),
        layer("Old price", flags=2),
        layer("Title", text),
        layer("Sign für", block(b"lsct", group[1])),
    ]
    layers = len(layers).to_bytes(2, "big") + b"".join(layers)
    layers = len(layers).to_bytes(4, "big") + layers
    head = b"8BPS\0\1" + b"\0" * 6 + b"\0\3" + (80).to_bytes(4, "big") + (120).to_bytes(4, "big") + b"\0\x08\0\3"
    (HERE / "sign.psd").write_bytes(head + b"\0" * 8 + len(layers).to_bytes(4, "big") + layers + picture)


def designs():
    """Sketch, Figma, draw.io and Mermaid."""
    import urllib.parse
    import zlib

    photoshop()
    picture = io.BytesIO()
    drawing(120, 80).save(picture, "PNG")

    def text(words):
        return {"_class": "text", "name": "Text", "attributedString": {"string": words}}

    page = {"_class": "page", "name": "Shop", "layers": [{"_class": "artboard", "name": "Front door", "layers": [
        {"_class": "group", "name": "Sign", "layers": [text("Open from seven"), {**text("Closed"), "isVisible": False}]},
        {"_class": "shapeGroup", "name": "Handle", "layers": [{"_class": "oval", "name": "Path"}]},
    ]}]}
    files = {
        "goods.sketch": {
            "document.json": json.dumps({"pages": [{"_ref": "pages/b"}, {"_ref": "pages/a"}]}),
            "pages/a.json": json.dumps({"_class": "page", "name": "Later", "layers": []}),
            "pages/b.json": json.dumps(page),
            "previews/preview.png": picture.getvalue(),
        },
        "goods.fig": {"canvas.fig": b"fig-kiwi\0\0", "thumbnail.png": picture.getvalue()},
    }
    for name, inside in files.items():
        with zipfile.ZipFile(HERE / name, "w", zipfile.ZIP_DEFLATED) as out:
            for path, data in inside.items():
                out.writestr(zipfile.ZipInfo(path, (2026, 1, 2, 9, 30, 0)), data)

    plain = (
        '<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>'
        '<mxCell id="oven" value="&lt;b&gt;Oven&lt;/b&gt;&lt;br&gt;hot" vertex="1" parent="1"/>'
        '<object id="shelf" label="Shelf für Brot"><mxCell vertex="1" parent="1"/></object>'
        '<mxCell id="tray" value="Tray" vertex="1" parent="shelf"/>'
        '<mxCell id="way" value="rolls" edge="1" parent="1" source="oven" target="shelf"/>'
        '<mxCell id="on" value="every hour" vertex="1" parent="way"/></root></mxGraphModel>'
    )
    pack = zlib.compressobj(9, zlib.DEFLATED, -15)
    packed = pack.compress(urllib.parse.quote(plain, safe="").encode()) + pack.flush()
    (HERE / "bakery.drawio").write_text(
        f'<mxfile><diagram id="a" name="Baking">{base64.b64encode(packed).decode()}</diagram>'
        '<diagram id="b" name="Shop"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>'
        '<mxCell id="2" value="Till" vertex="1" parent="1"/></root></mxGraphModel></diagram></mxfile>\n',
        encoding="utf-8", newline="\n",
    )
    (HERE / "day.mmd").write_text("flowchart LR\n  Oven --> Shelf\n", encoding="utf-8", newline="\n")


def scan():
    """A PDF whose pages are pictures of words, packed the ways scanners do."""
    import zlib

    from PIL import Image, ImageDraw, ImageFont

    def words(text, turn=0):
        image = Image.new("L", (900, 400), 255)
        ImageDraw.Draw(image).multiline_text((60, 80), text, 0, ImageFont.load_default(64), spacing=30)
        return image.rotate(turn, expand=True)

    def jpeg():
        out = io.BytesIO()
        image = words("Rent for the oven\nTwelve hundred")
        image.save(out, "JPEG", quality=40)
        return image.size, "/ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode", out.getvalue()

    def fax():
        out = io.BytesIO()
        image = words("Signed in Hamburg\nby the baker").convert("1", dither=Image.Dither.NONE)
        image.save(out, "TIFF", compression="group4", tiffinfo={278: image.height})
        with Image.open(out) as tiff:
            at, size = tiff.tag_v2[273][0], tiff.tag_v2[279][0]
            turned = tiff.tag_v2[262] == 1
        how = f"/K -1 /Columns {image.width} /Rows {image.height}" + (" /BlackIs1 true" if turned else "")
        data = out.getvalue()[at:at + size]
        return image.size, f"/ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode /DecodeParms << {how} >>", data

    def bits():
        # On its side; the page says how to turn it back.
        image = words("Keys are with Ana", 90).convert("1", dither=Image.Dither.NONE)
        return image.size, "/ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /FlateDecode", zlib.compress(image.tobytes(), 9)

    objects = ["<< /Type /Catalog /Pages 2 0 R >>".encode(), b""]
    pages = []
    for (size, how, data), more in ((jpeg(), ""), (fax(), ""), (bits(), "/Rotate 90")):
        width, height = size
        objects.append(
            f"<< /Type /XObject /Subtype /Image /Width {width} /Height {height} {how} /Length {len(data)} >>\nstream\n".encode()
            + data + b"\nendstream"
        )
        draw = f"q {width // 2} 0 0 {height // 2} 0 0 cm /Im0 Do Q".encode()
        objects.append(f"<< /Length {len(draw)} >>\nstream\n".encode() + draw + b"\nendstream")
        number = len(objects)
        objects.append(
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width // 2} {height // 2}] {more} "
            f"/Contents {number} 0 R /Resources << /XObject << /Im0 {number - 1} 0 R >> >> >>".encode()
        )
        pages.append(f"{len(objects)} 0 R")
    objects[1] = f"<< /Type /Pages /Count {len(pages)} /Kids [{' '.join(pages)}] >>".encode()
    out, places = b"%PDF-1.4\n", []
    for number, data in enumerate(objects, 1):
        places.append(len(out))
        out += f"{number} 0 obj\n".encode() + data + b"\nendobj\n"
    start = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    out += b"".join(f"{at:010} 00000 n \n".encode() for at in places)
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode()
    (HERE / "lease-scan.pdf").write_bytes(out)
    words("Closed on Monday").save(HERE / "sign.png", optimize=True)


if __name__ == "__main__":
    pictures()
    notebook()
    database()
    parquet()
    texts()
    packed()
    office()
    designs()
    scan()
