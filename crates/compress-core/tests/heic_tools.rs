//! HEIC through libheif's command-line tools (Linux). Every test is skipped, with a message, when heif-enc /
//! heif-dec or their HEVC plugins are not installed, so `cargo test` passes without them.
#![cfg(not(target_os = "macos"))]
use compress_core::convert::{decode_any, Fmt};
use compress_core::heic_tools::{bit_depth, tools};
use compress_core::{options::*, run, JobEvent};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures").join(rel)
}

fn available() -> bool {
    match tools().unavailable(true) {
        None => true,
        Some(why) => {
            eprintln!("skipping: {why}");
            false
        }
    }
}

fn base(format: Format) -> Options {
    Options { format, replace_if: ReplaceIf::Always, originals: Originals::Keep, history: false, jobs: 1, ..Default::default() }
}

enum Out {
    Done { bytes: Vec<u8>, encoder: String },
    Skipped(String),
}

fn go(src: &Path, o: &Options) -> Out {
    let d = tempfile::tempdir().unwrap().keep();
    let p = d.join(src.file_name().unwrap());
    std::fs::copy(src, &p).unwrap();
    let ev = Mutex::new(vec![]);
    run(&[p.clone()], o, &AtomicBool::new(false), &|e| ev.lock().unwrap().push(e));
    for e in ev.into_inner().unwrap() {
        match e {
            JobEvent::Finished { output, encoder, .. } => return Out::Done { bytes: std::fs::read(output).unwrap(), encoder },
            JobEvent::Skipped { reason, .. } => return Out::Skipped(reason),
            JobEvent::Failed { error, .. } => panic!("{}: failed: {error}", src.display()),
            _ => {}
        }
    }
    panic!("no outcome");
}

fn done(src: &Path, o: &Options) -> (Vec<u8>, String) {
    match go(src, o) {
        Out::Done { bytes, encoder } => (bytes, encoder),
        Out::Skipped(r) => panic!("{}: skipped: {r}", src.display()),
    }
}

/// EXIF as heif-dec hands it on (it copies the HEIC's Exif item into the PNG it writes).
fn exif_of(heic: &[u8]) -> Option<Vec<u8>> {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("x.heic"), d.path().join("x.png"));
    std::fs::write(&i, heic).unwrap();
    assert!(std::process::Command::new(tools().dec.as_ref().unwrap()).arg("--quiet").arg(&i).arg(&o).status().unwrap().success());
    compress_core::meta::extract(&std::fs::read(&o).unwrap(), Fmt::Png).0
}

#[test]
fn depth_option_controls_hevc_bit_depth() {
    if !available() {
        return;
    }
    for (src, depth) in [("jpeg/baseline.jpg", 8), ("jpeg/baseline.jpg", 10), ("png/rgb16.png", 10), ("png/rgb16.png", 8)] {
        let (b, enc) = done(&fixture(src), &Options { heic_depth: depth, ..base(Format::Heic) });
        assert_eq!(bit_depth(&b), Some(depth), "{src} depth {depth} ({enc})");
        assert!(enc.starts_with("libheif-") && enc.ends_with("-10bit") == (depth == 10), "{enc}");
    }
}

#[test]
fn heic_recompress_and_convert() {
    if !available() {
        return;
    }
    let src = fixture("modern/photo.heic");
    let (b, _) = done(&src, &Options { heic_quality: 30, ..base(Format::Keep) });
    assert!(b.len() < std::fs::metadata(&src).unwrap().len() as usize);
    let (j, _) = done(&src, &base(Format::Jpeg));
    let img = decode_any(&j, Fmt::Jpeg).unwrap().img;
    assert_eq!((img.w, img.h), (1200, 800));
}

#[test]
fn sequences_and_multi_image_files_are_skipped_not_flattened() {
    if !available() {
        return;
    }
    for o in [base(Format::Keep), base(Format::Jpeg)] {
        match go(&fixture("anim/sequence.heic"), &o) {
            Out::Skipped(r) => assert!(r.contains("animated"), "{r}"),
            Out::Done { .. } => panic!("sequence was flattened"),
        }
    }
    // two top-level images (heif-enc with two inputs): only heif-info can tell
    let d = tempfile::tempdir().unwrap();
    let multi = d.path().join("multi.heic");
    let png = fixture("png/rgba_photo.png");
    assert!(std::process::Command::new(tools().enc.as_ref().unwrap()).arg("-q").arg("40").arg(&png).arg(&png).arg("-o").arg(&multi).status().unwrap().success());
    if tools().info.is_some() {
        match go(&multi, &base(Format::Webp)) {
            Out::Skipped(r) => assert!(r.contains("animated"), "{r}"),
            Out::Done { .. } => panic!("multi-image file was flattened"),
        }
    }
}

#[test]
fn metadata_policy_reaches_the_heic() {
    if !available() {
        return;
    }
    let src = fixture("jpeg/exif_gps_orient6.jpg");
    let (all, _) = done(&src, &Options { metadata: Metadata::All, ..base(Format::Heic) });
    let e = exif_of(&all).expect("EXIF kept by metadata=all");
    assert!(compress_core::meta::exif_has_gps(&e), "GPS kept by metadata=all");
    // pixels were rotated upright; the tag must not rotate them again
    assert_eq!(compress_core::meta::exif_orientation(&e), Some(image::metadata::Orientation::NoTransforms));
    let d = decode_any(&all, Fmt::Heic).unwrap().img;
    assert_eq!((d.w, d.h), (667, 1000), "portrait after orientation 6");

    let (nogps, _) = done(&src, &Options { metadata: Metadata::ExifNoGps, ..base(Format::Heic) });
    let e = exif_of(&nogps).expect("EXIF kept by exif-no-gps");
    assert!(!compress_core::meta::exif_has_gps(&e), "exif-no-gps must strip GPS");

    for m in [Metadata::None, Metadata::Icc] {
        let (b, _) = done(&src, &Options { metadata: m, ..base(Format::Heic) });
        assert!(exif_of(&b).is_none(), "{m:?}: no EXIF");
    }
    let p3 = fixture("jpeg/display_p3.jpg");
    let (b, _) = done(&p3, &Options { metadata: Metadata::Icc, ..base(Format::Heic) });
    assert!(decode_any(&b, Fmt::Heic).unwrap().icc.is_some(), "ICC kept by metadata=icc");
    let (b, _) = done(&p3, &Options { metadata: Metadata::None, ..base(Format::Heic) });
    assert!(decode_any(&b, Fmt::Heic).unwrap().icc.is_none(), "ICC dropped by metadata=none");
}
