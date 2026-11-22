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
    #[cfg(feature = "test-hooks")]
    Sleep {
        milliseconds: u64,
        pid_file: PathBuf,
        descendant: bool,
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
        #[cfg(feature = "test-hooks")]
        Request::Sleep {
            milliseconds,
            pid_file,
            descendant,
        } => {
            if descendant {
                let child_request = pid_file.with_extension("request.json");
                fs::write(
                    &child_request,
                    serde_json::to_vec(&Request::Sleep {
                        milliseconds,
                        pid_file: pid_file.with_extension("child"),
                        descendant: false,
                    })?,
                )?;
                let mut child = std::process::Command::new(std::env::current_exe()?)
                    .arg("__worker")
                    .arg(child_request)
                    .spawn()?;
                fs::write(pid_file, format!("{} {}", std::process::id(), child.id()))?;
                std::thread::sleep(std::time::Duration::from_millis(milliseconds));
                child.wait()?;
            } else {
                fs::write(pid_file, std::process::id().to_string())?;
                std::thread::sleep(std::time::Duration::from_millis(milliseconds));
            }
        }
    }
    Ok(())
}
