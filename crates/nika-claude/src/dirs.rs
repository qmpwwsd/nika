//! Where Claude keeps the files nika reads (rule 8): the folder `CLAUDE_CONFIG_DIR` names, else
//! `.claude` in the home folder. Nothing here touches the disk.

use std::ffi::OsString;
use std::path::PathBuf;

use nika_platform::paths;

/// Claude's folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeDir {
    root: PathBuf,
}

impl ClaudeDir {
    /// An absolute `CLAUDE_CONFIG_DIR`, else `<home>/.claude`, as `env` answers. A relative or
    /// empty variable is ignored. `None` when the home folder is needed and unknown.
    #[must_use]
    pub fn resolve(env: &dyn Fn(&str) -> Option<OsString>) -> Option<Self> {
        env("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| paths::home(env).map(|home| home.join(".claude")))
            .map(Self::at)
    }

    /// The folder at `root`.
    #[must_use]
    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    /// `sessions`, the registry of running processes.
    #[must_use]
    pub fn sessions(&self) -> PathBuf {
        self.root.join("sessions")
    }

    /// `projects`, the transcripts.
    #[must_use]
    pub fn projects(&self) -> PathBuf {
        self.root.join("projects")
    }

    /// `plugins`, the installed plugins.
    #[must_use]
    pub fn plugins(&self) -> PathBuf {
        self.root.join("plugins")
    }

    /// `commands`, the user's own commands.
    #[must_use]
    pub fn commands(&self) -> PathBuf {
        self.root.join("commands")
    }

    /// `skills`, the user's own skills.
    #[must_use]
    pub fn skills(&self) -> PathBuf {
        self.root.join("skills")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::ClaudeDir;

    const HOME_VAR: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

    /// A closure over a map: the only environment the test lets the code see.
    fn env(pairs: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.as_os_str().to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    /// An absolute path by the rules of the OS under test.
    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!(r"C:\{name}"))
        } else {
            PathBuf::from(format!("/{name}"))
        }
    }

    #[test]
    fn pos_claude_dir_is_the_variable_else_the_home() {
        let set = env(&[("CLAUDE_CONFIG_DIR", &abs("c")), (HOME_VAR, &abs("h"))]);
        assert_eq!(ClaudeDir::resolve(&set).unwrap().root, abs("c"));
        let home = env(&[(HOME_VAR, &abs("h"))]);
        assert_eq!(
            ClaudeDir::resolve(&home).unwrap().root,
            abs("h").join(".claude")
        );
    }

    #[test]
    fn pos_the_folders_below_the_root() {
        let dir = ClaudeDir::at(abs("c"));
        assert_eq!(dir.root, abs("c"));
        assert_eq!(dir.sessions(), abs("c").join("sessions"));
        assert_eq!(dir.projects(), abs("c").join("projects"));
        assert_eq!(dir.plugins(), abs("c").join("plugins"));
        assert_eq!(dir.commands(), abs("c").join("commands"));
        assert_eq!(dir.skills(), abs("c").join("skills"));
    }

    #[test]
    fn neg_a_relative_or_empty_variable_is_ignored_and_no_home_is_none() {
        for bad in ["rel", "", "./x", "~/x"] {
            let set = env(&[("CLAUDE_CONFIG_DIR", Path::new(bad)), (HOME_VAR, &abs("h"))]);
            assert_eq!(
                ClaudeDir::resolve(&set).unwrap().root,
                abs("h").join(".claude"),
                "{bad:?}"
            );
        }
        assert_eq!(ClaudeDir::resolve(&env(&[])), None);
        assert_eq!(
            ClaudeDir::resolve(&env(&[("CLAUDE_CONFIG_DIR", Path::new("rel"))])),
            None
        );
    }
}
