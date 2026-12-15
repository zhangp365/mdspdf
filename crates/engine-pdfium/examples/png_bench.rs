//! Compare lossless PNG presets on already exported assets.
//! cargo run --release -p engine-pdfium --example png_bench -- ASSET_DIR
use std::{io::Cursor, path::PathBuf, time::Instant};

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("ASSET_DIR required"));
    let mut paths: Vec<_> = std::fs::read_dir(dir)?
        .map(|p| p.map(|p| p.path()))
        .collect::<Result<_, _>>()?;
    paths.retain(|p| p.extension().is_some_and(|e| e == "png"));
    paths.sort();
    let mut images = Vec::new();
    for path in paths {
        let mut reader =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?)).read_info()?;
        let mut pixels = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| anyhow::anyhow!("image too large"))?
        ];
        let info = reader.next_frame(&mut pixels)?;
        pixels.truncate(info.buffer_size());
        images.push((info, pixels));
    }
    let mut records = Vec::new();
    for round in 0..5 {
        let mut modes = [
            png::Compression::Balanced,
            png::Compression::Fast,
            png::Compression::Fastest,
        ];
        modes.rotate_left(round % 3);
        for compression in modes {
            let started = Instant::now();
            let mut bytes = 0;
            for (info, pixels) in &images {
                let mut encoded = Vec::new();
                {
                    let mut encoder = png::Encoder::new(&mut encoded, info.width, info.height);
                    encoder.set_color(info.color_type);
                    encoder.set_depth(info.bit_depth);
                    encoder.set_compression(compression);
                    let mut writer = encoder.write_header()?;
                    writer.write_image_data(pixels)?;
                    writer.finish()?;
                }
                bytes += encoded.len();
                // The first round includes verification; later rounds time only encoding.
                if round == 0 {
                    let mut decoder = png::Decoder::new(Cursor::new(encoded)).read_info()?;
                    let mut decoded = vec![0; pixels.len()];
                    let got = decoder.next_frame(&mut decoded)?;
                    anyhow::ensure!(
                        got.width == info.width && got.height == info.height && decoded == *pixels,
                        "lossless round trip failed"
                    );
                }
            }
            records.push(serde_json::json!({"round":round,"preset":format!("{compression:?}"),
                "images":images.len(),"bytes":bytes,"milliseconds":started.elapsed().as_secs_f64()*1000.0,
                "includes_verification":round==0}));
        }
    }
    println!("{}", serde_json::to_string_pretty(&records)?);
    Ok(())
}
