//! The pictures nika shows: PNG, JPEG, GIF and WebP, told apart by their magic bytes.
//!
//! A transcript can be written by an agent, so a declared type is never trusted alone. SVG and
//! every other type is refused. The rules are those of `src/image.js` of 0.x.

use nika_kernel::view::ImageType;

/// The most decoded bytes of a picture.
pub const IMAGE_MAX: u64 = 8_388_608;
/// The most base64 characters that can decode to [`IMAGE_MAX`] bytes.
pub const B64_MAX: usize = 11_184_812;

/// The type of a declared `media_type` that is accepted.
#[must_use]
pub fn declared(media_type: &str) -> Option<ImageType> {
    match media_type {
        "image/png" => Some(ImageType::Png),
        "image/jpeg" => Some(ImageType::Jpeg),
        "image/gif" => Some(ImageType::Gif),
        "image/webp" => Some(ImageType::Webp),
        _ => None,
    }
}

/// What `bytes` are, from the magic at their start.
#[must_use]
pub fn sniff(bytes: &[u8]) -> Option<ImageType> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageType::Png)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(ImageType::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageType::Gif)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(ImageType::Webp)
    } else {
        None
    }
}

/// The decoded size of base64 `data`, from its length and its `=` at the end. Nothing is decoded
/// and no character is tested. `None` when the length is not a multiple of 4.
#[must_use]
pub fn base64_size(data: &str) -> Option<u64> {
    if !data.len().is_multiple_of(4) {
        return None;
    }
    let padding = if data.ends_with("==") {
        2
    } else {
        usize::from(data.ends_with('='))
    };
    u64::try_from((data.len() / 4 * 3).saturating_sub(padding)).ok()
}
