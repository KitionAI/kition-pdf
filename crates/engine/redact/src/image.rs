//! Clearing the pixels of an image under redaction regions. The image is decoded, every pixel
//! whose centre maps into a region is set to zero (no ink for image masks), and the result is
//! written as a new image; the original object is untouched here (other pages may use it, and
//! [`crate::leftovers`] takes it out of the file when none does).
//!
//! An image's masks are cleared the same way: a signature is often a black square whose mask has
//! the strokes. Pictures in an image codec (JPEG, JPEG 2000, JBIG2, CCITT fax: every scan) are
//! decoded as the renderer decodes them. An image that can't be decoded gives an error and the
//! caller removes it whole; that is fail-closed.

use kition_pdf_content::{Matrix, overlaps};
use kition_pdf_cos::{Dict, Document, Object, Stream};

/// The most sample data an image may have to be cleared in place (larger ones are removed).
const MAX_BYTES: u64 = 256 << 20;

/// The quality a picture that was compressed with loss is written with again.
const JPEG_QUALITY: u8 = 92;

/// The components of a colour space.
fn components(doc: &Document, cs: &Object) -> Option<usize> {
    let cs = doc.resolve(cs);
    let cs = &*cs;
    let name = match cs {
        Object::Name(n) => n.as_slice(),
        Object::Array(a) => a.first()?.as_name()?,
        _ => return None,
    };
    Some(match name {
        b"DeviceGray" | b"G" | b"CalGray" | b"Indexed" | b"I" | b"Separation" => 1,
        b"DeviceRGB" | b"RGB" | b"CalRGB" | b"Lab" => 3,
        b"DeviceCMYK" | b"CMYK" => 4,
        b"DeviceN" => doc.resolve(cs.as_array()?.get(1)?).as_array()?.len(),
        b"ICCBased" => {
            // /N lives in the ICC profile stream.
            match &*doc.resolve(cs.as_array()?.get(1)?) {
                Object::Stream(icc) => icc.dict.int(b"N")? as usize,
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn is_indexed(doc: &Document, cs: &Object) -> bool {
    doc.resolve(cs).as_array().and_then(|a| a.first()).and_then(Object::as_name).is_some_and(|n| matches!(n, b"Indexed" | b"I"))
}

/// An image's samples: rows of `width * components * bits`, each padded to a whole byte.
struct Samples {
    data: Vec<u8>,
    width: usize,
    height: usize,
    components: usize,
    bits: usize,
    /// It came out of a lossy codec.
    lossy: bool,
    /// The colour space to write, when the image's own isn't the samples'.
    space: Option<&'static str>,
    /// The transparency a JPEG 2000 image carries itself (8 bits a pixel).
    alpha: Option<Vec<u8>>,
}

impl Samples {
    fn row(&self) -> usize {
        (self.width * self.components * self.bits).div_ceil(8)
    }
}

/// Whether samples of this size may be held: every row is padded to a whole byte
/// ([`Samples::row`]), which for a narrow picture is most of what it takes.
fn fits(width: usize, height: usize, components: usize, bits: usize) -> bool {
    let row = (width as u64).checked_mul(components as u64).and_then(|n| n.checked_mul(bits as u64)).map(|n| n.div_ceil(8));
    let bytes = row.and_then(|row| row.checked_mul(height as u64));
    width > 0 && height > 0 && bytes.is_some_and(|bytes| bytes <= MAX_BYTES)
}

fn filters(doc: &Document, s: &Stream) -> Option<Vec<Vec<u8>>> {
    match s.dict.get(b"Filter").map(|f| doc.resolve(f)).as_deref() {
        None => Some(Vec::new()),
        Some(Object::Name(n)) => Some(vec![n.clone()]),
        Some(Object::Array(a)) => a.iter().map(|f| doc.resolve(f).as_name().map(<[u8]>::to_vec)).collect(),
        _ => None,
    }
}

fn samples(doc: &Document, s: &Stream, mask: bool) -> Option<Samples> {
    let codec =
        filters(doc, s)?.iter().any(|f| matches!(f.as_slice(), b"DCTDecode" | b"DCT" | b"JPXDecode" | b"JBIG2Decode" | b"CCITTFaxDecode" | b"CCF"));
    if codec {
        return from_codec(doc, s, mask);
    }
    let (width, height) = (usize::try_from(s.dict.int(b"Width")?).ok()?, usize::try_from(s.dict.int(b"Height")?).ok()?);
    let (components, bits) =
        if mask { (1, 1) } else { (components(doc, s.dict.get(b"ColorSpace")?)?, usize::try_from(s.dict.int(b"BitsPerComponent")?).ok()?) };
    if !matches!(bits, 1 | 2 | 4 | 8 | 16) || !fits(width, height, components, bits) {
        return None;
    }
    let mut out = Samples { data: s.decoded().ok()?, width, height, components, bits, lossy: false, space: None, alpha: None };
    let size = out.row() * height;
    if out.data.len() < size {
        return None;
    }
    out.data.truncate(size);
    Some(out)
}

/// The samples of a picture in an image codec, decoded as the renderer decodes it.
fn from_codec(doc: &Document, s: &Stream, mask: bool) -> Option<Samples> {
    use hayro_syntax::object::stream::{ImageColorSpace, ImageDecodeParams};
    let (width, height) = (u32::try_from(s.dict.int(b"Width")?).ok()?, u32::try_from(s.dict.int(b"Height")?).ok()?);
    if !fits(width as usize, height as usize, 1, 1) {
        return None;
    }
    let names = filters(doc, s)?;
    let jpeg2000 = names.iter().any(|f| f == b"JPXDecode");
    let two_tone = names.iter().any(|f| matches!(f.as_slice(), b"JBIG2Decode" | b"CCITTFaxDecode" | b"CCF"));
    let space = if mask { None } else { s.dict.get(b"ColorSpace") };
    let known = space.and_then(|cs| components(doc, cs));
    let indexed = space.is_some_and(|cs| is_indexed(doc, cs));
    let params = ImageDecodeParams {
        // One bit a pixel stays one bit; a JPEG 2000 image keeps the numbers of its palette.
        is_indexed: two_tone || indexed,
        bpc: (!indexed && !two_tone).then_some(8),
        num_components: known.and_then(|n| u8::try_from(n).ok()),
        target_dimension: None,
        width,
        height,
    };
    let file = alone(doc, s, names)?;
    let pdf = hayro_syntax::Pdf::new(file).ok()?;
    let stream = pdf.xref().get::<hayro_syntax::object::Stream<'_>>(hayro_syntax::object::ObjectIdentifier::new(PICTURE, 0))?;
    let decoded = stream.decoded_image(&params).ok()?;
    let about = decoded.image_data?;
    let (count, own) = match about.color_space {
        Some(ImageColorSpace::Gray) => (1, Some("DeviceGray")),
        Some(ImageColorSpace::Rgb) => (3, Some("DeviceRGB")),
        Some(ImageColorSpace::Cmyk) => (4, Some("DeviceCMYK")),
        Some(ImageColorSpace::Unknown(n)) => (n as usize, None),
        None => (known?, None),
    };
    let space = match known {
        Some(n) if n == count => None,
        _ if mask => None,
        _ => Some(own?),
    };
    let mut out = Samples {
        data: decoded.data.into_owned(),
        width: about.width as usize,
        height: about.height as usize,
        components: count,
        bits: about.bits_per_component as usize,
        lossy: !two_tone && !indexed,
        space,
        alpha: if jpeg2000 && s.dict.int(b"SMaskInData").unwrap_or(0) > 0 { about.alpha } else { None },
    };
    if !matches!(out.bits, 1 | 2 | 4 | 8 | 16) || !fits(out.width, out.height, out.components, out.bits) {
        return None;
    }
    // A fax that ends early leaves its last rows white, as a viewer shows them.
    let size = out.row() * out.height;
    if out.data.len() < size && !two_tone {
        return None;
    }
    let black_is_1 = two_tone && parameters(doc, s).iter().flatten().any(|d| matches!(d.get(b"BlackIs1"), Some(Object::Bool(true))));
    out.data.resize(size, if black_is_1 { 0 } else { 0xFF });
    Some(out)
}

/// The decoding parameters of each filter, without references.
fn parameters(doc: &Document, s: &Stream) -> Vec<Option<Dict>> {
    let one = |o: &Object| doc.resolve(o).as_dict().map(|d| d.iter().map(|(k, v)| (k.clone(), (*doc.resolve(v)).clone())).collect::<Dict>());
    match s.dict.get(b"DecodeParms").or_else(|| s.dict.get(b"DP")).map(|p| doc.resolve(p)).as_deref() {
        Some(Object::Array(a)) => a.iter().map(one).collect(),
        Some(o) => vec![one(o)],
        None => Vec::new(),
    }
}

/// The object number of the picture in the file [`alone`] makes.
const PICTURE: i32 = 4;

/// A PDF with only the picture (and the shared symbols of a JBIG2 one): what the decoder reads.
fn alone(doc: &Document, s: &Stream, names: Vec<Vec<u8>>) -> Option<Vec<u8>> {
    let mut parameters = parameters(doc, s);
    parameters.resize(names.len(), None);
    // Encrypted streams were decrypted when they were read.
    let chain: Vec<(Vec<u8>, Option<Dict>)> = names.into_iter().zip(parameters).filter(|(n, _)| n != b"Crypt").collect();
    let mut symbols: Option<Vec<u8>> = None;
    let mut settings = Vec::new();
    for (_, d) in &chain {
        settings.push(match d {
            None => Object::Null,
            Some(d) => {
                let mut d = d.clone();
                if let Some(Object::Stream(globals)) = d.get(b"JBIG2Globals") {
                    symbols = Some(globals.decoded().ok()?);
                    d.set(b"JBIG2Globals".to_vec(), Object::Ref(kition_pdf_cos::ObjRef::new(PICTURE as u32 + 1, 0)));
                }
                Object::Dict(d)
            }
        });
    }
    let mut dict = Dict::new();
    for key in [&b"Width"[..], b"Height"] {
        dict.set(key.to_vec(), Object::Int(s.dict.int(key)?));
    }
    dict.set(b"Filter".to_vec(), Object::Array(chain.into_iter().map(|(n, _)| Object::Name(n)).collect()));
    dict.set(b"DecodeParms".to_vec(), Object::Array(settings));
    let written = |mut dict: Dict, data: &[u8]| {
        dict.set(b"Length".to_vec(), Object::Int(data.len() as i64));
        let mut out = Vec::with_capacity(data.len() + 256);
        kition_pdf_cos::serialize(&Object::Dict(dict), &mut out);
        out.extend_from_slice(b"\nstream\n");
        out.extend_from_slice(data);
        out.extend_from_slice(b"\nendstream");
        out
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] >>".to_vec(),
        written(dict, &s.raw),
    ];
    objects.extend(symbols.map(|data| written(Dict::new(), &data)));
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let at = out.len();
    out.extend(format!("{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n", objects.len() + 1).bytes());
    Some(out)
}

/// Sets the samples under the regions to all zeros, or all ones (`ones`). Answers how many
/// pixels that were.
fn wipe(image: &mut Samples, ctm: &Matrix, rects: &[[f64; 4]], ones: bool) -> usize {
    let (w, h, row) = (image.width, image.height, image.row());
    let per_pixel = image.components * image.bits;
    let mut count = 0;
    for j in 0..h {
        // Image space: (0,0) is the bottom-left of the unit square; row 0 is the top.
        let v = 1.0 - (j as f64 + 0.5) / h as f64;
        let (ax, ay) = ctm.apply(0.0, v);
        let (bx, by) = ctm.apply(1.0, v);
        let row_box = [ax.min(bx) - 0.01, ay.min(by) - 0.01, ax.max(bx) + 0.01, ay.max(by) + 0.01];
        if !rects.iter().any(|r| overlaps(*r, row_box, 0.0)) {
            continue;
        }
        for i in 0..w {
            let u = (i as f64 + 0.5) / w as f64;
            let (x, y) = ctm.apply(u, v);
            if !rects.iter().any(|r| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3]) {
                continue;
            }
            count += 1;
            let start = j * row * 8 + i * per_pixel;
            if per_pixel.is_multiple_of(8) {
                image.data[start / 8..(start + per_pixel) / 8].fill(if ones { 0xFF } else { 0 });
                continue;
            }
            for bit in start..start + per_pixel {
                let (byte, shift) = (bit / 8, 7 - bit % 8);
                if ones {
                    image.data[byte] |= 1 << shift;
                } else {
                    image.data[byte] &= !(1 << shift);
                }
            }
        }
    }
    count
}

/// Does `/Decode` turn the samples around (`[1 0]`)?
fn inverted(doc: &Document, s: &Stream) -> bool {
    s.dict.get(b"Decode").map(|d| doc.resolve(d)).and_then(|d| d.as_array()?.first().map(|v| doc.resolve(v))).and_then(|v| v.as_f64()) == Some(1.0)
}

/// `Ok(Some(copy))` with the covered pixels cleared, `Ok(None)` when no pixel centre is covered,
/// `Err(())` when the image can't be cleared (the caller removes it).
#[allow(clippy::result_unit_err)]
pub(crate) fn clear(doc: &mut Document, s: &Stream, ctm: &Matrix, rects: &[[f64; 4]]) -> Result<Option<Stream>, ()> {
    cleared(doc, s, ctm, rects).ok_or(())
}

fn cleared(doc: &mut Document, s: &Stream, ctm: &Matrix, rects: &[[f64; 4]]) -> Option<Option<Stream>> {
    let mask = s.dict.get(b"ImageMask").is_some_and(|m| matches!(&*doc.resolve(m), Object::Bool(true)));
    doc.check_whole(s).ok()?;
    let mut image = samples(doc, s, mask)?;
    // Image masks: a sample of 0 paints unless /Decode is [1 0]; cleared samples must not paint.
    let covered = wipe(&mut image, ctm, rects, mask && !inverted(doc, s));
    // The image's masks have the outlines of what it shows, often in more detail than it has.
    let mut masks: Vec<(&[u8], Stream)> = Vec::new();
    for key in [&b"SMask"[..], b"Mask"] {
        let Some(m) = s.dict.get(key).map(|m| doc.resolve(m)) else { continue };
        let Object::Stream(m) = &*m else { continue };
        let stencil = key == b"Mask";
        doc.check_whole(m).ok()?;
        let mut own = samples(doc, m, stencil)?;
        // Nothing of the image shows where it is cleared.
        if wipe(&mut own, ctm, rects, stencil != inverted(doc, m)) > 0 {
            masks.push((key, written(&m.dict, &own)?));
        }
    }
    if let Some(alpha) = image.alpha.take().filter(|a| a.len() == image.width * image.height) {
        let mut own = Samples {
            data: alpha,
            width: image.width,
            height: image.height,
            components: 1,
            bits: 8,
            lossy: false,
            space: Some("DeviceGray"),
            alpha: None,
        };
        wipe(&mut own, ctm, rects, false);
        let mut dict = Dict::new();
        dict.set(b"Type".to_vec(), Object::name("XObject"));
        dict.set(b"Subtype".to_vec(), Object::name("Image"));
        masks.push((&b"SMask"[..], written(&dict, &own)?));
    }
    if covered == 0 && masks.is_empty() {
        return Some(None);
    }
    let mut out = written(&s.dict, &image)?;
    out.dict.remove(b"SMaskInData");
    for (key, m) in masks {
        let r = doc.add(Object::Stream(m));
        out.dict.set(key.to_vec(), Object::Ref(r));
    }
    Some(Some(out))
}

/// An image with these samples and what else `dict` says of it.
fn written(dict: &Dict, image: &Samples) -> Option<Stream> {
    let mut dict = dict.clone();
    for key in [&b"Length"[..], b"DL", b"Filter", b"DecodeParms", b"DP"].into_iter().chain(crate::leftovers::SOURCE_KEYS) {
        dict.remove(key);
    }
    dict.set(b"Width".to_vec(), Object::Int(image.width as i64));
    dict.set(b"Height".to_vec(), Object::Int(image.height as i64));
    if !matches!(dict.get(b"ImageMask"), Some(Object::Bool(true))) {
        dict.set(b"BitsPerComponent".to_vec(), Object::Int(image.bits as i64));
        if let Some(space) = image.space {
            dict.set(b"ColorSpace".to_vec(), Object::name(space));
        }
    }
    let kind = match image.components {
        1 => image::ExtendedColorType::L8,
        3 => image::ExtendedColorType::Rgb8,
        _ => return Some(Stream::flate(dict, &image.data)),
    };
    if !image.lossy || image.bits != 8 {
        return Some(Stream::flate(dict, &image.data));
    }
    // A scan stays the size of a scan.
    let mut data = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY);
    encoder.encode(&image.data, u32::try_from(image.width).ok()?, u32::try_from(image.height).ok()?, kind).ok()?;
    dict.set(b"Filter".to_vec(), Object::name("DCTDecode"));
    Some(Stream::from_raw(dict, data))
}
