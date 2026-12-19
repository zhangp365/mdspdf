use anyhow::{Result, ensure};
use mdspdf_core::{
    Budget, ConvertRequest, DocumentConverter, ProcessError, console, run, run_inherited, versions,
};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub const MINIMUM_VERSION: &str = versions::PANDOC_MIN_VERSION;

#[derive(Debug, thiserror::Error)]
#[error("{code}: {message}")]
pub struct DependencyError {
    pub code: &'static str,
    pub found_version: Option<String>,
    pub message: String,
}

pub struct Pandoc {
    executable: PathBuf,
    version: String,
}

impl DocumentConverter for Pandoc {
    fn version(&self) -> &str {
        &self.version
    }

    fn executable(&self) -> &Path {
        &self.executable
    }

    fn convert(&self, request: &ConvertRequest<'_>, deadline: Budget) -> Result<()> {
        self.run_convert(request, deadline)
    }

    fn advanced(&self, args: &[OsString], deadline: Budget) -> Result<i32> {
        Ok(run_inherited(&self.executable, args, deadline)?)
    }
}

impl Pandoc {
    pub fn executable(&self) -> &Path {
        &self.executable
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn advanced(&self, args: &[OsString], deadline: Budget) -> Result<i32> {
        Ok(run_inherited(&self.executable, args, deadline)?)
    }

    pub fn run_convert(&self, request: &ConvertRequest<'_>, deadline: Budget) -> Result<()> {
        let mut args = vec![
            OsString::from(format!("--from={}", request.from)),
            OsString::from(format!("--to={}", request.to)),
            OsString::from("--output"),
            request.output.as_os_str().to_owned(),
        ];
        match request.to {
            "html" => {
                args.extend([
                    "--standalone".into(),
                    "--embed-resources".into(),
                    "--metadata".into(),
                ]);
                let title = request.title.map(str::to_owned).unwrap_or_else(|| {
                    request
                        .input
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
                args.push(format!("pagetitle={title}").into());
            }
            "gfm" | "markdown" | "plain" => args.push("--wrap=none".into()),
            _ => (),
        }
        if let Some(resource) = request.resource_path {
            args.push(OsString::from("--resource-path"));
            args.push(resource.clone());
        } else if let Some(parent) = request.input.parent().filter(|p| !p.as_os_str().is_empty()) {
            args.push(OsString::from("--resource-path"));
            args.push(parent.as_os_str().to_owned());
        }
        if let Some(reference) = request.reference_doc {
            args.push(OsString::from("--reference-doc"));
            args.push(reference.as_os_str().to_owned());
        }
        args.push(request.input.as_os_str().to_owned());
        let log = run(&self.executable, &args, deadline)?;
        if !log.trim().is_empty() {
            let _ = console::write_stderr_text(&log);
        }
        Ok(())
    }

    pub fn discover(deadline: Budget) -> Result<Self> {
        let executable = which::which("pandoc").map_err(|_| DependencyError {
            code: "dependency_missing",
            found_version: None,
            message: versions::PANDOC_MISSING_HINT.into(),
        })?;
        let executable = fs::canonicalize(executable)?;
        let output = run(&executable, &[OsString::from("--version")], deadline).map_err(
            |error| match error {
                ProcessError::Exit { .. } => anyhow::Error::new(DependencyError {
                    code: "dependency_incompatible",
                    found_version: None,
                    message: format!(
                        "pandoc --version did not exit cleanly; install a compatible version and retry. {}",
                        versions::PANDOC_INSTALL_URL
                    ),
                }),
                other => anyhow::Error::new(other),
            },
        )?;
        let version = parse_version(&output)?;
        Ok(Self {
            executable,
            version,
        })
    }
}

fn parse_version(output: &str) -> Result<String> {
    let version = output
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("pandoc "))
        .ok_or_else(|| DependencyError {
            code: "dependency_incompatible",
            found_version: None,
            message: format!(
                "unable to determine Pandoc version; upgrade and run pandoc --version. {}",
                versions::PANDOC_INSTALL_URL
            ),
        })?
        .trim()
        .to_owned();
    let incompatible = || DependencyError {
        code: "dependency_incompatible",
        found_version: Some(version.clone()),
        message: format!(
            "Pandoc {version} is below the minimum supported version {MINIMUM_VERSION}; upgrade and retry. {}",
            versions::PANDOC_INSTALL_URL
        ),
    };
    let numbers = version
        .split('.')
        .map(str::parse::<u32>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| incompatible())?;
    ensure!(
        numbers.len() >= 2
            && (numbers[0], numbers[1]) >= (versions::PANDOC_MIN_MAJOR, versions::PANDOC_MIN_MINOR),
        incompatible()
    );
    Ok(version)
}
