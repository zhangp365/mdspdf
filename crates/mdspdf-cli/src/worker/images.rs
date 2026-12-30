use super::*;
use serde::Deserialize;
use std::io::BufWriter;

const MAX_PIXELS: u64 = 200_000_000;

#[derive(Deserialize)]
struct RawImage {
    file: String,
    pages: Vec<u32>,
    object: String,
    width: u32,
    height: u32,
    format: String,
    #[serde(default)]
    color: String,
    #[serde(default)]
    channels: usize,
    #[serde(default)]
    bits: usize,
    #[serde(default)]
    palette: Vec<u8>,
    #[serde(default)]
    decode: Vec<f64>,
    alpha: Option<String>,
    mask_warning: Option<String>,
}

pub(super) fn extract(
    task: &Job,
    pdf: &dyn PdfEngine,
    pages: &[PageNumber],
    output: &Path,
    warnings: &mut Vec<Value>,
) -> Result<Value> {
    let raw_dir = tempfile::tempdir_in(&task.workspace)?;
    let manifest = pdf.extract_images(task.source(0), pages, raw_dir.path(), MAX_PIXELS)?;
    let raws: Vec<RawImage> = serde_json::from_value(manifest["images"].clone())?;
    let mut skipped = manifest["skipped_images"]
        .as_array()
        .context("invalid image manifest")?
        .clone();
    let mut images = Vec::with_capacity(raws.len());
    let mut bytes = 0u64;
    for image in raws {
        match write_image(&image, raw_dir.path(), output) {
            Ok(file) => {
                bytes = bytes.saturating_add(fs::metadata(output.join(&file))?.len());
                if bytes > mdspdf_core::MAX_OUTPUT_BYTES
                    || images.len() >= mdspdf_core::MAX_OUTPUT_FILES
                {
                    return Err(Failure::from_code(
                        ErrorCode::ResourceLimit,
                        "extracted images exceed directory quota",
                    )
                    .into());
                }
                if image.color == "cmyk" {
                    warnings.push(json!({"code":"color_approximated", "file":file}));
                }
                if let Some(reason) = &image.mask_warning {
                    warnings.push(json!({"code":"mask_ignored", "file":file, "reason":reason}));
                }
                images.push(json!({"file":file, "pages":image.pages, "width":image.width, "height":image.height, "format":if image.format=="jpg" {"jpg"} else {"png"}}));
            }
            Err(e)
                if e.downcast_ref::<std::io::Error>().is_some()
                    || e.downcast_ref::<Failure>().is_some() =>
            {
                return Err(e);
            }
            Err(e) => skipped
                .push(json!({"pages":image.pages, "object":image.object, "reason":e.to_string()})),
        }
    }
    if images.is_empty() {
        warnings.push(json!({"code":"no_images"}));
    }
    if !skipped.is_empty() {
        warnings.push(json!({"code":"images_skipped", "count":skipped.len()}));
    }
    Ok(json!({"images":images,"skipped_images":skipped}))
}

fn write_image(image: &RawImage, raw: &Path, output: &Path) -> Result<String> {
    // 清单只接受单个文件名，所有文件都由内部引擎生成。
    anyhow::ensure!(
        Path::new(&image.file).components().count() == 1,
        "invalid image file name"
    );
    if image.format == "jpg" {
        fs::copy(raw.join(&image.file), output.join(&image.file))?;
        return Ok(image.file.clone());
    }
    let pixels = decode(image, raw)?;
    let name = Path::new(&image.file).with_extension("png");
    let file = fs::File::create(output.join(&name))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
    encoder.set_color(if image.alpha.is_some() {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(png_error)?;
    writer.write_image_data(&pixels).map_err(png_error)?;
    writer.finish().map_err(png_error)?;
    Ok(name.to_string_lossy().into_owned())
}

fn png_error(error: png::EncodingError) -> Failure {
    Failure::from_code(ErrorCode::OutputWriteFailed, error.to_string())
}

fn decode(image: &RawImage, directory: &Path) -> Result<Vec<u8>> {
    anyhow::ensure!(
        image.width > 0
            && image.height > 0
            && u64::from(image.width) * u64::from(image.height) <= MAX_PIXELS,
        "invalid_dimensions"
    );
    anyhow::ensure!(
        (1..=4).contains(&image.channels) && matches!(image.bits, 1 | 2 | 4 | 8 | 16),
        "invalid_pixel_format"
    );
    let stride = (image.width as usize * image.channels * image.bits).div_ceil(8);
    let raw = fs::read(directory.join(&image.file))?;
    anyhow::ensure!(
        raw.len() == stride * image.height as usize,
        "invalid_pixel_data:length"
    );
    let alpha = image
        .alpha
        .as_ref()
        .map(|f| fs::read(directory.join(f)))
        .transpose()?;
    let count = image.width as usize * image.height as usize;
    if let Some(alpha) = &alpha {
        anyhow::ensure!(alpha.len() == count, "invalid_soft_mask:length");
    }
    anyhow::ensure!(
        image.decode.is_empty() || image.decode.len() == image.channels * 2,
        "invalid_decode_array"
    );
    let mut output = Vec::with_capacity(count * if alpha.is_some() { 4 } else { 3 });
    for (y, row) in raw.chunks_exact(stride).enumerate() {
        for x in 0..image.width as usize {
            let mut samples = [0u8; 4];
            let mut index = 0usize;
            for (c, value) in samples.iter_mut().enumerate().take(image.channels) {
                let sample = sample(row, (x * image.channels + c) * image.bits, image.bits);
                if image.color == "indexed" {
                    index = sample as usize;
                }
                *value = normalized(image, c, sample);
            }
            let rgb = rgb(image, samples, index)?;
            output.extend_from_slice(&rgb);
            if let Some(alpha) = &alpha {
                output.push(alpha[y * image.width as usize + x]);
            }
        }
    }
    Ok(output)
}

fn sample(row: &[u8], bit: usize, bits: usize) -> u16 {
    if bits == 16 {
        u16::from_be_bytes([row[bit / 8], row[bit / 8 + 1]])
    } else {
        u16::from((row[bit / 8] >> (8 - bits - bit % 8)) & ((1u16 << bits) - 1) as u8)
    }
}

fn normalized(image: &RawImage, channel: usize, value: u16) -> u8 {
    let max = ((1u32 << image.bits) - 1) as f64;
    let fraction = f64::from(value) / max;
    let decoded = if image.decode.is_empty() {
        fraction
    } else {
        image.decode[channel * 2]
            + fraction * (image.decode[channel * 2 + 1] - image.decode[channel * 2])
    };
    (decoded.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn rgb(image: &RawImage, s: [u8; 4], index: usize) -> Result<[u8; 3]> {
    Ok(match image.color.as_str() {
        "gray" => [s[0]; 3],
        "rgb" => [s[0], s[1], s[2]],
        "cmyk" => [
            255 - s[0].saturating_add(s[3]),
            255 - s[1].saturating_add(s[3]),
            255 - s[2].saturating_add(s[3]),
        ],
        "indexed" => {
            let index = if image.decode.is_empty() {
                index
            } else {
                (image.decode[0]
                    + index as f64 / ((1u32 << image.bits) - 1) as f64
                        * (image.decode[1] - image.decode[0]))
                    .round()
                    .max(0.0) as usize
            };
            let color = image
                .palette
                .get(index * 3..index * 3 + 3)
                .context("invalid_palette:index")?;
            [color[0], color[1], color[2]]
        }
        _ => anyhow::bail!("unsupported_color"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supported_depths_and_decode_arrays_preserve_samples() {
        let dir = tempfile::tempdir().unwrap();
        for bits in [1, 2, 4, 8, 16] {
            let bytes = if bits == 16 {
                vec![255, 255]
            } else {
                vec![255]
            };
            fs::write(dir.path().join("pixel.raw"), bytes).unwrap();
            let mut image = RawImage {
                file: "pixel.raw".into(),
                pages: vec![1],
                object: "1 0".into(),
                width: 1,
                height: 1,
                format: "raw".into(),
                color: "gray".into(),
                channels: 1,
                bits,
                palette: vec![],
                decode: vec![],
                alpha: None,
                mask_warning: None,
            };
            assert_eq!(decode(&image, dir.path()).unwrap(), vec![255, 255, 255]);
            image.decode = vec![1.0, 0.0];
            assert_eq!(decode(&image, dir.path()).unwrap(), vec![0, 0, 0]);
        }
        fs::write(dir.path().join("pixel.raw"), [0b0110_0000]).unwrap();
        let image = RawImage {
            file: "pixel.raw".into(),
            pages: vec![1],
            object: "1 0".into(),
            width: 3,
            height: 1,
            format: "raw".into(),
            color: "gray".into(),
            channels: 1,
            bits: 2,
            palette: vec![],
            decode: vec![],
            alpha: None,
            mask_warning: None,
        };
        assert_eq!(
            decode(&image, dir.path()).unwrap(),
            vec![85, 85, 85, 170, 170, 170, 0, 0, 0]
        );
    }
}
