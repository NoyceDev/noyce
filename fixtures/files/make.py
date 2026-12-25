"""Writes the files beside it. Nothing in them comes from a real file.

    uv run --with pyarrow --with pillow --with pillow-heif python make.py

crates/daemon/src/documents/tests.rs says what has to come out of each, and
web/e2e/files.spec.ts attaches and opens them.
"""

import base64
import io
import json
import sqlite3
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


if __name__ == "__main__":
    pictures()
    notebook()
    database()
    parquet()
    texts()
