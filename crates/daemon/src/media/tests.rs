//! Reading real files with the real `ffmpeg`. Those tests are ignored where it may be missing;
//! CI runs them on Linux with `--include-ignored`.

use super::*;
use std::time::Duration;

/// Two seconds: blue, then red, with a tone.
const TWO_COLOURS: [&str; 10] = [
    "-f",
    "lavfi",
    "-i",
    "color=blue:s=320x240:r=10:d=1[a];color=red:s=320x240:r=10:d=1[b];[a][b]concat",
    "-f",
    "lavfi",
    "-i",
    "sine=440:d=2",
    "-pix_fmt",
    "yuv420p",
];

fn make(folder: &Path, name: &str, args: &[&str]) -> PathBuf {
    let path = folder.join(name);
    let ffmpeg = noyce_platform::media_tools::ffmpeg("ffmpeg").expect("ffmpeg is installed");
    let done = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-nostdin", "-y"])
        .args(args)
        .arg(&path)
        .output()
        .unwrap();
    assert!(done.status.success(), "{name}: {done:?}");
    path
}

async fn finished(job: &Job) -> Value {
    for _ in 0..600 {
        if job.view()["reading"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let view = job.view();
    assert!(view["reading"].is_null(), "still reading: {view}");
    view
}

fn job(file: &Path) -> Arc<Job> {
    known(&key(file)).expect("it is read")
}

#[tokio::test]
#[ignore = "needs ffmpeg"]
async fn an_attached_recording_gets_sheets_changes_and_the_words_of_its_subtitles() {
    let folder = tempfile::tempdir().unwrap();
    let file = make(folder.path(), "0123456789ab-clip.mp4", &TWO_COLOURS);
    let words = "1\n00:00:00,500 --> 00:00:01,500\nthe key is sk-ant-api03-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n";
    std::fs::write(folder.path().join("ba9876543210-clip.srt"), words).unwrap();
    let shown = file.display().to_string();
    assert!(attach(&file, &shown).await);
    let text = || std::fs::read_to_string(beside(&file, TEXT_SUFFIX)).unwrap();
    assert!(text().contains(WAIT) || text().contains("sheet-1"));

    let view = finished(&job(&file)).await;
    assert_eq!(view["media"]["info"]["picture"]["width"], 320, "{view}");
    let changes = view["media"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{view}");
    let at = changes[0]["from"].as_u64().unwrap();
    assert!((900..=1100).contains(&at), "{view}");

    let text = text();
    assert!(text.contains("0123456789ab-clip.mp4.sheet-1.jpg"), "{text}");
    assert!(text.contains("the key is"), "{text}");
    assert!(!text.contains("sk-ant-api03"), "{text}");
    assert!(text.contains(" frame \""), "{text}");
    let sheet = std::fs::read(beside(&file, ".sheet-1.jpg")).unwrap();
    assert!(sheet.starts_with(&[0xff, 0xd8]));

    // The console gets the exact frame, a sheet, the text and the file itself.
    let job = job(&file);
    let frame = answer(&job, &json!({"frame": 1500})).await;
    assert!(
        frame["picture"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg")
    );
    assert_eq!(frame["at"], 1500, "{frame:.200}");
    assert!(answer(&job, &json!({"sheet": 0})).await["picture"].is_string());
    assert_eq!(answer(&job, &json!({"sheet": 9})).await["type"], "error");
    assert!(answer(&job, &json!({"from": 0})).await["data"].is_string());
    let said = answer(&job, &json!({"text": true})).await;
    assert!(!said["text"].as_str().unwrap().contains("sk-ant-api03"));
}

#[tokio::test]
#[ignore = "needs ffmpeg"]
async fn every_format_is_read() {
    let folder = tempfile::tempdir().unwrap();
    for name in ["a.mp4", "a.mov", "a.webm", "a.mkv", "a.avi"] {
        let file = make(folder.path(), name, &TWO_COLOURS);
        let (media, sheets) = look(&file, &|_, _| {}).await.unwrap();
        let info = media.info.unwrap();
        assert_eq!(sheets.len(), 1, "{name}");
        assert!((1900..=2200).contains(&info.duration), "{name}: {info:?}");
        assert_eq!(media.changes.len(), 1, "{name}: {:?}", media.changes);
        let (png, _) = tools::frame(&file, 1200, true).await.unwrap();
        assert!(png.starts_with(b"\x89PNG"), "{name}");
    }
    for name in ["a.mp3", "a.wav", "a.m4a", "a.ogg", "a.flac"] {
        let file = make(folder.path(), name, &TWO_COLOURS[4..8]);
        let (media, sheets) = look(&file, &|_, _| {}).await.unwrap();
        let info = media.info.unwrap();
        assert!(info.picture.is_none() && info.sound.is_some(), "{name}");
        assert!(sheets.is_empty(), "{name}");
    }
}

#[tokio::test]
#[ignore = "needs ffmpeg"]
async fn a_recording_without_a_length_is_read_and_one_long_still_frame_is_found() {
    let folder = tempfile::tempdir().unwrap();
    // Written to a pipe, as a browser does, so nothing says how long it is.
    let live = [&TWO_COLOURS[..], &["-live", "1"]].concat();
    let file = make(folder.path(), "live.webm", &live);
    let info = tools::probe(&file).await.unwrap();
    assert!((1900..=2200).contains(&info.duration), "{info:?}");

    // Two frames: one from the start, one from 3 seconds on.
    let still = [
        "-f",
        "lavfi",
        "-i",
        "color=blue:s=160x120:r=1/3:d=6",
        "-vf",
        "hue=h='90*n'",
    ];
    let file = make(folder.path(), "still.mkv", &still);
    let (_, drawn) = tools::frame(&file, 2500, true).await.unwrap();
    assert_eq!(drawn, 0);
    let (_, drawn) = tools::frame(&file, 5000, true).await.unwrap();
    assert_eq!(drawn, 3000);
}

#[tokio::test]
#[ignore = "needs ffmpeg"]
async fn a_look_closer_saves_sheets_of_that_part() {
    let folder = tempfile::tempdir().unwrap();
    let file = make(folder.path(), "clip.mp4", &TWO_COLOURS);
    let out = folder.path().join("out");
    let said = save_look(&file, (800, Some(1200)), Some(100), Some(&out));
    let said = said.await.unwrap();
    assert!(said.contains("0:00.8"), "{said}");
    assert!(said.contains("What changes"), "{said}");
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);
    let nothing = save_look(&file, (9000, None), None, Some(&out)).await;
    assert!(nothing.unwrap_err().contains("0:02"));
}

#[tokio::test]
#[ignore = "needs ffmpeg"]
async fn a_damaged_file_and_one_that_names_others_are_refused_in_plain_words() {
    let folder = tempfile::tempdir().unwrap();
    make(folder.path(), "secret.mp4", &TWO_COLOURS);
    let list = "#EXTM3U\n#EXT-X-TARGETDURATION:2\n#EXTINF:2,\nsecret.mp4\n#EXT-X-ENDLIST\n";
    let concat = "ffconcat version 1.0\nfile secret.mp4\n";
    for (name, text) in [("a.mp4", "not a video"), ("b.mp4", list), ("c.mkv", concat)] {
        let file = folder.path().join(name);
        std::fs::write(&file, text).unwrap();
        let shown = file.display().to_string();
        assert!(attach(&file, &shown).await);
        let view = finished(&job(&file)).await;
        assert!(
            view["failed"].as_str().unwrap().contains("damaged"),
            "{view}"
        );
        let text = std::fs::read_to_string(beside(&file, TEXT_SUFFIX)).unwrap();
        assert!(text.contains("could not read this file"), "{text}");
    }
}

#[tokio::test]
#[ignore = "needs ffmpeg"]
async fn reading_can_be_stopped_and_started_again() {
    let folder = tempfile::tempdir().unwrap();
    let long = ["-f", "lavfi", "-i", "testsrc=s=1280x720:r=30:d=60"];
    let file = make(folder.path(), "long.mp4", &long);
    let shown = file.display().to_string();
    let view = reply(&file, &shown, &json!({})).await;
    assert!(view["reading"].is_object(), "{view}");
    let view = reply(&file, &shown, &json!({"stop": true})).await;
    assert!(view["reading"].is_null(), "{view}");
    assert!(
        view["failed"].as_str().unwrap().contains("You stopped it"),
        "{view}"
    );
    let view = reply(&file, &shown, &json!({"again": true})).await;
    assert!(view["reading"].is_object(), "{view}");
    reply(&file, &shown, &json!({"stop": true})).await;
}

#[test]
fn subtitles_with_the_same_name_are_found() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    std::fs::write(at("other.srt"), "x").unwrap();
    std::fs::write(at("clip2.srt"), "x").unwrap();
    assert_eq!(subtitles_beside(&at("clip.mp4")), None);
    std::fs::write(at("Clip.en.VTT"), "words").unwrap();
    let found = Some(("Clip.en.VTT".to_owned(), "words".to_owned()));
    assert_eq!(subtitles_beside(&at("clip.mp4")), found);
    assert_eq!(subtitles_beside(&at("0123456789ab-clip.mp4")), found);
}
