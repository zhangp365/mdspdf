use crate::Password;
use std::path::Path;

#[derive(Clone, Copy)]
pub struct PdfSource<'a> {
    pub path: &'a Path,
    pub password: Option<&'a Password>,
}

impl<'a> From<&'a Path> for PdfSource<'a> {
    fn from(path: &'a Path) -> Self {
        Self {
            path,
            password: None,
        }
    }
}
