//! The fake window: the page of `ui/dev` over its own fake host. No code path to a host.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
use tauri::{Assets, Manager, Runtime, WebviewWindowBuilder, Wry};

const ID: &str = "io.github.qmpwwsd.nika.fakes";

/// The files of `ui/dev` and `ui/src`, read once, by the address `ui/dev/preview.js` gives them.
pub(crate) struct DevAssets(BTreeMap<String, Vec<u8>>);

impl DevAssets {
    /// `src` answers at `/` and `dev` under `/dev/`; `/index.html` is the fake's page.
    fn from_dirs(dev: &Path, src: &Path) -> Self {
        let mut files = BTreeMap::new();
        read_under(src, "/", &mut files);
        read_under(dev, "/dev/", &mut files);
        files.remove("/index.html");
        if let Some(page) = files.get("/dev/index.html").cloned() {
            files.insert("/index.html".to_owned(), page);
        }
        Self(files)
    }
}

/// Adds each file under `dir`. A symlink is neither a file nor a folder here.
fn read_under(dir: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let address = format!("{prefix}{}", name.to_string_lossy());
        if kind.is_dir() {
            read_under(&entry.path(), &format!("{address}/"), files);
        } else if kind.is_file()
            && let Ok(bytes) = fs::read(entry.path())
        {
            files.insert(address, bytes);
        }
    }
}

impl<R: Runtime> Assets<R> for DevAssets {
    fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
        self.0
            .get(key.as_ref())
            .map(|bytes| Cow::Borrowed(bytes.as_slice()))
    }

    fn iter(&self) -> Box<AssetsIter<'_>> {
        Box::new(
            self.0
                .iter()
                .map(|(key, bytes)| (Cow::Borrowed(key.as_str()), Cow::Borrowed(bytes.as_slice()))),
        )
    }

    fn csp_hashes(&self, _html: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
        Box::new(std::iter::empty())
    }
}

/// The app's context with the fake's pages and an id of its own.
pub(crate) fn context() -> tauri::Context<Wry> {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui");
    let mut context = crate::context::<Wry>();
    let assets = DevAssets::from_dirs(&ui.join("dev"), &ui.join("src"));
    context.set_assets(Box::new(assets));
    ID.clone_into(&mut context.config_mut().identifier);
    context
}

/// Writes each title of the page to stderr: the smoke test reads it to see that the page's script
/// ran.
pub(crate) fn watch_title<R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'_, R, M>,
) -> WebviewWindowBuilder<'_, R, M> {
    builder.on_document_title_changed(|_, title| {
        let _ = writeln!(std::io::stderr(), "nika-fakes: title {title}");
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tauri::Assets;
    use tauri::utils::assets::AssetKey;

    use super::*;

    fn keys(assets: &DevAssets) -> Vec<String> {
        assets.0.keys().cloned().collect()
    }

    fn body(assets: &DevAssets, key: &str) -> Option<Vec<u8>> {
        let key = AssetKey::from(key);
        Assets::<tauri::Wry>::get(assets, &key).map(std::borrow::Cow::into_owned)
    }

    /// A folder of its own under the system's temp folder, removed again when dropped.
    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nika-app-{name}-{}", std::process::id()));
            for folder in ["dev", "src/app"] {
                assert!(fs::create_dir_all(path.join(folder)).is_ok());
            }
            Self(path)
        }

        fn write(&self, file: &str, text: &str) {
            assert!(fs::write(self.0.join(file), text).is_ok());
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn pos_the_paths_are_those_of_the_preview() {
        let temp = Temp::new("paths");
        temp.write("dev/index.html", "fake page");
        temp.write("dev/main.js", "main");
        temp.write("src/index.html", "real page");
        temp.write("src/app/boot.js", "boot");
        let assets = DevAssets::from_dirs(&temp.0.join("dev"), &temp.0.join("src"));
        assert_eq!(
            keys(&assets),
            [
                "/app/boot.js",
                "/dev/index.html",
                "/dev/main.js",
                "/index.html"
            ]
        );
        assert_eq!(body(&assets, "/index.html"), Some(b"fake page".to_vec()));
        assert_eq!(body(&assets, "/app/boot.js"), Some(b"boot".to_vec()));
    }

    #[cfg(unix)]
    #[test]
    fn neg_a_symlink_is_neither_a_file_nor_a_folder() {
        let temp = Temp::new("links");
        temp.write("dev/index.html", "fake page");
        temp.write("outside", "not served");
        for (target, name) in [("outside", "src/file.js"), ("dev", "src/folder")] {
            assert!(std::os::unix::fs::symlink(temp.0.join(target), temp.0.join(name)).is_ok());
        }
        let assets = DevAssets::from_dirs(&temp.0.join("dev"), &temp.0.join("src"));
        assert_eq!(keys(&assets), ["/dev/index.html", "/index.html"]);
        assert_eq!(body(&assets, "/file.js"), None);
        assert_eq!(body(&assets, "/../outside"), None);
    }

    #[test]
    fn pos_the_fake_window_serves_the_repository_pages_under_its_own_id() {
        let context = context();
        assert_eq!(context.config().identifier, "io.github.qmpwwsd.nika.fakes");
        let page = context.assets().get(&AssetKey::from("/index.html"));
        let page = page.map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        assert!(page.is_some_and(|page| page.contains("/dev/main.js")));
        let script = context.assets().get(&AssetKey::from("/dev/main.js"));
        assert!(script.is_some());
    }
}
