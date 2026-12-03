use crate::document::supports_path;
use std::{borrow::Cow, path::Path};
use url::Url;

// MuPDF passes URIs with lowercase schemes through the EPUB link loader.
pub const DOCUMENT_LINK: &str = "sae://document/";

pub fn web_url(value: &str) -> Option<Url> {
    let (scheme, _) = value.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || value.chars().any(char::is_control)
    {
        return None;
    }
    Url::parse(value).ok()
}

pub fn relative_document(value: &str) -> Option<(Cow<'_, str>, Option<Cow<'_, str>>)> {
    let (path, fragment) = value.split_once('#').unwrap_or((value, ""));
    let path = percent_decode(path)?;
    if path.starts_with(['/', '\\'])
        || path.contains([':', '?'])
        || path.chars().any(char::is_control)
        || !supports_path(Path::new(path.as_ref()))
    {
        return None;
    }
    let fragment = if !fragment.is_empty()
        && Path::new(path.as_ref())
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    {
        Some(percent_decode(fragment)?)
    } else {
        None
    };
    Some((path, fragment))
}

pub(crate) fn heading_slug(value: &str) -> String {
    let mut slug = String::with_capacity(value.len());
    for word in value.split_whitespace() {
        if !slug.is_empty() {
            slug.push('-');
        }
        slug.extend(
            word.chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '\u{0300}'..='\u{036f}'))
                .flat_map(char::to_lowercase),
        );
    }
    slug
}

pub(crate) fn heading_id(anchor: &str) -> String {
    // ASCII ids survive the EPUB parser and can be reconstructed across files.
    let digest = blake3::hash(anchor.as_bytes()).to_hex();
    format!("heading-{}", &digest[..24])
}

pub(crate) fn percent_decode(value: &str) -> Option<Cow<'_, str>> {
    if !value.contains('%') {
        return Some(Cow::Borrowed(value));
    }
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = bytes.get(i + 1..i + 3)?;
            let high = (pair[0] as char).to_digit(16)?;
            let low = (pair[1] as char).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(decoded).ok().map(Cow::Owned)
}
