//! What is shown of one installed plugin: a few fields of its manifest, the options it asks for
//! that are not secret, and what it brings, counted from names (rule 4).
//!
//! Every file of a plugin is agent-writable. Its folder is judged by its real path strictly inside
//! `plugins/cache`, again after each read. The manifest is the one file opened. No path, hook,
//! server definition or secret option leaves this module, in an answer or in an error.

use std::fmt;
use std::fs::{self, DirEntry, FileType};
use std::io;
use std::path::Path;

use nika_kernel::ids::PluginName;
use nika_kernel::text::clean;
use nika_kernel::view::{Components, OptionKind, PluginInfo, PluginOption};
use nika_platform::paths::real_path;
use nika_platform::private_fs::FsError;
use nika_platform::safe_read::{is_real_dir, read_bounded};
use nika_platform::user::Owner;
use serde_json::{Map, Value};

use crate::dirs::ClaudeDir;

/// The most bytes of a manifest.
const MANIFEST_BYTES: u64 = 65_536;
/// The most entries of one component folder that are looked at.
const ENTRIES_MAX: usize = 200;
/// The most option keys looked at.
const OPTIONS_MAX: usize = 50;
/// The most choices of an option.
const CHOICES_MAX: usize = 20;
/// The most characters of an option key.
const KEY_MAX: usize = 64;
/// The most characters of a name or an author.
const NAME_MAX: usize = 100;
/// The most characters of a title.
const TITLE_MAX: usize = 100;
/// The most characters of a description.
const DESCRIPTION_MAX: usize = 300;
/// The most characters of a default or a choice.
const VALUE_MAX: usize = 200;

/// Why a plugin gives no info. It holds no path and no text of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoError {
    /// No plugin of that id is installed.
    NotInstalled,
    /// It has no folder inside `plugins/cache`.
    NoCache,
    /// Its manifest is not read.
    Refused(ManifestRefusal),
}

/// Why a manifest is not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestRefusal {
    /// The manifest, its folder or the plugin's folder is a link, or became one.
    Link,
    /// `.claude-plugin` is not a folder.
    NotAFolder,
    /// The manifest is not a regular file with one link.
    NotRegular,
    /// The manifest is another user's.
    ForeignOwner,
    /// The manifest is over 64 KiB.
    TooLarge,
    /// The manifest is not a JSON object.
    NotAManifest,
    /// The manifest cannot be read.
    Unreadable,
}

impl fmt::Display for InfoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => f.write_str("the plugin is not installed"),
            Self::NoCache => f.write_str("the plugin has no folder in the cache"),
            Self::Refused(why) => write!(f, "the plugin's manifest is not read: {why:?}"),
        }
    }
}

impl std::error::Error for InfoError {}

/// What is shown of the plugin `id`. `project` is the folder asked about.
///
/// # Errors
///
/// [`InfoError::NotInstalled`] and [`InfoError::NoCache`] as [`super::installed`] and
/// [`super::folders`] find it, else [`InfoError::Refused`].
pub fn info(
    dir: &ClaudeDir,
    owner: &Owner,
    id: &PluginName,
    project: Option<&Path>,
) -> Result<PluginInfo, InfoError> {
    info_with(dir, owner, id, project, &|_| {})
}

/// [`info`] with a hook where a test changes a folder: it runs after the checks of a file or a
/// folder and before it is read.
fn info_with(
    dir: &ClaudeDir,
    owner: &Owner,
    id: &PluginName,
    project: Option<&Path>,
    before: &dyn Fn(&Path),
) -> Result<PluginInfo, InfoError> {
    let installed = super::installed(dir, owner, project)
        .into_iter()
        .find(|row| row.id == *id)
        .ok_or(InfoError::NotInstalled)?;
    let cache = super::cache(dir).ok_or(InfoError::NoCache)?;
    let folder = super::folders(dir, owner)
        .into_iter()
        .find(|folder| folder.id == *id)
        .ok_or(InfoError::NoCache)?
        .path;
    let manifest = read_manifest(&folder, &cache, owner, before)?;
    let components = components(&folder, manifest.as_ref(), before);
    still_there(&folder, &cache)?;

    let field = |name: &str| manifest.as_ref().and_then(|manifest| manifest.get(name));
    let (options, options_sensitive, options_more) = options(field("userConfig"));
    let author = field("author").and_then(|author| match author {
        Value::Object(author) => author.get("name"),
        other => Some(other),
    });
    let plugin = id.as_str().split('@').next().unwrap_or_default();
    Ok(PluginInfo {
        id: id.clone(),
        installed,
        manifest: manifest.is_some(),
        name: text_of(field("name"), NAME_MAX).unwrap_or_else(|| plugin.to_owned()),
        version: text_of(field("version"), super::VERSION_MAX),
        description: text_of(field("description"), DESCRIPTION_MAX),
        author: text_of(author, NAME_MAX),
        components,
        options,
        options_sensitive,
        options_more,
    })
}

/// The plugin's folder is still the real folder inside the cache that was judged.
fn still_there(folder: &Path, cache: &Path) -> Result<(), InfoError> {
    let real = real_path(folder).ok();
    if real.is_some_and(|real| real == folder && super::is_inside(&real, cache)) {
        Ok(())
    } else {
        Err(InfoError::Refused(ManifestRefusal::Link))
    }
}

fn refusal_of(error: FsError) -> ManifestRefusal {
    match error {
        FsError::Link => ManifestRefusal::Link,
        FsError::NotADir => ManifestRefusal::NotAFolder,
        FsError::NotRegular => ManifestRefusal::NotRegular,
        FsError::ForeignOwner => ManifestRefusal::ForeignOwner,
        FsError::TooLarge => ManifestRefusal::TooLarge,
        _ => ManifestRefusal::Unreadable,
    }
}

/// The manifest; `None` when the plugin has none.
fn read_manifest(
    plugin: &Path,
    cache: &Path,
    owner: &Owner,
    before: &dyn Fn(&Path),
) -> Result<Option<Map<String, Value>>, InfoError> {
    let folder = plugin.join(".claude-plugin");
    let refused = |why| Err(InfoError::Refused(why));
    match fs::symlink_metadata(&folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return refused(ManifestRefusal::Unreadable),
        Ok(meta) if meta.file_type().is_symlink() => return refused(ManifestRefusal::Link),
        Ok(meta) if !meta.is_dir() => return refused(ManifestRefusal::NotAFolder),
        Ok(_) if !is_real_dir(&folder) => return refused(ManifestRefusal::Link),
        Ok(_) => {}
    }
    let file = folder.join("plugin.json");
    before(&file);
    let read = read_bounded(&file, MANIFEST_BYTES, owner);
    // A folder swapped for a link since it was judged would have let the read leave the cache.
    still_there(plugin, cache)?;
    if !is_real_dir(&folder) {
        return refused(ManifestRefusal::Link);
    }
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(FsError::Io(io::ErrorKind::NotFound)) => return Ok(None),
        Err(error) => return refused(refusal_of(error)),
    };
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    match serde_json::from_slice(text) {
        Ok(Value::Object(manifest)) => Ok(Some(manifest)),
        _ => refused(ManifestRefusal::NotAManifest),
    }
}

/// What the plugin in `plugin` brings. Nothing but names and kinds is looked at.
fn components(
    plugin: &Path,
    manifest: Option<&Map<String, Value>>,
    before: &dyn Fn(&Path),
) -> Components {
    let declares = |key| manifest.is_some_and(|manifest| manifest.contains_key(key));
    let count = |folder: &str, keep| count(&plugin.join(folder), keep, before);
    let hooks = plugin.join("hooks");
    Components {
        skills: count("skills", is_skill),
        commands: count("commands", is_markdown),
        agents: count("agents", is_markdown),
        hooks: declares("hooks") || (is_real_dir(&hooks) && is_present(&hooks.join("hooks.json"))),
        mcp: declares("mcpServers") || is_present(&plugin.join(".mcp.json")),
        lsp: declares("lspServers") || is_present(&plugin.join(".lsp.json")),
    }
}

/// How many of the first [`ENTRIES_MAX`] entries of the real folder `dir` pass `keep`; none for
/// a link or a folder that is not there.
fn count(dir: &Path, keep: fn(&DirEntry, FileType) -> bool, before: &dyn Fn(&Path)) -> u32 {
    if !is_real_dir(dir) {
        return 0;
    }
    before(dir);
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let found = entries
        .take(ENTRIES_MAX)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| keep(entry, kind)))
        .count();
    // A folder swapped for a link while it was listed counts nothing.
    if !is_real_dir(dir) {
        return 0;
    }
    u32::try_from(found).unwrap_or(u32::MAX)
}

/// A folder that holds a `SKILL.md`.
fn is_skill(entry: &DirEntry, kind: FileType) -> bool {
    kind.is_dir() && is_present(&entry.path().join("SKILL.md"))
}

/// A name that ends in `.md` and is neither a folder nor a link.
fn is_markdown(entry: &DirEntry, kind: FileType) -> bool {
    let name = entry.file_name();
    !kind.is_dir() && !kind.is_symlink() && name.to_string_lossy().strip_suffix(".md").is_some()
}

/// Something that is neither a folder nor a link is at `path`. It is not opened.
fn is_present(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_dir() && !meta.file_type().is_symlink())
}

fn text_of(value: Option<&Value>, max: usize) -> Option<String> {
    clean(value?.as_str()?, max)
}

/// The options that are not secret, how many are, and how many keys were not looked at.
fn options(config: Option<&Value>) -> (Vec<PluginOption>, u32, u32) {
    let Some(config) = config.and_then(Value::as_object) else {
        return (Vec::new(), 0, 0);
    };
    let mut shown = Vec::new();
    let mut sensitive = 0;
    for (key, value) in config.iter().take(OPTIONS_MAX) {
        let Some(value) = value.as_object().filter(|_| is_key(key)) else {
            continue;
        };
        // Before anything else of it is read.
        if !matches!(value.get("sensitive"), None | Some(Value::Bool(false))) {
            sensitive += 1;
            continue;
        }
        shown.extend(option(key, value));
    }
    let more = config.len().saturating_sub(OPTIONS_MAX);
    (shown, sensitive, u32::try_from(more).unwrap_or(u32::MAX))
}

/// `^[A-Za-z_][A-Za-z0-9_]{0,63}$`.
fn is_key(key: &str) -> bool {
    key.len() <= KEY_MAX
        && key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// An option that is not secret; `None` for one of a kind nika does not know.
fn option(key: &str, value: &Map<String, Value>) -> Option<PluginOption> {
    let kind = match value.get("type")?.as_str()? {
        "string" => OptionKind::String,
        "number" => OptionKind::Number,
        "boolean" => OptionKind::Boolean,
        "directory" => OptionKind::Directory,
        "file" => OptionKind::File,
        _ => return None,
    };
    let default = value.get("default").and_then(|default| match default {
        Value::String(text) => clean(text, VALUE_MAX),
        Value::Number(_) | Value::Bool(_) => clean(&default.to_string(), VALUE_MAX),
        _ => None,
    });
    let choices = value.get("options").and_then(Value::as_array);
    let choices = choices
        .into_iter()
        .flatten()
        .filter_map(|choice| text_of(Some(choice), VALUE_MAX))
        .take(CHOICES_MAX)
        .collect();
    Some(PluginOption {
        key: key.to_owned(),
        kind,
        title: text_of(value.get("title"), TITLE_MAX),
        description: text_of(value.get("description"), DESCRIPTION_MAX),
        required: value.get("required") == Some(&Value::Bool(true)),
        default,
        choices,
    })
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
