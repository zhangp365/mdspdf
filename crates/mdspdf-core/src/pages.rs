use crate::Failure;
use serde::{Deserialize, Serialize};

/// CLI 页码始终从 1 开始；引擎适配器负责转换基数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct PageNumber(u32);

impl TryFrom<u32> for PageNumber {
    type Error = &'static str;
    fn try_from(value: u32) -> Result<Self, Self::Error> {
        if value == 0 {
            Err("page numbers must start at 1")
        } else {
            Ok(Self(value))
        }
    }
}
impl From<PageNumber> for u32 {
    fn from(page: PageNumber) -> Self {
        page.0
    }
}
impl PageNumber {
    pub fn get(self) -> u32 {
        self.0
    }
    pub fn index(self) -> u32 {
        self.0 - 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageOrder {
    Set,
    Sequence,
}

#[derive(Clone, Debug)]
pub struct PageSelection(Vec<PageNumber>);

impl PageSelection {
    pub fn parse(expression: Option<&str>, count: u32, order: PageOrder) -> Result<Self, Failure> {
        let invalid = || {
            Failure::new(
                2,
                "invalid_arguments",
                format!("invalid --pages specification; actual page count: {count}"),
            )
            .with_details(serde_json::json!({"page_count": count}))
        };
        let number = |text: &str| -> Result<u32, Failure> {
            if text.is_empty() || text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(invalid());
            }
            let value = text.parse::<u32>().map_err(|_| invalid())?;
            if value == 0 || value > count {
                return Err(invalid());
            }
            Ok(value)
        };
        let mut pages = Vec::new();
        for item in expression.unwrap_or("1-").split(',') {
            if item == "-" {
                return Err(invalid());
            }
            let (start, end, step) = match item {
                "all" if count > 0 => (1, count, 1),
                "last" if count > 0 => (count, count, 1),
                "odd" => (1, count, 2),
                "even" => (2, count, 2),
                _ => {
                    if let Some((start, end)) = item.split_once('-') {
                        let start = if start.is_empty() { 1 } else { number(start)? };
                        let end = if end.is_empty() { count } else { number(end)? };
                        if start > end {
                            return Err(invalid());
                        }
                        (start, end, 1)
                    } else {
                        let n = number(item)?;
                        (n, n, 1)
                    }
                }
            };
            // 防止重复范围导致不受限的内存分配。
            if pages.len() as u64 + u64::from(end.saturating_sub(start)) / step as u64 + 1
                > 1_000_000
            {
                return Err(Failure::new(
                    6,
                    "resource_limit",
                    "expanded page selection exceeds 1,000,000 pages",
                ));
            }
            pages.extend((start..=end).step_by(step).map(PageNumber));
        }
        if order == PageOrder::Set {
            pages.sort_unstable();
            pages.dedup();
        }
        if pages.is_empty() {
            return Err(invalid());
        }
        Ok(Self(pages))
    }
    pub fn as_slice(&self) -> &[PageNumber] {
        &self.0
    }
    pub fn into_vec(self) -> Vec<PageNumber> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sequence_set_and_invalid_ranges() {
        let read = |s, seq| {
            PageSelection::parse(Some(s), 5, seq)
                .unwrap()
                .0
                .into_iter()
                .map(PageNumber::get)
                .collect::<Vec<_>>()
        };
        assert_eq!(read("5,1-3,1", PageOrder::Sequence), [5, 1, 2, 3, 1]);
        assert_eq!(read("5,1-3,1", PageOrder::Set), [1, 2, 3, 5]);
        assert_eq!(read("-2,4-,odd,even,last", PageOrder::Set), [1, 2, 3, 4, 5]);
        assert_eq!(read("all", PageOrder::Set), [1, 2, 3, 4, 5]);
        assert_eq!(read("all", PageOrder::Sequence), [1, 2, 3, 4, 5]);
        for s in ["0", "01", "3-1", "6", "1,,2", "-", "1-2-3", "odd,", " 1"] {
            assert!(
                PageSelection::parse(Some(s), 5, PageOrder::Sequence).is_err(),
                "{s}"
            );
        }
        assert!(PageSelection::parse(Some("even"), 1, PageOrder::Set).is_err());
        assert!(PageSelection::parse(Some("all"), 0, PageOrder::Set).is_err());
    }
}
