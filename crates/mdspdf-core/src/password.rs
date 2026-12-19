use crate::{ErrorCode, Failure};
use std::{fmt, fs::File, io::Read, path::Path};
use zeroize::{Zeroize, Zeroizing};

pub struct Password(String);

impl Password {
    pub fn read(path: &Path) -> Result<Self, Failure> {
        let mut bytes = Zeroizing::new(Vec::new());
        File::open(path)
            .and_then(|f| f.take(1025).read_to_end(&mut bytes))
            .map_err(|e| Failure::from_code(ErrorCode::PathUnreachable, e.to_string()))?;
        if bytes.len() > 1024 {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "password file must not exceed 1 KiB",
            ));
        }
        let value = std::str::from_utf8(&bytes).map_err(|_| {
            Failure::from_code(
                ErrorCode::InvalidArguments,
                "password file must be valid UTF-8",
            )
        })?;
        let value = value
            .strip_suffix("\r\n")
            .or_else(|| value.strip_suffix('\n'))
            .unwrap_or(value);
        if value.contains('\0') {
            return Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "password must not contain NUL bytes",
            ));
        }
        Ok(Self(value.to_owned()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

pub struct DecryptedPdf(pub Zeroizing<Vec<u8>>);

impl AsRef<[u8]> for DecryptedPdf {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}
