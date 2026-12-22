//! The demo project of the tests: a folder that is absolute on the OS the tests run on, and its
//! key. Nothing of it is on disk.

use nika_kernel::ids::ProjectKey;

/// The folder of the demo project.
pub(crate) const DIR: &str = if cfg!(windows) {
    r"C:\work\demo"
} else {
    "/work/demo"
};

/// The key of [`DIR`]. On Unix it is pinned, so a change of the key's rule shows.
pub(crate) fn key() -> ProjectKey {
    if cfg!(windows) {
        key_for(DIR)
    } else {
        ProjectKey::parse("111b1182b4b056ca").unwrap()
    }
}

/// The folder `name` beside [`DIR`], and its key.
pub(crate) fn sibling(name: &str) -> (String, ProjectKey) {
    let dir = format!("{}{name}", DIR.strip_suffix("demo").unwrap());
    let key = key_for(&dir);
    (dir, key)
}

fn key_for(dir: &str) -> ProjectKey {
    nika_platform::paths::project_key_for(std::path::Path::new(dir)).unwrap()
}
