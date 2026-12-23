//! The slash commands and skills of Claude, the user, the project and the installed plugins.
//!
//! Every folder here is agent-writable. Of a file only its head is read (rule 4), and only the
//! five header keys leave the scan; a body never does and no path does. The project's half goes
//! through [`ProjectRoot`], which follows no link. The user's own folders may be links (dotfile
//! managers make them), and a plugin's folders are judged by their real path inside
//! `plugins/cache`, again after each read. A file itself is never a link.
//!
//! Over 400 lines: the walk of the three sources and the two ways a folder is read share its
//! limits and are easier to check side by side.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use nika_kernel::ids::{CommandName, PluginName};
use nika_kernel::text::clean;
use nika_kernel::view::CommandRow;
use nika_platform::paths::real_path;
use nika_platform::project_fs::{LIST_READ_MAX, NodeKind, ProjectRoot};
use nika_platform::safe_read::open_regular;
use nika_platform::user::Owner;

use crate::dirs::ClaudeDir;
use crate::front_matter::{HEAD_MAX, Header, parse};
use crate::plugins;

mod builtin;
#[cfg(test)]
mod tests;

use builtin::BUILTINS;

/// The most files of one folder, by name.
const FILES_MAX: usize = 200;
/// The most files one scan opens, whatever they turn out to hold.
const OPENS_MAX: usize = 2000;
/// The most rows of a scan, the built-ins included.
const ROWS_MAX: usize = 1000;
/// The most characters of a description or an argument hint.
const TEXT_MAX: usize = 200;
/// The header keys that leave the scan (rule 4).
const KEYS: [&str; 5] = [
    "name",
    "description",
    "argument-hint",
    "user-invocable",
    "disable-model-invocation",
];

/// Where the folders are.
#[derive(Debug, Clone, Copy)]
pub struct Places<'a> {
    /// Claude's folder: the user's own files and the plugins.
    pub claude: &'a ClaudeDir,
    /// The project, when there is one that may be read.
    pub project: Option<&'a ProjectRoot>,
}

/// Where a command or skill comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Claude's folder.
    User,
    /// The project's `.claude`.
    Project,
    /// An installed plugin.
    Plugin(PluginName),
}

/// A skill folder whose `SKILL.md` could be read, hidden ones included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillFile {
    /// The folder's name.
    pub folder: String,
    /// Where it is.
    pub source: Source,
    /// The five header keys; never [`Header::Unclosed`].
    pub header: Header,
}

/// What one scan found.
#[derive(Debug)]
pub struct Scan {
    /// The rows in the order they were found, the built-ins (no source) first.
    rows: Vec<(Option<Source>, CommandRow)>,
    skills: Vec<SkillFile>,
    #[cfg(test)]
    opens: usize,
}

impl Scan {
    /// The skill folders.
    #[must_use]
    pub fn skills(&self) -> &[SkillFile] {
        &self.skills
    }
}

/// Reads the folders of `places`: at most 200 files a folder and 2,000 opened in all, only those
/// `owner` owns. At most 1,000 rows are kept, the plugins' giving way first.
#[must_use]
pub fn scan(places: &Places<'_>, owner: &Owner) -> Scan {
    scan_with(places, owner, &|_| {})
}

/// [`scan`] with a hook where a test changes a folder: it runs after the checks of a file and
/// before the file is opened.
fn scan_with(places: &Places<'_>, owner: &Owner, after_check: &dyn Fn(&Path)) -> Scan {
    let mut walk = Walk {
        owner,
        after_check,
        opens: 0,
        seen: HashSet::new(),
        scan: Scan {
            rows: builtins(),
            skills: Vec::new(),
            #[cfg(test)]
            opens: 0,
        },
    };
    walk.source(
        &Source::User,
        &Folder::Disk {
            commands: places.claude.commands(),
            skills: places.claude.skills(),
            boundary: None,
        },
    );
    if let Some(root) = places.project {
        walk.source(&Source::Project, &Folder::Project(root));
    }
    walk.plugins(places.claude);
    let mut found = walk.scan;
    found.rows.truncate(ROWS_MAX);
    #[cfg(test)]
    {
        found.opens = walk.opens;
    }
    found
}

/// The rows of `scan` in the order they are shown: the project's, the user's, those of the
/// plugins in `applied`, the built-ins, then those of every other plugin. Inside a group the
/// order of the scan stays, so the plugins come in the order they are installed.
#[must_use]
pub fn order(scan: &Scan, applied: &[PluginName]) -> Vec<CommandRow> {
    let group = |source: &Option<Source>| match source {
        Some(Source::Project) => 0,
        Some(Source::User) => 1,
        Some(Source::Plugin(id)) if applied.contains(id) => 2,
        None => 3,
        Some(Source::Plugin(_)) => 4,
    };
    let mut rows: Vec<_> = scan.rows.iter().collect();
    rows.sort_by_key(|(source, _)| group(source));
    rows.into_iter().map(|(_, row)| row.clone()).collect()
}

fn builtins() -> Vec<(Option<Source>, CommandRow)> {
    BUILTINS
        .iter()
        .map(|&(name, description, argument_hint, dialog)| {
            let row = CommandRow {
                name: name.to_owned(),
                description: Some(description.to_owned()),
                argument_hint: argument_hint.map(str::to_owned),
                source: "builtin".to_owned(),
                dialog,
            };
            (None, row)
        })
        .collect()
}

/// The `commands` and `skills` folders of one source.
enum Folder<'a> {
    /// On disk, links followed; under a `boundary` they must lead inside it.
    Disk {
        commands: PathBuf,
        skills: PathBuf,
        boundary: Option<&'a Path>,
    },
    /// The project's `.claude`, no link followed.
    Project(&'a ProjectRoot),
}

/// One scan under way.
struct Walk<'a> {
    owner: &'a Owner,
    after_check: &'a dyn Fn(&Path),
    opens: usize,
    /// The names taken: of one user or project source, or of all plugins.
    seen: HashSet<String>,
    scan: Scan,
}

impl Walk<'_> {
    fn spent(&self) -> bool {
        self.opens >= OPENS_MAX
    }

    fn plugins(&mut self, claude: &ClaudeDir) {
        let Some(cache) = plugins::cache(claude) else {
            return;
        };
        self.seen.clear();
        for plugin in plugins::folders(claude, self.owner) {
            if self.spent() {
                break;
            }
            let folder = Folder::Disk {
                commands: plugin.path.join("commands"),
                skills: plugin.path.join("skills"),
                boundary: Some(&cache),
            };
            self.files(&Source::Plugin(plugin.id), &folder);
        }
    }

    /// The files of a source whose names are its own.
    fn source(&mut self, source: &Source, folder: &Folder<'_>) {
        self.seen.clear();
        self.files(source, folder);
    }

    /// Skills first, so that a skill beats a command of its name.
    fn files(&mut self, source: &Source, folder: &Folder<'_>) {
        for name in folder.skill_folders() {
            if self.spent() {
                return;
            }
            self.opens += 1;
            let Some(header) = folder.skill_header(&name, self.owner, self.after_check) else {
                continue;
            };
            self.row(source, &header, &name);
            self.scan.skills.push(SkillFile {
                folder: name,
                source: source.clone(),
                header,
            });
        }
        for file in folder.command_files() {
            if self.spent() {
                return;
            }
            self.opens += 1;
            let header = folder.command_header(&file, self.owner, self.after_check);
            if let (Some(header), Some(stem)) = (header, file.strip_suffix(".md")) {
                self.row(source, &header, stem);
            }
        }
    }

    /// Adds the row of a file, unless it is hidden, its name does not hold or is taken.
    fn row(&mut self, source: &Source, header: &Header, fallback: &str) {
        let none = BTreeMap::new();
        let fields = match header {
            Header::Fields(fields) => fields,
            _ => &none,
        };
        let text = |key: &str| fields.get(key).and_then(|v| clean(v, TEXT_MAX));
        let hidden = fields
            .get("user-invocable")
            .is_some_and(|v| v.eq_ignore_ascii_case("false"));
        let name = fields.get("name").filter(|name| !name.is_empty());
        let name = name.map_or(fallback, String::as_str);
        if hidden || CommandName::parse(name).is_err() {
            return;
        }
        let (name, label) = match source {
            Source::User => (name.to_owned(), "user"),
            Source::Project => (name.to_owned(), "project"),
            Source::Plugin(id) => {
                let plugin = id.as_str().split('@').next().unwrap_or_default();
                (format!("{plugin}:{name}"), plugin)
            }
        };
        if !self.seen.insert(name.clone()) {
            return;
        }
        let row = CommandRow {
            name,
            description: text("description"),
            argument_hint: text("argument-hint"),
            source: label.to_owned(),
            dialog: false,
        };
        self.scan.rows.push((Some(source.clone()), row));
    }
}

impl Folder<'_> {
    fn skill_folders(&self) -> Vec<String> {
        match self {
            Self::Disk {
                skills, boundary, ..
            } => judged(skills, *boundary).map_or_else(Vec::new, |dir| {
                listed(&dir, FILES_MAX, &|kind| kind.is_dir() || kind.is_symlink())
            }),
            Self::Project(root) => project_names(root, ".claude/skills", NodeKind::Folder, ""),
        }
    }

    fn command_files(&self) -> Vec<String> {
        match self {
            Self::Disk {
                commands, boundary, ..
            } => judged(commands, *boundary).map_or_else(Vec::new, |dir| {
                let mut files = listed(&dir, LIST_READ_MAX, &fs::FileType::is_file);
                files.retain(|name| name.strip_suffix(".md").is_some());
                files.truncate(FILES_MAX);
                files
            }),
            Self::Project(root) => project_names(root, ".claude/commands", NodeKind::File, ".md"),
        }
    }

    fn skill_header(&self, folder: &str, owner: &Owner, hook: &dyn Fn(&Path)) -> Option<Header> {
        match self {
            Self::Disk {
                skills, boundary, ..
            } => {
                let dir = judged(&judged(skills, *boundary)?.join(folder), *boundary)?;
                disk_header(&dir.join("SKILL.md"), *boundary, owner, hook)
            }
            Self::Project(root) => {
                let rel = format!(".claude/skills/{folder}/SKILL.md");
                project_header(root, &rel, hook)
            }
        }
    }

    fn command_header(&self, file: &str, owner: &Owner, hook: &dyn Fn(&Path)) -> Option<Header> {
        match self {
            Self::Disk {
                commands, boundary, ..
            } => {
                let path = judged(commands, *boundary)?.join(file);
                disk_header(&path, *boundary, owner, hook)
            }
            Self::Project(root) => project_header(root, &format!(".claude/commands/{file}"), hook),
        }
    }
}

/// `path` as it is read: itself without a `boundary`, else its real path, which must be inside.
fn judged(path: &Path, boundary: Option<&Path>) -> Option<PathBuf> {
    let Some(boundary) = boundary else {
        return Some(path.to_path_buf());
    };
    let real = real_path(path).ok()?;
    plugins::is_inside(&real, boundary).then_some(real)
}

/// The first `max` names by name, of those of the first [`LIST_READ_MAX`] entries of `dir`
/// whose kind is `wanted` (a link is not followed). A name that is not Unicode is left out.
fn listed(dir: &Path, max: usize, wanted: &dyn Fn(&fs::FileType) -> bool) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .take(LIST_READ_MAX)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| wanted(&kind)))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort_unstable();
    names.truncate(max);
    names
}

fn project_names(root: &ProjectRoot, rel: &str, wanted: NodeKind, suffix: &str) -> Vec<String> {
    let Ok(entries) = root.list(rel, LIST_READ_MAX) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|(name, kind)| *kind == wanted && name.ends_with(suffix))
        .map(|(name, _)| name)
        .take(FILES_MAX)
        .collect()
}

/// The header of the head of a file on disk. Under a `boundary` the file's folder is judged
/// again after the read: a folder swapped for a link since the first judgement would have let the
/// read leave the boundary.
fn disk_header(
    path: &Path,
    boundary: Option<&Path>,
    owner: &Owner,
    hook: &dyn Fn(&Path),
) -> Option<Header> {
    hook(path);
    let head = open_regular(path, owner).ok()?.read_at(0, HEAD_MAX).ok()?;
    if boundary.is_some() {
        judged(path.parent()?, boundary)?;
    }
    header_of(&head)
}

fn project_header(root: &ProjectRoot, rel: &str, hook: &dyn Fn(&Path)) -> Option<Header> {
    hook(Path::new(rel));
    let head = root.read_head(rel, u64::try_from(HEAD_MAX).ok()?).ok()?;
    header_of(&head)
}

/// The header of `head` with only the keys that may leave; `None` for one that is not closed.
fn header_of(head: &[u8]) -> Option<Header> {
    match parse(&String::from_utf8_lossy(head)) {
        Header::Unclosed => None,
        Header::None => Some(Header::None),
        Header::Fields(mut fields) => {
            fields.retain(|key, _| KEYS.contains(&key.as_str()));
            Some(Header::Fields(fields))
        }
    }
}
