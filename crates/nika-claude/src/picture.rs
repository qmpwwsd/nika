//! The pictures nika shows: PNG, JPEG, GIF and WebP, told apart by their magic bytes.
//!
//! A transcript can be written by an agent, so a declared type is never trusted alone. SVG and
//! every other type is refused. The rules are those of `src/image.js` of 0.x.

use std::fmt;

use nika_kernel::base64::decode;
use nika_kernel::view::ImageType;
use serde_json::Value;

use crate::transcript::lines::object;

/// The most decoded bytes of a picture.
pub const IMAGE_MAX: u64 = 8_388_608;
/// The most base64 characters that can decode to [`IMAGE_MAX`] bytes.
pub const B64_MAX: usize = 11_184_812;

/// A picture out of a transcript.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// What it is: what its bytes show, and what it was declared as.
    pub kind: ImageType,
    /// The decoded bytes.
    pub bytes: Vec<u8>,
}

// By hand, so that the picture reaches no log.
impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picture")
            .field("kind", &self.kind)
            .field("size", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

/// Why there is no picture. None of them says anything about the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureError {
    /// The reference names no picture.
    NotThere,
    /// What it names is not one of the four types, or its bytes are not what it declares.
    NotImage,
    /// It, or its line, is over the size limit.
    TooLarge,
}

/// The picture that `line` holds at content block `block` and, for a tool result, part `part`.
pub(crate) fn in_line(line: &[u8], block: u32, part: Option<u16>) -> Result<Picture, PictureError> {
    let line = object(line).ok_or(PictureError::NotThere)?;
    if !matches!(
        line.get("type").and_then(Value::as_str),
        Some("user" | "assistant")
    ) {
        return Err(PictureError::NotThere);
    }
    let content = line.get("message").and_then(|m| m.get("content"));
    let mut found = content
        .and_then(Value::as_array)
        .and_then(|blocks| blocks.get(usize::try_from(block).ok()?));
    if let Some(part) = part {
        found = found
            .filter(|block| is_of(block, "tool_result"))
            .and_then(|block| block.get("content")?.as_array()?.get(usize::from(part)));
    }
    let image = found.filter(|block| is_of(block, "image"));
    checked(image.ok_or(PictureError::NotThere)?)
}

fn is_of(block: &Value, kind: &str) -> bool {
    block.get("type").and_then(Value::as_str) == Some(kind)
}

/// The picture of one `image` block, checked in the order of `checkImageBlock` of 0.x.
fn checked(block: &Value) -> Result<Picture, PictureError> {
    let source = block.get("source").ok_or(PictureError::NotImage)?;
    let string = |key| source.get(key).and_then(Value::as_str);
    let kind = string("media_type")
        .filter(|_| string("type") == Some("base64"))
        .and_then(declared)
        .ok_or(PictureError::NotImage)?;
    let data = string("data").ok_or(PictureError::NotImage)?;
    if data.len() > B64_MAX {
        return Err(PictureError::TooLarge);
    }
    let bytes = decode(data).ok_or(PictureError::NotImage)?;
    if bytes.len() as u64 > IMAGE_MAX {
        return Err(PictureError::TooLarge);
    }
    if sniff(&bytes) != Some(kind) {
        return Err(PictureError::NotImage);
    }
    Ok(Picture { kind, bytes })
}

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
