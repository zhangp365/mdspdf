use crate::model::Rgba;

pub(crate) fn is_near_white(color: Rgba) -> bool {
    color.r >= 248 && color.g >= 248 && color.b >= 248
}

pub(crate) fn is_near_white_fill(color: Rgba) -> bool {
    color.r >= 245 && color.g >= 245 && color.b >= 245
}

pub(crate) fn is_light_neutral_gray(color: Rgba) -> bool {
    let min_c = color.r.min(color.g).min(color.b);
    let max_c = color.r.max(color.g).max(color.b);
    min_c >= 224 && max_c.saturating_sub(min_c) <= 12
}
