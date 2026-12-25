use super::*;

#[test]
fn times_are_written_and_read_the_same_way() {
    for (at, text) in [
        (0, "0:00.00"),
        (1250, "0:01.25"),
        (61_005, "1:01.005"),
        (3_723_500, "1:02:03.50"),
    ] {
        assert_eq!(clock(at), text);
        assert_eq!(moment(text), Some(at));
    }
    assert_eq!(moment("81.5"), Some(81_500));
    assert_eq!(moment("00:01:02,500"), Some(62_500));
    for bad in ["", "x", "1:2:3:4", "-1", "1e9", "1:x", ":", "NaN", "inf"] {
        assert_eq!(moment(bad), None, "{bad}");
    }
}

#[test]
fn a_file_is_what_ffprobe_says_and_a_song_cover_is_no_video() {
    let info = probe(br#"{"streams":[
        {"codec_type":"audio","codec_name":"aac"},
        {"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"30000/1001","side_data_list":[{"rotation":-90}]},
        {"codec_type":"subtitle","codec_name":"dvd_subtitle"},{"codec_type":"subtitle","codec_name":"mov_text"}],
        "format":{"duration":"12.480000","start_time":"0.021"}}"#).unwrap();
    let picture = info.picture.clone().unwrap();
    assert_eq!((picture.width, picture.height), (1080, 1920));
    assert_eq!((info.duration, info.subtitles), (12_480, Some(1)));
    let song = probe(br#"{"streams":[{"codec_type":"video","codec_name":"mjpeg","width":9,"height":9,"disposition":{"attached_pic":1}},
        {"codec_type":"audio","codec_name":"mp3"}],"format":{}}"#).unwrap();
    assert!(song.picture.is_none() && song.sound.is_some() && song.duration == 0);
    for bad in [&b"{"[..], b"{}", br#"{"streams":[]}"#] {
        assert_eq!(probe(bad), None);
    }
}

#[test]
fn a_short_clip_gets_four_frames_a_second_and_a_long_one_fewer() {
    let plan = |length| Plan::new((1920, 1080), 0, length, None);
    assert_eq!((plan(5000).every, plan(5000).frames), (250, 20));
    assert_eq!(plan(120_000).every, 1000);
    for length in [0, 1, 36_000, 36_001, 3_600_000, LONGEST] {
        for size in [(1920, 1080), (1080, 1920), (100, 9000), (9000, 100), (1, 1)] {
            let plan = Plan::new(size, 0, length, None);
            let (wide, high, _) = plan.draw(0, &vec![0; plan.frame_bytes()]);
            assert!(
                wide <= 1536 && high <= 1600,
                "{size:?} {length} {wide}x{high}"
            );
            assert!(plan.frames >= 1 && plan.frames.div_ceil(plan.on_sheet()) <= 6);
            assert!(u64::from(plan.frames) * plan.every >= length, "{plan:?}");
        }
    }
    let close = Plan::new((1920, 1080), 1000, 2000, Some(100));
    assert_eq!(
        (close.every, close.frames, close.span(0)),
        (100, 20, (1000, 2900))
    );
}

#[test]
fn a_sheet_has_every_frame_in_its_place_with_its_time() {
    let plan = Plan::new((160, 90), 0, 1500, None);
    let mut frames = Vec::new();
    for shade in 0..6 {
        frames.extend(vec![shade * 40; plan.frame_bytes()]);
    }
    let (wide, high, pixels) = plan.draw(0, &frames);
    assert_eq!((wide, high), (4 * 384, 2 * 238));
    let at = |x: u32, y: u32| pixels[((y * wide + x) * 3) as usize];
    assert_eq!((at(5, 100), at(400, 100), at(400, 238 + 100)), (0, 40, 200));
    // The empty place after the last frame, and white dots in the line above the second.
    assert_eq!(at(3 * 384, 238 + 100), 24);
    assert!((384..500).any(|x| (0..22).any(|y| at(x, y) == 240)));
}

#[test]
fn subtitles_are_read_from_srt_and_webvtt() {
    let srt = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i>\r\nthere\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\na < b &amp; c\r\n";
    let read = cues(srt);
    assert_eq!(read.len(), 2);
    assert_eq!(
        (read[0].from, read[0].to, read[0].text.as_str()),
        (1000, 2500, "Hello there")
    );
    assert_eq!(read[1].text, "a < b & c");
    let vtt = "WEBVTT\n\nNOTE a comment\n\nintro\n00:01.000 --> 00:02.000 align:start\n<v Ana>Hi\n\n00:bad --> 00:03\nlost\n";
    let read = cues(vtt);
    assert_eq!((read.len(), read[0].text.as_str()), (1, "Hi"));
    assert!(cues("just words\n\nand more").is_empty());
}

/// A dark page with a grey bar at `y`, and what `draw` puts on it.
fn page(y: usize, draw: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut out = vec![20; 160 * 90];
    for row in 0..12 {
        for x in 20..(60 + row * 5) {
            out[(y + row) * 160 + x] = if (x + row) % 7 < 3 { 220 } else { 90 };
        }
    }
    draw(&mut out);
    out
}

fn found(frames: &[(usize, Vec<u8>)]) -> Vec<Change> {
    let mut watch = Watch::new((1600, 900), 0, 20.0);
    for (count, frame) in frames {
        for _ in 0..*count {
            watch.push(frame);
        }
    }
    watch.finish().0
}

#[test]
fn a_flash_a_jump_a_loader_and_a_new_picture_are_told_apart() {
    let plain = page(10, |_| {});
    let boxed = |shade: u8| {
        page(10, move |it| {
            for y in 50..70 {
                it[y * 160 + 30..y * 160 + 90].fill(shade);
            }
        })
    };
    let one = |frames: &[(usize, Vec<u8>)]| {
        let found = found(frames);
        assert_eq!(found.len(), 1, "{found:?}");
        found[0].clone()
    };
    // One white frame, 0.5 seconds in.
    let flash = one(&[
        (10, plain.clone()),
        (1, vec![255; 160 * 90]),
        (20, plain.clone()),
    ]);
    assert_eq!(
        (flash.what, flash.from, flash.to),
        (ChangeKind::Flash, 500, 550)
    );
    // Something that is there for half a second.
    let popup = one(&[(10, plain.clone()), (10, boxed(200)), (20, plain.clone())]);
    assert_eq!(
        (popup.what, popup.from, popup.to),
        (ChangeKind::Flash, 500, 1000)
    );
    assert_eq!(popup.area, [300, 500, 900, 700]);
    let shift = one(&[(10, plain.clone()), (20, page(16, |_| {}))]);
    assert_eq!(shift.what, ChangeKind::Shift { by: 60 });
    let up = one(&[(10, page(16, |_| {})), (20, plain.clone())]);
    assert_eq!(up.what, ChangeKind::Shift { by: -60 });
    let part = one(&[(10, plain.clone()), (20, boxed(200))]);
    assert_eq!((part.what, part.from), (ChangeKind::Part, 500));
    let blank = one(&[
        (10, plain.clone()),
        (3, vec![250; 160 * 90]),
        (20, boxed(90)),
    ]);
    assert_eq!(
        (blank.what, blank.from, blank.to),
        (ChangeKind::Blank, 500, 650)
    );
    let other: Vec<u8> = (0..160 * 90)
        .map(|it| if it / 160 / 9 % 2 == 0 { 200 } else { 60 })
        .collect();
    assert_eq!(
        one(&[(10, plain.clone()), (20, other)]).what,
        ChangeKind::Scene
    );
    // A skeleton that gets lighter and darker, slower than one frame shows.
    let mut frames = vec![(10, plain.clone())];
    for _ in 0..6 {
        for shade in [60, 75, 90, 105, 120, 105, 90, 75] {
            frames.push((1, boxed(shade)));
        }
    }
    frames.push((20, boxed(60)));
    let found = found(&frames);
    let last = found.last().unwrap();
    assert!(
        matches!(last.what, ChangeKind::Pulse | ChangeKind::Motion) && last.to - last.from > 1500,
        "{found:?}"
    );
    assert!(self::found(&[(50, plain)]).is_empty());
}

#[test]
fn odd_frames_do_no_harm() {
    let mut watch = Watch::new((0, 0), 0, 0.0);
    watch.push(&[1, 2, 3]);
    assert_eq!(watch.length(), 0);
    assert!(watch.finish().0.is_empty());
}

#[test]
fn an_agent_is_told_what_is_where_and_what_is_missing() {
    let info = Info {
        duration: 2000,
        picture: Some(Picture {
            width: 640,
            height: 360,
            rate: 29.97,
            codec: "h264".into(),
        }),
        sound: Some("aac".into()),
        ..Info::default()
    };
    let media = Media {
        plan: Some(Plan::new((640, 360), 0, 2000, None)),
        changes: vec![Change {
            from: 500,
            to: 500,
            what: ChangeKind::Shift { by: 40 },
            share: 12,
            area: [0, 100, 640, 300],
        }],
        words: Some(Words::Model("base".into())),
        cues: vec![Cue {
            from: 0,
            to: 1500,
            text: "The button jumps.".into(),
        }],
        missing: vec![Missing {
            text: "ffmpeg is missing.".into(),
            commands: vec!["brew install ffmpeg".into()],
        }],
        info: Some(info),
        ..Media::default()
    };
    let text = media.text(
        "clip.mp4",
        "/a/clip.mp4",
        &["/a/clip.mp4.sheet-1.jpg".into()],
        Some("noyce media"),
    );
    for part in [
        "- Length: 0:02.00",
        "640 x 360 pixels",
        "8 frames, one every 0.25 seconds, on 1 sheet",
        "- 0:00.00 to 0:01.75: /a/clip.mp4.sheet-1.jpg",
        "noyce media frame \"/a/clip.mp4\" 0:01.25",
        "content moves down by about 40 pixels",
        "speech model (base). It may contain mistakes",
        "- 0:00.00 to 0:01.50: The button jumps.",
        "    brew install ffmpeg",
    ] {
        assert!(text.contains(part), "{part}\n{text}");
    }
    assert!(
        !media
            .text("clip.mp4", "/a", &[], None)
            .contains("noyce media")
    );
}
