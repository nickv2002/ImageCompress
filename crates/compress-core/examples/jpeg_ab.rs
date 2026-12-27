//! `jpeg_ab <list.tsv> <out.tsv> [quality,quality,...]`: jpegli against mozjpeg over many images.
//! The list has one `category<TAB>path` per line. Every image is encoded by both encoders, at 4:4:4 and 4:2:0,
//! at each quality; each row gives the size, SSIMULACRA2 (fast-ssim2) and, when `butteraugli_main` (libjxl's
//! tool) is on PATH, its 3-norm as a second opinion. `scripts/jpeg_encoder_report.py` turns the rows into tables.
use compress_core::convert::{decode_any, Fmt};
use compress_core::jpeg_codec::*;
use fast_ssim2::{PixelDescriptor, PixelSlice, Ssimulacra2Reference};
use rayon::prelude::*;
use std::path::Path;
use std::process::Command;

fn butteraugli(png: &str, jpg: &Path) -> Option<f64> {
    let o = Command::new("butteraugli_main").arg(png).arg(jpg).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.lines().find_map(|l| l.strip_prefix("3-norm: ")).and_then(|v| v.trim().parse().ok())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let list = std::fs::read_to_string(&a[1]).unwrap();
    let qs: Vec<u8> = a.get(3).map_or("15,25,35,45,55,65,75,82,88,92,95,97", String::as_str).split(',').map(|q| q.parse().unwrap()).collect();
    let tmp = tempfile::tempdir().unwrap();
    let mut jobs = Vec::new();
    for (i, line) in list.lines().enumerate() {
        for enc in ["jpegli", "mozjpeg"] {
            for sub in [Subsampling::S444, Subsampling::S420] {
                jobs.extend(qs.iter().map(|&q| (i, line.split_once('\t').expect("category<TAB>path"), enc, sub, q)));
            }
        }
    }
    let sources: Vec<_> = list.lines().collect::<Vec<_>>().par_iter().map(|l| {
        let im = image::open(l.split_once('\t').unwrap().1).unwrap().to_rgb8();
        let r = Ssimulacra2Reference::new(&PixelSlice::new(&im, im.width(), im.height(), im.width() as usize * 3, PixelDescriptor::RGB8_SRGB).unwrap()).unwrap();
        (im, r)
    }).collect();
    let rows: Vec<String> = jobs.par_iter().map(|&(i, (cat, path), enc, sub, q)| {
        let (im, reference) = &sources[i];
        let (w, h) = im.dimensions();
        let bytes = if enc == "jpegli" {
            encode_rgb8_jpegli(im, w, h, &JpegliOpts { quality: Some(q), subsampling: sub, ..Default::default() })
        } else {
            encode_rgb8(im, w, h, &LossyOpts { quality: q, subsampling: sub, ..Default::default() })
        }.unwrap();
        let out = decode_any(&bytes, Fmt::Jpeg).unwrap().img;
        let rgb: Vec<u8> = out.px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let ss2 = reference.compare(&PixelSlice::new(&rgb, w, h, w as usize * 3, PixelDescriptor::RGB8_SRGB).unwrap()).unwrap();
        let sub = if sub == Subsampling::S444 { "444" } else { "420" };
        let jpg = tmp.path().join(format!("{i}-{enc}-{sub}-{q}.jpg"));
        std::fs::write(&jpg, &bytes).unwrap();
        let ba = butteraugli(path, &jpg).map_or("nan".into(), |v| format!("{v:.4}"));
        let _ = std::fs::remove_file(&jpg);
        let name = Path::new(path).file_stem().unwrap().to_string_lossy();
        format!("{cat}\t{name}\t{w}\t{h}\t{enc}\t{sub}\t{q}\t{}\t{ss2:.3}\t{ba}", bytes.len())
    }).collect();
    std::fs::write(&a[2], format!("category\timage\tw\th\tencoder\tsub\tq\tbytes\tss2\tba3\n{}\n", rows.join("\n"))).unwrap();
}
