use std::path::Path;

#[derive(Clone, Copy)]
pub struct PdfSource<'a> {
    pub path: &'a Path,
}

impl<'a> From<&'a Path> for PdfSource<'a> {
    fn from(path: &'a Path) -> Self {
        Self { path }
    }
}
