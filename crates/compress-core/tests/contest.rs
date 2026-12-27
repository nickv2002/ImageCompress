//! Automatic JPEG reports what both encoders made (`JobEvent::Finished::contest`), and either result can be made again.
use compress_core::convert::{decode_any, Fmt};
use compress_core::events::{Contest, Entry};
use compress_core::options::{Format, JpegEncoder, Metadata, Options, Originals, ReplaceIf, Subsampling};
use compress_core::{run, JobEvent};
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Mutex};

fn fixture(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(p)
}

fn auto(target: f32) -> Options {
    Options { format: Format::Jpeg, target_quality: Some(target), jpeg_encoder: JpegEncoder::Auto, replace_if: ReplaceIf::Always, originals: Originals::Keep, ..Default::default() }
}

fn compress(src: &Path, o: &Options) -> (Vec<u8>, Option<Contest>) {
    let d = tempfile::tempdir().unwrap();
    let got = Mutex::new(None);
    let o = Options { destination: d.path().to_string_lossy().into(), ..o.clone() };
    run(&[src.into()], &o, &AtomicBool::new(false), &|e| match e {
        JobEvent::Finished { output, contest, .. } => *got.lock().unwrap() = Some((std::fs::read(output).unwrap(), contest)),
        JobEvent::Failed { error, .. } => panic!("{error}"),
        _ => {}
    });
    got.into_inner().unwrap().expect("a result")
}

/// What the app does to show the other picture: a fixed-quality encode with an entry's settings.
fn again(src: &Path, o: &Options, e: &Entry) -> Vec<u8> {
    let o = Options { target_quality: None, jpeg_encoder: e.encoder, jpeg_quality: Some(e.quality), jpeg_subsampling: e.subsampling, ..o.clone() };
    compress(src, &o).0
}

#[test]
fn either_result_can_be_made_again_from_its_entry() {
    for (name, target, metadata) in [
        ("png/flat_illustration.png", 70.0, Metadata::All),
        ("png/rgba_photo.png", 88.0, Metadata::All),
        ("jpeg/baseline.jpg", 60.0, Metadata::None),
        ("jpeg/exif_gps_orient6.jpg", 80.0, Metadata::All),
        ("jpeg/exif_gps_orient6.jpg", 80.0, Metadata::ExifNoGps),
        ("jpeg/display_p3.jpg", 75.0, Metadata::All),
        ("jpeg/display_p3.jpg", 75.0, Metadata::Icc),
        ("modern/photo.webp", 75.0, Metadata::All),
    ] {
        let src = fixture(name);
        let o = Options { metadata, ..auto(target) };
        let (file, contest) = compress(&src, &o);
        let c = contest.unwrap_or_else(|| panic!("{name}: no contest"));
        assert!(!c.sampled);
        assert_eq!(c.entries.each_ref().map(|e| e.encoder), [JpegEncoder::Jpegli, JpegEncoder::Mozjpeg]);
        assert_eq!(c.entries.iter().filter(|e| e.kept).count(), 1);
        for e in &c.entries {
            // the search with only this encoder ends on the very candidate that took part
            let candidate = if e.kept { file.clone() } else { compress(&src, &Options { jpeg_encoder: e.encoder, ..o.clone() }).0 };
            let made = again(&src, &o, e);
            assert_eq!(e.bytes, candidate.len() as u64, "{name} {metadata:?}: {e:?}");
            assert_eq!(made.len(), candidate.len(), "{name} {metadata:?}: {e:?}");
            assert_eq!(decode_any(&made, Fmt::Jpeg).unwrap().img.px, decode_any(&candidate, Fmt::Jpeg).unwrap().img.px, "{name}: {e:?}");
            assert!(e.butteraugli > 0.0 && e.subsampling != Subsampling::Auto);
        }
    }
}

#[test]
fn a_big_image_reports_its_sample_tiles() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("big.png");
    let im = image::RgbImage::from_fn(1920, 1400, |x, y| image::Rgb([(x / 8) as u8 ^ ((x * 7919 + y * 104729) % 31) as u8, (y / 6) as u8, ((x + y) % 64 * 4) as u8]));
    im.save(&src).unwrap();
    let c = compress(&src, &auto(70.0)).1.unwrap();
    assert!(c.sampled && c.entries.iter().filter(|e| e.kept).count() == 1, "{c:?}");
}

#[test]
fn no_contest_without_two_encoders() {
    let src = fixture("png/flat_illustration.png");
    for o in [
        Options { target_quality: None, jpeg_quality: Some(80), ..auto(0.0) },
        Options { jpeg_encoder: JpegEncoder::Jpegli, ..auto(70.0) },
        Options { jpeg_encoder: JpegEncoder::Mozjpeg, ..auto(70.0) },
        Options { format: Format::Webp, ..auto(70.0) },
        Options { format: Format::Png, ..auto(70.0) },
    ] {
        assert_eq!(compress(&src, &o).1, None, "{:?} {:?}", o.format, o.jpeg_encoder);
    }
}

#[test]
fn json_shape_and_older_events() {
    let e = |encoder, kept| Entry { encoder, kept, bytes: 1234, score: 88.4, butteraugli: 0.52, quality: 89, subsampling: Subsampling::S444 };
    let old = r#"{"event":"finished","path":"a.png","output":"a.jpg","in_bytes":9,"out_bytes":5,"encoder":"jpegli","trace":[]}"#;
    let mut event: JobEvent = serde_json::from_str(old).expect("events stored before this field existed");
    assert_eq!(serde_json::to_string(&event).unwrap(), old, "left out when there is none");
    if let JobEvent::Finished { contest, .. } = &mut event {
        *contest = Some(Contest { sampled: false, entries: [e(JpegEncoder::Jpegli, true), e(JpegEncoder::Mozjpeg, false)] });
    }
    let json = serde_json::to_value(&event).unwrap();
    let entry = |encoder: &str, kept: bool| serde_json::json!({"encoder": encoder, "kept": kept, "bytes": 1234, "score": 88.4, "butteraugli": 0.52, "quality": 89, "subsampling": "444"});
    assert_eq!(json["contest"], serde_json::json!({"sampled": false, "entries": [entry("jpegli", true), entry("mozjpeg", false)]}));
    assert!(serde_json::from_value::<JobEvent>(json).is_ok());
}
