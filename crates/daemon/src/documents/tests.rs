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

const FILES: [&str; 5] = [
    "brief.docx",
    "talk.pptx",
    "budget.xlsx",
    "lease.pdf",
    "scan.pdf",
];

fn fixture(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/documents");
    folder.join(name)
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
        let read = parse(&bytes(name)).unwrap().view(view);
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("snapshots");
        insta::with_settings!({snapshot_path => folder}, {
            insta::assert_snapshot!(name, read.text(name));
        });
    }
}

#[test]
fn a_torn_or_changed_file_is_refused_or_read_and_never_a_crash() {
    for name in FILES {
        let whole = bytes(name);
        for end in (0..whole.len()).step_by(97) {
            let _ = parse(&whole[..end]);
        }
        for at in (0..whole.len()).step_by(41) {
            let mut bent = whole.clone();
            bent[at] ^= 0x15;
            let _ = parse(&bent);
        }
        // Half a PDF still has pages, and says that some may be missing.
        match parse(&whole[..whole.len() / 2]) {
            Ok(it) => assert!(
                it.notes[0].contains("end of this file is missing"),
                "{name}"
            ),
            Err(why) => assert_eq!(why, Unreadable::Damaged, "{name}"),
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
        (&other, Unreadable::Unknown),
        (&odt, Unreadable::Unknown),
        (&bomb, Unreadable::Damaged),
        (&b"just words".to_vec(), Unreadable::Damaged),
        (&Vec::new(), Unreadable::Damaged),
    ] {
        assert_eq!(parse(file).err(), Some(why));
    }
    assert!(!parse(&deep).unwrap().notes.is_empty());
}

#[tokio::test]
async fn an_attachment_gets_its_text_beside_it_without_keys() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("brief.docx");
    let body = "<a><body><p><r><t>password=hunter2hunter2hunter2 key AKIAIOSFODNN7EXAMPLE</t></r></p></body></a>";
    let rels = "<a><Relationship Id='a' Type='x/officeDocument' Target='word/d.xml'/></a>";
    std::fs::write(&path, zip(&[("_rels/.rels", rels), ("word/d.xml", body)])).unwrap();
    assert!(save_text(&path).await);
    let text = std::fs::read_to_string(folder.path().join("brief.docx.noyce.md")).unwrap();
    assert!(!text.contains("AKIAIOSFODNN7EXAMPLE"), "{text}");
    assert!(text.contains("looks like a password or key"), "{text}");
    // One that cannot be read says so to the agent too.
    std::fs::write(&path, "torn").unwrap();
    assert!(save_text(&path).await);
    let text = std::fs::read_to_string(text_path(&path)).unwrap();
    assert!(
        text.contains("could not read this file. It is damaged"),
        "{text}"
    );
    assert!(!save_text(&folder.path().join("notes.txt")).await);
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
