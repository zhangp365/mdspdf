use crate::{ErrorCode, Failure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct Rotation(u16);

impl Rotation {
    pub fn new(degrees: u16) -> Result<Self, Failure> {
        if matches!(degrees, 90 | 180 | 270) {
            Ok(Self(degrees))
        } else {
            Err(Failure::from_code(
                ErrorCode::InvalidArguments,
                "rotation angle must be 90, 180, or 270",
            ))
        }
    }

    pub fn degrees(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for Rotation {
    type Error = Failure;
    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Rotation> for u16 {
    fn from(value: Rotation) -> Self {
        value.0
    }
}
