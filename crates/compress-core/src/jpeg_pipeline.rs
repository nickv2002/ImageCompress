use crate::jpeg_codec::*;
use crate::options::{JpegEncoder, Metadata, Options};
use image::ImageDecoder;
use std::io::Cursor;

/// cjpegli's quality -> butteraugli distance mapping.
pub fn quality_to_distance(q: u8) -> f32 {
    let q = q as f32;
    if q >= 100.0 {
        0.0
    } else if q >= 30.0 {
        0.1 + (100.0 - q) * 0.09
    } else {
        53.0 / 3000.0 * q * q - 23.0 / 20.0 * q + 25.0
    }
}

/// Lowest quality at which "auto" keeps full-resolution colour (4:4:4); below it colour is stored at half size (4:2:0).
/// Both are measured (scripts/jpeg_encoder_report.py): averaged over SSIMULACRA2 targets 50 to 90, no other switch point
/// was clearly smaller. The best one depends on the image, which is why the quality search tries both.
pub fn full_chroma_from(encoder: JpegEncoder) -> u8 {
    match encoder {
        JpegEncoder::Jpegli | JpegEncoder::Auto => 75,
        JpegEncoder::Mozjpeg => 90,
    }
}

/// The chroma subsampling for an encode at quality `q`: the user's choice, or the encoder's automatic one.
pub fn subsampling(o: &Options, q: u8) -> Subsampling {
    match o.jpeg_subsampling {
        crate::options::Subsampling::Auto if q >= full_chroma_from(o.jpeg_encoder) => Subsampling::S444,
        crate::options::Subsampling::Auto => Subsampling::S420,
        crate::options::Subsampling::S444 => Subsampling::S444,
        crate::options::Subsampling::S422 => Subsampling::S422,
        crate::options::Subsampling::S420 => Subsampling::S420,
    }
}

pub fn process(data: &[u8], o: &Options, stage: &dyn Fn(&str)) -> std::result::Result<(Vec<u8>, String), String> {
    let markers = match o.metadata {
        Metadata::None => MarkerPolicy::None,
        // exif-no-gps: libjpeg copies only ICC; meta::jpeg_post re-adds EXIF with GPS removed
        Metadata::Icc | Metadata::ExifNoGps => MarkerPolicy::Icc,
        Metadata::All => MarkerPolicy::All,
    };
    let Some(q) = o.jpeg_quality else {
        stage("jpegtran");
        let mut best: Option<Vec<u8>> = None;
        for progressive in [true, false] {
            let b = optimize(data, &LosslessOpts { progressive, markers })?;
            if best.as_ref().is_none_or(|x| b.len() < x.len()) {
                best = Some(b);
            }
        }
        return Ok((best.unwrap(), "jpegtran-lossless".into()));
    };
    stage("decode");
    let mut dec = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg)
        .into_decoder()
        .map_err(|e| e.to_string())?;
    let icc = if o.metadata == Metadata::None { None } else { dec.icc_profile().map_err(|e| e.to_string())? };
    let orient = dec.orientation().map_err(|e| e.to_string())?;
    let mut img = image::DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
    img.apply_orientation(orient);
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    stage("encode");
    let subsampling = subsampling(o, q);
    match o.jpeg_encoder {
        JpegEncoder::Jpegli | JpegEncoder::Auto => {
            let b = encode_rgb8_jpegli(&rgb, w, h, &JpegliOpts { distance: quality_to_distance(q), quality: Some(q), progressive_level: if o.jpeg_progressive { 2 } else { 0 }, subsampling, icc })?;
            Ok((b, "jpegli".into()))
        }
        JpegEncoder::Mozjpeg => {
            let b = encode_rgb8(&rgb, w, h, &LossyOpts { quality: q, progressive: o.jpeg_progressive, subsampling, icc, ..Default::default() })?;
            Ok((b, "mozjpeg".into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Luma sampling factors from the frame header: 0x11 is 4:4:4, 0x22 is 4:2:0.
    fn luma_sampling(jpg: &[u8]) -> u8 {
        let mut i = 2;
        while !matches!(jpg[i + 1], 0xC0..=0xC2) {
            i += 2 + u16::from_be_bytes([jpg[i + 2], jpg[i + 3]]) as usize;
        }
        jpg[i + 11]
    }

    #[test]
    fn auto_chroma_follows_quality_and_explicit_choice_wins() {
        let rgb: Vec<u8> = (0..64 * 64 * 3).map(|i| (i * 31 % 251) as u8).collect();
        let src = encode_rgb8(&rgb, 64, 64, &LossyOpts::default()).unwrap();
        let sampling = |enc, q, sub| {
            let o = Options { jpeg_encoder: enc, jpeg_quality: Some(q), jpeg_subsampling: sub, ..Default::default() };
            luma_sampling(&process(&src, &o, &|_| {}).unwrap().0)
        };
        use crate::options::Subsampling as S;
        assert_eq!(sampling(JpegEncoder::Jpegli, 74, S::Auto), 0x22);
        assert_eq!(sampling(JpegEncoder::Jpegli, 75, S::Auto), 0x11);
        assert_eq!(sampling(JpegEncoder::Mozjpeg, 89, S::Auto), 0x22);
        assert_eq!(sampling(JpegEncoder::Mozjpeg, 90, S::Auto), 0x11);
        assert_eq!(sampling(JpegEncoder::Jpegli, 40, S::S444), 0x11);
        assert_eq!(sampling(JpegEncoder::Jpegli, 95, S::S420), 0x22);
    }
}
