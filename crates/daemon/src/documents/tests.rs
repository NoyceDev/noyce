//! What comes out of the files in `fixtures/documents`, and that no file does harm.

use super::package::tests::zip;
use super::*;

/// A PDF of two pages.
pub(crate) const BRIEF: &str = r"%PDF-1.4
1 0 obj
<</Type/Catalog/Pages 2 0 R>>
endobj
2 0 obj
<</Type/Pages/Count 2/Kids[5 0 R 7 0 R]>>
endobj
3 0 obj
<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>
endobj
4 0 obj
<</Length 100>>stream
BT /F1 14 Tf 60 700 Td 20 TL (Shop brief) Tj T* (Goal: show delivery cost before checkout.) Tj T* ET
endstream
endobj
5 0 obj
<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 4 0 R>>
endobj
6 0 obj
<</Length 113>>stream
BT /F1 14 Tf 60 700 Td 20 TL (Budget) Tj T* (The budget is 4,250 pounds.) Tj T* (Deadline: 14 February.) Tj T* ET
endstream
endobj
7 0 obj
<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 6 0 R>>
endobj
xref
0 8
0000000000 65535 f 
0000000009 00000 n 
0000000054 00000 n 
0000000111 00000 n 
0000000174 00000 n 
0000000322 00000 n 
0000000434 00000 n 
0000000595 00000 n 
trailer<</Size 8/Root 1 0 R>>
startxref
707
%%EOF";

const FILES: [&str; 17] = [
    "brief.docx",
    "talk.pptx",
    "budget.xlsx",
    "lease.pdf",
    "scan.pdf",
    "bakery.ipynb",
    "prices.csv",
    "wide.tsv",
    "page.html",
    "logo.svg",
    "shop.db",
    "visits.parquet",
    "goods.zip",
    "goods.tar.gz",
    "goods.7z",
    "letter.eml",
    "saved.mht",
];

fn fixture(name: &str) -> PathBuf {
    let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let folder = ["documents", "files"].map(|it| all.join(it).join(name));
    folder.into_iter().find(|it| it.exists()).unwrap()
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(fixture(name)).unwrap()
}

#[test]
fn every_format_says_all_that_is_in_it() {
    for name in FILES {
        let view = View {
            part: None,
            from: 0,
            rows: 6,
            bytes: 100_000,
        };
        let read = words(&fixture(name), name).unwrap().view(view);
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("snapshots");
        insta::with_settings!({snapshot_path => folder}, {
            insta::assert_snapshot!(name, read.text(name));
        });
    }
}

#[test]
fn a_torn_or_changed_file_is_refused_or_read_and_never_a_crash() {
    let folder = tempfile::tempdir().unwrap();
    for name in FILES {
        let whole = bytes(name);
        let file = folder.path().join(name);
        let read = |bytes: &[u8]| {
            std::fs::write(&file, bytes).unwrap();
            words(&file, name)
        };
        // Some 100 of each, so large files do not take minutes.
        for end in (0..whole.len()).step_by(97.max(whole.len() / 100)) {
            let _ = read(&whole[..end]);
        }
        for at in (0..whole.len()).step_by(41.max(whole.len() / 200)) {
            let mut bent = whole.clone();
            bent[at] ^= 0x15;
            let _ = read(&bent);
        }
        let half = read(&whole[..whole.len() / 2]);
        match name.rsplit('.').next() {
            // Text has no end that could be missing, and SQLite reads the pages that are there.
            Some("csv" | "tsv" | "html" | "db" | "eml" | "mht") => {}
            // The files before the end are listed.
            Some("gz") => assert!(
                half.unwrap().notes[0].contains("end of this archive"),
                "{name}"
            ),
            // Half a PDF still has pages, and says that some may be missing.
            Some("pdf") => {
                let notes = half.unwrap().notes;
                assert!(notes[0].contains("end of this file is missing"), "{name}");
            }
            _ => assert_eq!(half.err(), Some(Unreadable::Damaged), "{name}"),
        }
    }
}

#[test]
fn a_file_noyce_cannot_read_says_why() {
    let old = b"\xD0\xCF\x11\xE0 a Word 97 file".to_vec();
    let mut locked = old.clone();
    locked.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    let rels = |target: &str| {
        format!("<a><Relationship Id='a' Type='x/officeDocument' Target='{target}'/></a>")
    };
    let other = zip(&[("a.txt", "words")]);
    let odt = zip(&[("_rels/.rels", &rels("content.xml"))]);
    let deep = "<b>".repeat(5) + &"<tbl><tr><tc>".repeat(10_000);
    let deep = deep + &"</tc></tr></tbl>".repeat(10_000) + &"</b>".repeat(5);
    let deep = format!("<a><body>{deep}</body></a>").replace("<b>", "<sdt>");
    let deep = deep.replace("</b>", "</sdt>");
    let deep = zip(&[("_rels/.rels", &rels("word/d.xml")), ("word/d.xml", &deep)]);
    let bomb = "<!DOCTYPE a [<!ENTITY b 'b'>]><a><body><p>&b;</p></body></a>";
    let bomb = zip(&[("_rels/.rels", &rels("word/d.xml")), ("word/d.xml", bomb)]);
    for (file, why) in [
        (&old, Unreadable::Old),
        (&locked, Unreadable::Locked),
        (&other, Unreadable::Damaged),
        (&odt, Unreadable::Damaged),
        (&bomb, Unreadable::Damaged),
        (&b"just words".to_vec(), Unreadable::Damaged),
        (&Vec::new(), Unreadable::Damaged),
    ] {
        assert_eq!(parse(file, "a.docx").err(), Some(why));
    }
    assert!(!parse(&deep, "a.docx").unwrap().notes.is_empty());
}

#[tokio::test]
async fn an_attachment_gets_its_text_beside_it_without_keys() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("brief.docx");
    let body = "<a><body><p><r><t>password=hunter2hunter2hunter2 key AKIAIOSFODNN7EXAMPLE</t></r></p></body></a>";
    let rels = "<a><Relationship Id='a' Type='x/officeDocument' Target='word/d.xml'/></a>";
    std::fs::write(&path, zip(&[("_rels/.rels", rels), ("word/d.xml", body)])).unwrap();
    assert_eq!(save_made(&path).await, [TEXT_SUFFIX]);
    let saved = folder.path().join("brief.docx.noyce.md");
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(!text.contains("AKIAIOSFODNN7EXAMPLE"), "{text}");
    assert!(text.contains("looks like a password or key"), "{text}");
    // One that cannot be read says so to the agent too.
    std::fs::write(&path, "torn").unwrap();
    assert_eq!(save_made(&path).await, [TEXT_SUFFIX]);
    let text = std::fs::read_to_string(&saved).unwrap();
    assert!(
        text.contains("could not read this file. It is damaged"),
        "{text}"
    );
    // Plain text needs nothing beside it, unless its encoding is one agents trip over.
    let notes = folder.path().join("notes.txt");
    std::fs::write(&notes, "Zo\u{eb}").unwrap();
    assert!(save_made(&notes).await.is_empty());
    std::fs::write(&notes, b"Zo\xeb in M\xfcnchen").unwrap();
    assert_eq!(save_made(&notes).await, [TEXT_SUFFIX]);
    let text = std::fs::read_to_string(folder.path().join("notes.txt.noyce.md")).unwrap();
    assert!(text.contains("windows-1252") && text.ends_with("Zo\u{eb} in M\u{fc}nchen"));
}

/// The colors in the corners of a picture: top left, top right, bottom left.
fn corners(bytes: &[u8]) -> [[u8; 3]; 3] {
    let picture = image::load_from_memory(bytes).unwrap().to_rgb8();
    let (w, h) = (picture.width() - 4, picture.height() - 4);
    [(4, 4), (w, 4), (4, h)].map(|(x, y)| picture.get_pixel(x, y).0)
}

#[tokio::test]
async fn a_picture_agents_cannot_open_gets_a_copy_the_right_way_up() {
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 30);
    let folder = tempfile::tempdir().unwrap();
    let copy = |name: &'static str| {
        let path = folder.path().join(name);
        std::fs::copy(fixture(name), &path).unwrap();
        async move { made(&path, name).await }
    };
    for name in ["photo.tiff", "photo.bmp", "turned.jpg"] {
        eprintln!(
            "{name} {:?}",
            pictures::made(&bytes(name), name, true).map(|it| it.len())
        );
        let made = copy(name).await;
        assert_eq!((made.len(), made[0].0), (1, ".noyce.png"), "{name}");
        let [red, blue, green] = corners(&made[0].1);
        assert!(near(red, [0xc0, 0x39, 0x2b]), "{name} {red:?}");
        assert!(near(blue, [0x28, 0x74, 0xa6]), "{name} {blue:?}");
        assert!(near(green, [0x1e, 0x84, 0x49]), "{name} {green:?}");
    }
    assert_eq!(copy("icon.ico").await[0].0, ".noyce.png");
    let drawing = copy("logo.svg").await;
    assert_eq!(
        drawing.iter().map(|it| it.0).collect::<Vec<_>>(),
        [".noyce.png", TEXT_SUFFIX]
    );
    let drawn = image::load_from_memory(&drawing[0].1).unwrap();
    assert_eq!((drawn.width(), drawn.height()), (1024, 512));
    // One that agents open as it is gets none, and a very large one a smaller one.
    let png = folder.path().join("a.png");
    image::RgbImage::new(300, 20).save(&png).unwrap();
    assert!(made(&png, "a.png").await.is_empty());
    image::RgbImage::new(5000, 50).save(&png).unwrap();
    let small = image::load_from_memory(&made(&png, "a.png").await[0].1).unwrap();
    assert_eq!((small.width(), small.height()), (2048, 20));
}

/// Where the system or an installed tool opens them; elsewhere the person and the agent hear why.
#[tokio::test]
async fn a_photo_from_a_phone_is_opened_or_says_what_to_install() {
    for name in ["photo.heic", "photo.avif"] {
        let made = made(&fixture(name), name).await;
        let shown = reply(&fixture(name), &json!({"picture": ""})).await;
        assert_eq!(made.len(), 1, "{name}");
        if made[0].0 == TEXT_SUFFIX {
            let text = String::from_utf8_lossy(&made[0].1);
            assert!(
                text.contains("Nothing on this computer opens HEIC"),
                "{text}"
            );
            assert_eq!(shown["type"], "error");
        } else {
            let [red, ..] = corners(&made[0].1);
            assert!(red[0] > 150 && red[1] < 90, "{name} {red:?}");
            assert!(
                shown["picture"]
                    .as_str()
                    .unwrap()
                    .starts_with("data:image/png")
            );
        }
    }
}

#[tokio::test]
async fn an_svg_names_no_file_and_no_bomb() {
    let page = "<svg xmlns='http://www.w3.org/2000/svg' width='1e9' height='1e9'><rect width='9' height='9'/></svg>";
    let drawn = pictures::made(page.as_bytes(), "a.svg", false);
    assert!(drawn.is_ok_and(|it| it.len() < 100_000));
    assert!(pictures::made(b"<svg", "a.svg", false).is_err());
    let entities = "<!DOCTYPE svg [<!ENTITY a 'aaaaaaaaaa'><!ENTITY b '&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;'><!ENTITY c '&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;'><!ENTITY d '&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;'><!ENTITY e '&d;&d;&d;&d;&d;&d;&d;&d;&d;&d;'>]><svg xmlns='http://www.w3.org/2000/svg'><text>&e;&e;&e;&e;&e;</text></svg>";
    let text = pictures::words(entities.as_bytes()).map(|it| it.text("a").len());
    assert!(text.is_err() || text.is_ok_and(|it| it < 1_000_000));
}

#[tokio::test]
async fn the_console_gets_a_piece_at_a_time_and_the_pictures() {
    let ask = |name: &str, request: Value| {
        let file = fixture(name);
        async move { reply(&file, &request).await }
    };
    let first = ask("budget.xlsx", json!({})).await;
    let visits = &first["document"]["parts"][1];
    assert_eq!(
        (visits["grid"].as_array().unwrap().len(), &visits["total"]),
        (200, &json!(450))
    );
    let rest = ask("budget.xlsx", json!({"part": 1, "from": 400})).await;
    let visits = &rest["document"]["parts"][1];
    assert_eq!(
        (visits["grid"].as_array().unwrap().len(), &visits["from"]),
        (50, &json!(400))
    );
    let shown = ask("bakery.ipynb", json!({"picture": "cell-3-output-1.png"})).await;
    let data = shown["picture"].as_str().unwrap_or_default();
    assert!(data.starts_with("data:image/png;base64,iVBOR"), "{shown}");
    let found = ask("prices.csv", json!({"text": true, "find": "sohn"})).await;
    assert_eq!(found["window"]["lines"][0][0], 3, "{found}");
    let shown = ask("talk.pptx", json!({"picture": "ppt/media/image1.png"})).await;
    let data = shown["picture"].as_str().unwrap_or_default();
    assert!(data.starts_with("data:image/png;base64,iVBOR"), "{shown}");
    for entry in [
        "ppt/presentation.xml",
        "ppt/media/gone.png",
        "../../../etc/passwd",
    ] {
        let refused = ask("talk.pptx", json!({"picture": entry})).await;
        assert_eq!(refused["type"], "error", "{entry}");
    }
}

fn within(name: &str, path: &[&str], piece: Piece<'_>) -> Result<Vec<u8>, Unreadable> {
    let path: Vec<_> = path.iter().map(|it| (*it).to_owned()).collect();
    extract(&fixture(name), &path, piece)
}

/// What a file inside a file says, or why not.
fn said(name: &str, path: &[&str]) -> String {
    let words = within(name, path, Piece::Words).unwrap();
    let words: Result<Document, String> = serde_json::from_slice(&words).unwrap();
    words.map_or_else(|why| why, |it| it.text("inside"))
}

#[test]
fn one_file_in_an_archive_is_opened_and_none_is_written_anywhere() {
    for archive in ["goods.zip", "goods.tar.gz", "goods.7z"] {
        assert!(
            said(archive, &["docs/brief.docx"]).contains("Opening"),
            "{archive}"
        );
        assert!(
            said(archive, &["docs/notes.md"]).contains("Buy **flour**."),
            "{archive}"
        );
        assert!(
            said(archive, &["shop.db"]).contains("daily visits"),
            "{archive}"
        );
        assert!(
            said(archive, &["blob.bin"]).contains(
                "| SHA-256 | 785b0751fc2c53dc14a4ce3d800e69ef9ce1009eb327ccf458afe09c242c26c9 |"
            ),
            "{archive}"
        );
        let photo = within(archive, &["photo.bmp"], Piece::Shown).unwrap();
        assert_eq!(corners(&photo).len(), 3, "{archive}");
        assert!(within(archive, &["not there"], Piece::Words).is_err());
    }
    // Its name is only a name.
    for archive in ["goods.zip", "goods.tar.gz"] {
        assert!(said(archive, &["../../escape.txt"]).contains("stays in the archive"));
    }
    let long = format!("a/{}end.txt", "very-long-folder-name/".repeat(6));
    assert!(said("goods.tar.gz", &[&long]).contains("found"));
    let deep = ["a"; DEEPEST + 1];
    assert_eq!(
        within("goods.zip", &deep, Piece::Words).err(),
        Some(Unreadable::TooLarge)
    );
}

/// 200 MB of zeros in 200 KB, and in an archive inside an archive.
#[test]
fn a_bomb_is_listed_and_not_unpacked() {
    use std::io::Write as _;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    for _ in 0..200 {
        gzip.write_all(&vec![0; 1024 * 1024]).unwrap();
    }
    let gzip = gzip.finish().unwrap();
    let listed = parse(&gzip, "zeros.gz").unwrap().text("a");
    assert!(listed.contains("- File: zeros (209 MB)"), "{listed}");
    assert_eq!(
        inside(&gzip, "zeros.gz", "zeros").err(),
        Some(Unreadable::TooLarge)
    );
}

#[tokio::test]
async fn an_email_comes_with_the_words_of_its_files() {
    let made = made(&fixture("letter.eml"), "letter.eml").await;
    let text = String::from_utf8_lossy(&made[0].1);
    for words in [
        "Bread for M\u{fc}nchen",
        "Ana Mill <ana@example.com>",
        "D\u{fc}sseldorf",
        "[inserted by Ana: 10 March]",
        "How much is the rye?",
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    let shown = reply(&fixture("letter.eml"), &json!({"picture": "1"})).await;
    assert!(
        shown["picture"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png"),
        "{shown}"
    );
    let answer = reply(&fixture("letter.eml"), &json!({"inside": ["4"]})).await;
    assert!(
        answer.to_string().contains("How much is the rye?"),
        "{answer}"
    );
}

/// An Outlook message; nothing here writes one but Outlook, so it is put together from streams.
fn outlook() -> Vec<u8> {
    use std::io::Write as _;
    let mut file = cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).unwrap();
    let wide = |it: &str| -> Vec<u8> { it.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let mut head = vec![0; 32];
    head.extend([0x40, 0, 0x39, 0, 6, 0, 0, 0]);
    head.extend(((1_767_342_600_i64 + 11_644_473_600) * 10_000_000).to_le_bytes());
    file.create_storage("/__attach_version1.0_#00000000")
        .unwrap();
    for (name, bytes) in [
        ("/__properties_version1.0", head),
        ("/__substg1.0_0037001F", wide("Rye order")),
        ("/__substg1.0_0C1A001F", wide("Zo\u{eb}")),
        ("/__substg1.0_5D01001F", wide("zoe@example.com")),
        ("/__substg1.0_0E04001F", wide("Ben")),
        ("/__substg1.0_1000001F", wide("Two loaves.\r\n\r\nThanks")),
        (
            "/__attach_version1.0_#00000000/__substg1.0_3707001F",
            wide("notes.md"),
        ),
        (
            "/__attach_version1.0_#00000000/__substg1.0_37010102",
            b"# Dark".to_vec(),
        ),
    ] {
        file.create_stream(name).unwrap().write_all(&bytes).unwrap();
    }
    file.flush().unwrap();
    file.into_inner().into_inner()
}

#[test]
fn an_outlook_message_is_an_email() {
    let bytes = outlook();
    let text = parse(&bytes, "order.msg").unwrap().text("order.msg");
    for words in [
        "Subject: Rye order",
        "Zo\u{eb} <zoe@example.com>",
        "To: Ben",
        "2026-01-02T08:30:00Z",
        "Two loaves.\n\nThanks",
        "- File: notes.md (6 bytes)",
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    assert_eq!(
        inside(&bytes, "order.msg", "1").unwrap(),
        (b"# Dark".to_vec(), "notes.md".to_owned())
    );
    for end in (0..bytes.len()).step_by(61) {
        let _ = parse(&bytes[..end], "order.msg");
        let mut bent = bytes.clone();
        bent[end] ^= 0x15;
        let _ = parse(&bent, "order.msg");
    }
}

#[tokio::test]
async fn a_file_of_any_kind_says_what_it_is() {
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes, kind) in [
        ("setup.exe", &b"MZ\x90\0\x03\0"[..], "Program for Windows"),
        ("what", &b"\0\x01\x02\xff"[..], "Not known"),
    ] {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(save_made(&path).await, [TEXT_SUFFIX]);
        let text =
            std::fs::read_to_string(folder.path().join(format!("{name}{TEXT_SUFFIX}"))).unwrap();
        assert!(text.contains(kind) && text.contains("SHA-256"), "{text}");
    }
}
