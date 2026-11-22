use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
pub enum Request {
    Merge {
        inputs: Vec<PathBuf>,
        output: PathBuf,
    },
    Rotate {
        input: PathBuf,
        output: PathBuf,
        degrees: u16,
    },
    Baseline {
        input: PathBuf,
        output: PathBuf,
    },
}

pub fn execute(path: &Path) -> Result<()> {
    let request: Request = serde_json::from_slice(&fs::read(path)?)?;
    match request {
        Request::Merge { inputs, output } => {
            engine_qpdf::merge(&inputs, &output)?;
            let expected = inputs.iter().try_fold(0u32, |n, path| {
                Ok::<_, anyhow::Error>(n + engine_qpdf::page_count(path)?)
            })?;
            anyhow::ensure!(
                engine_qpdf::page_count(&output)? == expected,
                "合并后页数不匹配"
            );
        }
        Request::Rotate {
            input,
            output,
            degrees,
        } => {
            engine_qpdf::rotate(&input, &output, engine_qpdf::Rotation::new(degrees)?)?;
            anyhow::ensure!(
                engine_qpdf::page_count(&output)? == engine_qpdf::page_count(&input)?,
                "旋转后页数不匹配"
            );
        }
        Request::Baseline { input, output } => {
            let baseline = engine_inspector::baseline(&input)?;
            fs::write(output, serde_json::to_vec_pretty(&baseline)?)?;
        }
    }
    Ok(())
}
