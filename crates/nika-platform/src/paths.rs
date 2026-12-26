//! Where nika keeps its files and where its local channel lives.
//!
//! Every path comes from here (rule 8): home is `HOME` on Unix and `USERPROFILE` on Windows; the
//! config folder is `${NIKA_CONFIG_DIR || XDG_CONFIG_HOME || <home>/.config}/nika` and the state
//! folder `${XDG_STATE_HOME || <home>/.local/state}/nika`, on every OS. An environment value that
//! is empty or not an absolute path counts as unset. The functions here compute names and make no
//! change on disk; [`ensure_private_dir`](crate::private_fs::ensure_private_dir) creates and
//! verifies the folders.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use nika_kernel::ids::ProjectKey;

use crate::fsrules::{NameRules, key_text, without_verbatim_prefix};
use crate::sha::{sha256, sha256_hex};

/// The most bytes a Unix socket path may have. Linux allows 107 and macOS 103 before the NUL, so
/// 100 is safe on both.
pub const MAX_SOCKET_PATH_BYTES: usize = 100;

/// The hint a [`PathsError::SocketPathTooLong`] carries.
const DOCTOR_HINT: &str = "run \"nika doctor\" to see why";

/// The variable that names the home folder: `HOME` on Unix, `USERPROFILE` on Windows.
const HOME_VAR: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// The folder name under the config and the state base, and under a runtime folder.
const NIKA_DIR: &str = "nika";

/// The folder of the socket below the state folder.
const RUN_DIR: &str = "run";

/// The socket's file name.
const SOCKET_FILE: &str = "host.sock";

/// The folders every user can write to. A socket there could be replaced by another user, so the
/// fallback never goes into one. `/private/var/tmp` is where macOS's `/var/tmp` link leads;
/// `/dev/shm` is Linux's world-writable shared memory folder.
const SHARED_TMP: [&str; 5] = [
    "/tmp",
    "/private/tmp",
    "/var/tmp",
    "/private/var/tmp",
    "/dev/shm",
];

/// How many hex digits of a sha256 make a project key and a pipe name.
const KEY_HEX_DIGITS: usize = 16;

/// The folders nika keeps its files in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The config folder: `<base>/nika`, base from `NIKA_CONFIG_DIR`, `XDG_CONFIG_HOME` or
    /// `<home>/.config`.
    pub config: PathBuf,
    /// The state folder: `<base>/nika`, base from `XDG_STATE_HOME` or `<home>/.local/state`.
    pub state: PathBuf,
    /// The folder of the local channel's socket: `<state>/run`.
    pub run: PathBuf,
}

/// Why a path could not be computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathsError {
    /// A default needs the home folder and the environment has none.
    NoHome,
    /// The socket path does not fit in a Unix socket address.
    SocketPathTooLong {
        /// The byte length of the last path that was tried.
        len: usize,
        /// What to run to see the cause.
        hint: &'static str,
    },
    /// A path that must be hashed is not valid UTF-8.
    NotUtf8,
}

impl fmt::Display for PathsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHome => write!(
                f,
                "home folder unknown: {HOME_VAR} is unset, empty or not an absolute path"
            ),
            Self::SocketPathTooLong { len, hint } => write!(
                f,
                "the socket path is {len} bytes, over the limit of {MAX_SOCKET_PATH_BYTES}; {hint}"
            ),
            Self::NotUtf8 => f.write_str("the path is not valid UTF-8"),
        }
    }
}

impl std::error::Error for PathsError {}

impl Paths {
    /// Computes the folders from the environment `env` answers for.
    ///
    /// # Errors
    ///
    /// Returns [`PathsError::NoHome`] when a default is needed and the home variable is unset,
    /// empty or not absolute.
    pub fn resolve(env: &dyn Fn(&str) -> Option<OsString>) -> Result<Self, PathsError> {
        // The home folder is asked for only when a default needs it.
        let home_dir = || home(env).ok_or(PathsError::NoHome);
        let config_base = match absolute_env(env, "NIKA_CONFIG_DIR")
            .or_else(|| absolute_env(env, "XDG_CONFIG_HOME"))
        {
            Some(base) => base,
            None => home_dir()?.join(".config"),
        };
        let state_base = match absolute_env(env, "XDG_STATE_HOME") {
            Some(base) => base,
            None => home_dir()?.join(".local").join("state"),
        };
        let state = state_base.join(NIKA_DIR);
        Ok(Self {
            config: config_base.join(NIKA_DIR),
            run: state.join(RUN_DIR),
            state,
        })
    }

    /// Computes the folders from this process's environment.
    ///
    /// # Errors
    ///
    /// The same as [`resolve`](Self::resolve).
    pub fn from_process_env() -> Result<Self, PathsError> {
        Self::resolve(&|name| std::env::var_os(name))
    }

    /// `<config>/config.json`, the settings, projects and per-project config.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.json")
    }

    /// `<config>/kinds.json`, the user's agent kinds.
    #[must_use]
    pub fn kinds_file(&self) -> PathBuf {
        self.config.join("kinds.json")
    }

    /// `<config>/templates`, the user's templates.
    #[must_use]
    pub fn templates_dir(&self) -> PathBuf {
        self.config.join("templates")
    }

    /// `<state>/backups/<key>`, the backups of the project `key`.
    #[must_use]
    pub fn backups_dir(&self, key: &ProjectKey) -> PathBuf {
        self.state.join("backups").join(key.as_str())
    }

    /// `<state>/hidden.json`, the sessions and folders the user removed from the list.
    #[must_use]
    pub fn hidden_file(&self) -> PathBuf {
        self.state.join("hidden.json")
    }

    /// `<state>/usage`, the token totals of each group.
    #[must_use]
    pub fn usage_dir(&self) -> PathBuf {
        self.state.join("usage")
    }

    /// `<state>/migration`, the copies kept of a config before it was rewritten.
    #[must_use]
    pub fn migration_dir(&self) -> PathBuf {
        self.state.join("migration")
    }
}

/// The user's home folder: `HOME` on Unix and `USERPROFILE` on Windows. `None` when the variable
/// is unset, empty or not an absolute path.
#[must_use]
pub fn home(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    absolute_env(env, HOME_VAR)
}

/// [`home`] of this process's environment.
#[must_use]
pub fn home_from_process_env() -> Option<PathBuf> {
    home(&|name| std::env::var_os(name))
}

/// The value of `name` when it is an absolute path; an unset, empty or relative value is `None`.
fn absolute_env(env: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    env(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// Where the socket goes when the state folder's path is too long for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketFallback {
    /// A folder only this user can use, from the OS; `None` when the OS gives none.
    pub runtime_dir: Option<PathBuf>,
}

impl SocketFallback {
    /// Asks the OS: `$XDG_RUNTIME_DIR` on Linux when it is an absolute path, the user's private
    /// temp folder (`confstr`) on macOS, nothing elsewhere.
    #[must_use]
    pub fn detect() -> Self {
        Self {
            runtime_dir: os_runtime_dir(),
        }
    }
}

/// The path of the host's Unix socket: `<run>/host.sock`, or when that is more than
/// [`MAX_SOCKET_PATH_BYTES`] bytes `<runtime_dir>/nika/host.sock`.
///
/// The fallback is used only when it is an absolute folder with no `..` part outside the shared
/// folders (`/tmp`, `/private/tmp`, `/var/tmp`, `/private/var/tmp`, `/dev/shm`, compared by
/// whole path parts): a runtime folder that fails this counts as none. The state folder is not
/// checked against them: the user may have set it there, and
/// [`ensure_private_dir`](crate::private_fs::ensure_private_dir) checks its owner and mode.
///
/// # Errors
///
/// Returns [`PathsError::SocketPathTooLong`] when neither path fits. Its `len` is the byte
/// length of the last path tried: the fallback's when there was a usable one, else the state
/// folder's.
pub fn unix_socket_path(paths: &Paths, fallback: &SocketFallback) -> Result<PathBuf, PathsError> {
    let primary = paths.run.join(SOCKET_FILE);
    if socket_path_fits(&primary) {
        return Ok(primary);
    }
    let mut len = byte_len(&primary);
    if let Some(dir) = fallback
        .runtime_dir
        .as_deref()
        .filter(|dir| is_private_runtime_dir(dir))
    {
        let candidate = dir.join(NIKA_DIR).join(SOCKET_FILE);
        if socket_path_fits(&candidate) {
            return Ok(candidate);
        }
        len = byte_len(&candidate);
    }
    Err(PathsError::SocketPathTooLong {
        len,
        hint: DOCTOR_HINT,
    })
}

/// The bytes of `path` as the OS stores it.
fn byte_len(path: &Path) -> usize {
    path.as_os_str().as_encoded_bytes().len()
}

/// `path` is at most [`MAX_SOCKET_PATH_BYTES`] bytes.
fn socket_path_fits(path: &Path) -> bool {
    byte_len(path) <= MAX_SOCKET_PATH_BYTES
}

/// `dir` is a folder the fallback socket may go into: absolute, with no `..` part (which could
/// lead into the shared temp from anywhere) and not in or under a shared temp folder.
fn is_private_runtime_dir(dir: &Path) -> bool {
    dir.is_absolute()
        && !dir
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        && !SHARED_TMP.iter().any(|tmp| dir.starts_with(tmp))
}

/// The base name of the Windows pipe for the user with security id `sid` (its string form):
/// `\\.\pipe\nika-` and the first 16 hex digits of the sha256 of `sid`.
#[must_use]
pub fn pipe_base_name(sid: &str) -> String {
    format!(r"\\.\pipe\nika-{}", digest_prefix(sid))
}

/// The key made of `text`: the first 16 hex digits of its sha256.
#[must_use]
pub fn project_key_of_text(text: &str) -> ProjectKey {
    let [
        first,
        second,
        third,
        fourth,
        fifth,
        sixth,
        seventh,
        eighth,
        ..,
    ] = sha256(text.as_bytes());
    ProjectKey::from_digest([first, second, third, fourth, fifth, sixth, seventh, eighth])
}

/// The key of the project whose real path is `realpath`: the first 16 hex digits of the sha256 of
/// the path's [`key_text`] on this OS. Windows folds the case and the verbatim prefix; Unix takes
/// the text as it is.
///
/// # Errors
///
/// Returns [`PathsError::NotUtf8`] when the path is not valid UTF-8.
pub fn project_key_for(realpath: &Path) -> Result<ProjectKey, PathsError> {
    let text = realpath.to_str().ok_or(PathsError::NotUtf8)?;
    Ok(project_key_of_text(&key_text(text, NameRules::HOST)))
}

/// The real path of `path`: every link resolved, the case as on disk, and on Windows without the
/// verbatim prefix.
///
/// # Errors
///
/// The OS's error when the path cannot be resolved (a missing path is `NotFound`).
pub fn real_path(path: &Path) -> io::Result<PathBuf> {
    let real = fs::canonicalize(path)?;
    // A path that is not UTF-8 cannot be rewritten as text and stays as the OS gave it.
    Ok(match real.to_str() {
        Some(text) => PathBuf::from(without_verbatim_prefix(text, NameRules::HOST)),
        None => real,
    })
}

/// The first [`KEY_HEX_DIGITS`] hex digits of the sha256 of `text`.
fn digest_prefix(text: &str) -> String {
    let mut hex = sha256_hex(text.as_bytes());
    hex.truncate(KEY_HEX_DIGITS);
    hex
}

/// The runtime folder the OS gives this user, when it gives one.
#[cfg(target_os = "linux")]
fn os_runtime_dir() -> Option<PathBuf> {
    runtime_dir_from_env(&|name| std::env::var_os(name))
}

/// The runtime folder the OS gives this user, when it gives one.
#[cfg(target_os = "macos")]
fn os_runtime_dir() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let bytes = read_sized_string(&mut confstr_user_temp_dir)?;
    let dir = PathBuf::from(OsString::from_vec(bytes));
    dir.is_absolute().then_some(dir)
}

/// The runtime folder the OS gives this user, when it gives one.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn os_runtime_dir() -> Option<PathBuf> {
    None
}

/// `$XDG_RUNTIME_DIR` from `env`, when it is an absolute path.
#[cfg(any(target_os = "linux", test))]
fn runtime_dir_from_env(env: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    absolute_env(env, "XDG_RUNTIME_DIR")
}

/// The bytes `confstr` is first given room for. The user temp folder is about 50 bytes.
#[cfg(any(target_os = "macos", test))]
const CONFSTR_START_BYTES: usize = 256;

/// The most bytes of a `confstr` value nika accepts (a path is at most 1024).
#[cfg(any(target_os = "macos", test))]
const CONFSTR_MAX_BYTES: usize = 4096;

/// How many times `confstr` is asked: once, and again when the first buffer was too small.
#[cfg(any(target_os = "macos", test))]
const CONFSTR_ATTEMPTS: usize = 3;

/// Reads a NUL-terminated string through `confstr`'s size protocol: `fill` writes into the
/// buffer it is given and returns the size the whole value needs, NUL included. Zero means no
/// value; a size above the buffer means the value was cut and `fill` must be asked again with a
/// buffer of that size. The result has no NUL.
#[cfg(any(target_os = "macos", test))]
fn read_sized_string(fill: &mut dyn FnMut(&mut [u8]) -> usize) -> Option<Vec<u8>> {
    let mut buf = vec![0_u8; CONFSTR_START_BYTES];
    for _ in 0..CONFSTR_ATTEMPTS {
        let need = fill(&mut buf);
        if need == 0 || need > CONFSTR_MAX_BYTES {
            return None;
        }
        if need <= buf.len() {
            let text = buf[..need].strip_suffix(&[0])?;
            return (!text.contains(&0)).then(|| text.to_vec());
        }
        buf = vec![0_u8; need];
    }
    None
}

/// Asks `confstr` for the user's private temp folder (`_CS_DARWIN_USER_TEMP_DIR`): see
/// [`read_sized_string`] for what `buf` and the answer mean.
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "confstr is the only call that returns the user's private temp folder"
)]
fn confstr_user_temp_dir(buf: &mut [u8]) -> usize {
    // SAFETY: `buf` is a live, writable slice, and `confstr` writes at most `buf.len()` bytes
    // into it, the NUL included. It keeps no pointer after it returns.
    unsafe {
        libc::confstr(
            libc::_CS_DARWIN_USER_TEMP_DIR,
            buf.as_mut_ptr().cast::<libc::c_char>(),
            buf.len(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::testing::TempDir;

    /// A closure over a map: the only environment the path logic sees in a test.
    fn env(pairs: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.as_os_str().to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    /// An absolute path by the rules of the OS under test: `/name` or `C:\name`.
    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!(r"C:\{name}"))
        } else {
            PathBuf::from(format!("/{name}"))
        }
    }

    /// The home variable of another OS, which must not count.
    const OTHER_HOME_VAR: &str = if cfg!(windows) { "HOME" } else { "USERPROFILE" };

    #[test]
    fn pos_defaults_from_home() {
        let h = abs("h");
        let p = Paths::resolve(&env(&[(HOME_VAR, &h)])).unwrap();
        assert_eq!(p.config, h.join(".config").join("nika"));
        assert_eq!(p.state, h.join(".local").join("state").join("nika"));
        assert_eq!(p.run, p.state.join("run"));
    }

    #[test]
    fn pos_nika_config_dir_then_xdg() {
        let (h, c, x, s) = (abs("h"), abs("c"), abs("x"), abs("s"));
        let both = Paths::resolve(&env(&[
            (HOME_VAR, &h),
            ("NIKA_CONFIG_DIR", &c),
            ("XDG_CONFIG_HOME", &x),
        ]))
        .unwrap();
        assert_eq!(both.config, c.join("nika"));
        let xdg = Paths::resolve(&env(&[(HOME_VAR, &h), ("XDG_CONFIG_HOME", &x)])).unwrap();
        assert_eq!(xdg.config, x.join("nika"));
        let state = Paths::resolve(&env(&[(HOME_VAR, &h), ("XDG_STATE_HOME", &s)])).unwrap();
        assert_eq!(state.state, s.join("nika"));
        assert_eq!(state.run, s.join("nika").join("run"));
        // The two folders are chosen apart: a state variable never moves the config folder.
        assert_eq!(state.config, h.join(".config").join("nika"));
    }

    #[test]
    fn pos_home_is_needed_only_for_a_default() {
        let (c, s) = (abs("c"), abs("s"));
        let p = Paths::resolve(&env(&[("NIKA_CONFIG_DIR", &c), ("XDG_STATE_HOME", &s)])).unwrap();
        assert_eq!(p.config, c.join("nika"));
        assert_eq!(p.state, s.join("nika"));
    }

    #[test]
    fn neg_relative_or_empty_values_are_ignored() {
        let h = abs("h");
        for bad in ["rel", "", "./x", "~/x"] {
            let bad = Path::new(bad);
            let p = Paths::resolve(&env(&[
                (HOME_VAR, &h),
                ("NIKA_CONFIG_DIR", bad),
                ("XDG_CONFIG_HOME", bad),
                ("XDG_STATE_HOME", bad),
            ]))
            .unwrap();
            assert_eq!(p.config, h.join(".config").join("nika"), "{bad:?}");
            assert_eq!(
                p.state,
                h.join(".local").join("state").join("nika"),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn neg_a_bad_nika_config_dir_falls_through_to_xdg() {
        let (h, x) = (abs("h"), abs("x"));
        let p = Paths::resolve(&env(&[
            (HOME_VAR, &h),
            ("NIKA_CONFIG_DIR", Path::new("rel")),
            ("XDG_CONFIG_HOME", &x),
        ]))
        .unwrap();
        assert_eq!(p.config, x.join("nika"));
    }

    #[test]
    fn neg_no_home() {
        assert!(matches!(Paths::resolve(&env(&[])), Err(PathsError::NoHome)));
    }

    #[test]
    fn neg_relative_or_empty_home_is_no_home() {
        for bad in ["rel", "", "~"] {
            assert!(
                matches!(
                    Paths::resolve(&env(&[(HOME_VAR, Path::new(bad))])),
                    Err(PathsError::NoHome)
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn neg_one_default_without_home_is_no_home() {
        let c = abs("c");
        // The config folder is set, the state folder needs the home folder.
        assert!(matches!(
            Paths::resolve(&env(&[("NIKA_CONFIG_DIR", &c)])),
            Err(PathsError::NoHome)
        ));
        let s = abs("s");
        assert!(matches!(
            Paths::resolve(&env(&[("XDG_STATE_HOME", &s)])),
            Err(PathsError::NoHome)
        ));
    }

    #[test]
    fn neg_the_home_variable_of_another_os_does_not_count() {
        let h = abs("h");
        assert!(matches!(
            Paths::resolve(&env(&[(OTHER_HOME_VAR, &h)])),
            Err(PathsError::NoHome)
        ));
    }

    #[test]
    fn pos_errors_say_what_is_wrong() {
        assert!(PathsError::NoHome.to_string().contains(HOME_VAR));
        let long = PathsError::SocketPathTooLong {
            len: 101,
            hint: DOCTOR_HINT,
        }
        .to_string();
        assert!(long.contains("101") && long.contains("100"), "{long}");
        assert!(long.contains("nika doctor"), "{long}");
        assert!(PathsError::NotUtf8.to_string().contains("UTF-8"));
        let boxed: Box<dyn std::error::Error> = Box::new(PathsError::NoHome);
        assert_eq!(boxed.to_string(), PathsError::NoHome.to_string());
    }

    // The socket path is pure path logic, but its tests use Unix paths such as `/tmp`.
    #[cfg(unix)]
    mod socket {
        use super::*;

        /// The bytes `/host.sock` adds to the run folder.
        const SOCK_SUFFIX: usize = "/host.sock".len();
        /// The bytes `/nika/host.sock` adds to the runtime folder.
        const FALLBACK_SUFFIX: usize = "/nika/host.sock".len();
        const SHARED_TMP: [&str; 5] = [
            "/tmp",
            "/private/tmp",
            "/var/tmp",
            "/private/var/tmp",
            "/dev/shm",
        ];

        /// A folder path of exactly `len` bytes.
        fn folder_of_len(len: usize) -> PathBuf {
            PathBuf::from(format!("/{}", "r".repeat(len - 1)))
        }

        /// Paths whose `run` folder is `run`. Only `run` matters to the socket path.
        fn paths_with_run(run: PathBuf) -> Paths {
            Paths {
                config: PathBuf::from("/c"),
                state: PathBuf::from("/s"),
                run,
            }
        }

        fn with_runtime(dir: &str) -> SocketFallback {
            SocketFallback {
                runtime_dir: Some(PathBuf::from(dir)),
            }
        }

        const NONE: SocketFallback = SocketFallback { runtime_dir: None };

        fn bytes(p: &Path) -> usize {
            p.as_os_str().as_encoded_bytes().len()
        }

        #[test]
        fn pos_socket_in_run_when_it_fits() {
            let run = folder_of_len(MAX_SOCKET_PATH_BYTES - SOCK_SUFFIX);
            let p = paths_with_run(run.clone());
            for fallback in [NONE, with_runtime("/r")] {
                let sock = unix_socket_path(&p, &fallback).unwrap();
                assert_eq!(sock, run.join("host.sock"));
                assert_eq!(bytes(&sock), 100);
            }
        }

        #[test]
        fn pos_short_state_path_uses_run_and_ignores_the_runtime_dir() {
            let p = Paths::resolve(&env(&[(HOME_VAR, &abs("h"))])).unwrap();
            let sock = unix_socket_path(&p, &with_runtime("/r")).unwrap();
            assert_eq!(sock, p.run.join("host.sock"));
        }

        #[test]
        fn pos_long_path_uses_the_runtime_dir() {
            let run = folder_of_len(MAX_SOCKET_PATH_BYTES - SOCK_SUFFIX + 1);
            let sock = unix_socket_path(&paths_with_run(run), &with_runtime("/r")).unwrap();
            assert_eq!(sock, PathBuf::from("/r/nika/host.sock"));
        }

        #[test]
        fn pos_fallback_of_exactly_100_bytes_is_used() {
            let long = paths_with_run(folder_of_len(200));
            let dir = folder_of_len(MAX_SOCKET_PATH_BYTES - FALLBACK_SUFFIX);
            let fallback = SocketFallback {
                runtime_dir: Some(dir.clone()),
            };
            let sock = unix_socket_path(&long, &fallback).unwrap();
            assert_eq!(sock, dir.join("nika").join("host.sock"));
            assert_eq!(bytes(&sock), 100);
        }

        #[test]
        fn pos_a_user_set_state_under_tmp_is_not_refused_here() {
            // `ensure_private_dir` checks the owner and mode of a state folder the user chose.
            let p = paths_with_run(PathBuf::from("/tmp/n1/run"));
            assert_eq!(
                unix_socket_path(&p, &NONE).unwrap(),
                PathBuf::from("/tmp/n1/run/host.sock")
            );
        }

        #[test]
        fn neg_long_state_path_without_runtime_dir_refuses() {
            let p = paths_with_run(folder_of_len(MAX_SOCKET_PATH_BYTES - SOCK_SUFFIX + 1));
            assert!(matches!(
                unix_socket_path(&p, &SocketFallback { runtime_dir: None }),
                Err(PathsError::SocketPathTooLong {
                    len: 101,
                    hint: "run \"nika doctor\" to see why"
                })
            ));
        }

        #[test]
        fn neg_fallback_that_is_too_long_refuses() {
            let long = paths_with_run(folder_of_len(200));
            let dir = folder_of_len(MAX_SOCKET_PATH_BYTES - FALLBACK_SUFFIX + 1);
            let fallback = SocketFallback {
                runtime_dir: Some(dir),
            };
            // `len` is the length of the last path tried: the fallback's 101 bytes.
            assert!(matches!(
                unix_socket_path(&long, &fallback),
                Err(PathsError::SocketPathTooLong {
                    len: 101,
                    hint: "run \"nika doctor\" to see why"
                })
            ));
        }

        #[test]
        fn neg_a_runtime_dir_in_the_shared_tmp_counts_as_none() {
            let long = paths_with_run(folder_of_len(200));
            for tmp in SHARED_TMP {
                for dir in [tmp.to_owned(), format!("{tmp}/u1"), format!("{tmp}/u1/u2")] {
                    // No usable fallback, so `len` is the state path's: the folder and its file.
                    assert!(
                        matches!(
                            unix_socket_path(&long, &with_runtime(&dir)),
                            Err(PathsError::SocketPathTooLong { len, .. })
                                if len == 200 + SOCK_SUFFIX
                        ),
                        "{dir}"
                    );
                }
            }
        }

        #[test]
        fn pos_names_that_only_start_like_a_tmp_folder_are_not_the_shared_tmp() {
            let long = paths_with_run(folder_of_len(200));
            for dir in [
                "/tmpfoo",
                "/var/tmpx",
                "/private/tmp2",
                "/dev/shmx",
                "/dev/shmem",
                "/var/folders/zz/T/",
            ] {
                let sock = unix_socket_path(&long, &with_runtime(dir)).unwrap();
                assert_eq!(sock, Path::new(dir).join("nika").join("host.sock"), "{dir}");
            }
        }

        #[test]
        fn neg_a_relative_runtime_dir_counts_as_none() {
            let long = paths_with_run(folder_of_len(200));
            for dir in ["rel", "", "./r", "r/nika"] {
                assert!(
                    matches!(
                        unix_socket_path(&long, &with_runtime(dir)),
                        Err(PathsError::SocketPathTooLong { .. })
                    ),
                    "{dir:?}"
                );
            }
        }

        #[test]
        fn neg_a_runtime_dir_with_parent_parts_counts_as_none() {
            // `/run/user/1/../../../tmp` is the shared tmp whatever its first parts say.
            let long = paths_with_run(folder_of_len(200));
            for dir in ["/run/user/1/../../../tmp", "/r/..", "/../r"] {
                assert!(
                    matches!(
                        unix_socket_path(&long, &with_runtime(dir)),
                        Err(PathsError::SocketPathTooLong { .. })
                    ),
                    "{dir}"
                );
            }
        }

        #[test]
        fn neg_no_socket_path_under_shared_tmp() {
            // Long state paths of every length around the limit, with each kind of runtime dir:
            // none, the shared tmp and its look-alikes, a good one and one that is too long.
            let runtimes = [
                None,
                Some("/tmp"),
                Some("/tmp/u1"),
                Some("/private/tmp/u1"),
                Some("/var/tmp/u1"),
                Some("/private/var/tmp/u1"),
                Some("/dev/shm/u1"),
                Some("/run/user/1000"),
                Some("/var/folders/zz/T/"),
            ];
            let too_long_runtime = folder_of_len(120);
            for len in 80..=130 {
                let p = paths_with_run(folder_of_len(len));
                let mut fallbacks: Vec<SocketFallback> = runtimes
                    .iter()
                    .map(|r| SocketFallback {
                        runtime_dir: r.map(PathBuf::from),
                    })
                    .collect();
                fallbacks.push(SocketFallback {
                    runtime_dir: Some(too_long_runtime.clone()),
                });
                for fallback in &fallbacks {
                    if let Ok(sock) = unix_socket_path(&p, fallback) {
                        assert!(bytes(&sock) <= MAX_SOCKET_PATH_BYTES, "{sock:?}");
                        for tmp in SHARED_TMP {
                            assert!(!sock.starts_with(tmp), "{sock:?} under {tmp}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pos_file_names_follow_the_folders() {
        let h = abs("h");
        let p = Paths::resolve(&env(&[(HOME_VAR, &h)])).unwrap();
        let config = h.join(".config").join("nika");
        let state = h.join(".local").join("state").join("nika");
        assert_eq!(p.config_file(), config.join("config.json"));
        assert_eq!(p.kinds_file(), config.join("kinds.json"));
        assert_eq!(p.templates_dir(), config.join("templates"));
        let key = ProjectKey::parse("111b1182b4b056ca").unwrap();
        assert_eq!(
            p.backups_dir(&key),
            state.join("backups").join("111b1182b4b056ca")
        );
        assert_eq!(p.migration_dir(), state.join("migration"));
        assert_eq!(p.hidden_file(), state.join("hidden.json"));
        assert_eq!(p.usage_dir(), state.join("usage"));
    }

    #[test]
    fn neg_the_removed_list_is_in_the_state_folder_and_not_the_config_folder() {
        let (h, c, s) = (abs("h"), abs("c"), abs("s"));
        let p = Paths::resolve(&env(&[
            (HOME_VAR, &h),
            ("NIKA_CONFIG_DIR", &c),
            ("XDG_STATE_HOME", &s),
        ]))
        .unwrap();
        assert_eq!(p.hidden_file(), s.join("nika").join("hidden.json"));
        assert!(!p.hidden_file().starts_with(&p.config));
    }

    #[test]
    fn pos_file_names_follow_nika_config_dir_and_xdg_state() {
        let (h, c, s) = (abs("h"), abs("c"), abs("s"));
        let p = Paths::resolve(&env(&[
            (HOME_VAR, &h),
            ("NIKA_CONFIG_DIR", &c),
            ("XDG_STATE_HOME", &s),
        ]))
        .unwrap();
        assert_eq!(p.config_file(), c.join("nika").join("config.json"));
        assert_eq!(p.migration_dir(), s.join("nika").join("migration"));
    }

    #[test]
    fn pos_home_is_the_absolute_home_variable() {
        let h = abs("h");
        assert_eq!(home(&env(&[(HOME_VAR, &h)])), Some(h));
    }

    #[test]
    fn pos_home_from_process_env_reads_the_process() {
        assert_eq!(
            home_from_process_env(),
            home(&|name| std::env::var_os(name))
        );
    }

    #[test]
    fn neg_home_of_an_empty_relative_or_other_os_variable_is_none() {
        let h = abs("h");
        for pairs in [
            &[][..],
            &[(HOME_VAR, Path::new(""))],
            &[(HOME_VAR, Path::new("rel"))],
            &[(OTHER_HOME_VAR, h.as_path())],
        ] {
            assert_eq!(home(&env(pairs)), None);
        }
    }

    #[cfg(windows)]
    #[test]
    fn pos_file_names_on_windows_use_the_profile() {
        let p = Paths::resolve(&env(&[("USERPROFILE", Path::new(r"C:\h"))])).unwrap();
        assert_eq!(
            p.config_file(),
            PathBuf::from(r"C:\h\.config\nika\config.json")
        );
    }

    #[test]
    fn pos_pipe_base_name() {
        assert_eq!(
            pipe_base_name("S-1-5-21-1111111111-1111111111-1111111111-1001"),
            r"\\.\pipe\nika-df1d666f767c7d51"
        );
    }

    #[test]
    fn neg_pipe_base_name_differs_per_user_and_hides_the_sid() {
        let a = pipe_base_name("S-1-5-21-1111111111-1111111111-1111111111-1001");
        let b = pipe_base_name("S-1-5-21-1111111111-1111111111-1111111111-1002");
        assert_ne!(a, b);
        assert_eq!(
            a,
            pipe_base_name("S-1-5-21-1111111111-1111111111-1111111111-1001")
        );
        assert!(!a.contains("1111111111"));
        assert_eq!(a.len(), r"\\.\pipe\nika-".len() + 16);
    }

    #[test]
    fn pos_project_key_for() {
        assert_eq!(
            project_key_for(Path::new("/work/demo")).unwrap().as_str(),
            "111b1182b4b056ca"
        );
    }

    #[test]
    fn neg_project_key_for_differs_per_path_and_is_not_normalized() {
        let a = project_key_for(Path::new("/work/demo")).unwrap();
        let b = project_key_for(Path::new("/work/demo2")).unwrap();
        let c = project_key_for(Path::new("/work/demo/")).unwrap();
        assert_ne!(a, b);
        // The caller passes a real path; the key is the hash of exactly the text given.
        assert_ne!(a, c);
    }

    #[test]
    fn neg_project_key_for_non_utf8() {
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStrExt;
            PathBuf::from(std::ffi::OsStr::from_bytes(b"/work/\xff\xfe"))
        };
        #[cfg(windows)]
        let path = {
            use std::os::windows::ffi::OsStringExt;
            PathBuf::from(OsString::from_wide(&[0x2f, 0xd800, 0x2f]))
        };
        assert!(matches!(project_key_for(&path), Err(PathsError::NotUtf8)));
    }

    #[cfg(unix)]
    #[test]
    fn pos_project_key_for_keeps_the_case_on_unix() {
        assert_eq!(
            project_key_for(Path::new("/work/Demo")).unwrap().as_str(),
            "b31eeb685b5e1ae5"
        );
    }

    #[cfg(windows)]
    #[test]
    fn pos_project_key_for_folds_the_spellings_of_one_windows_path() {
        for text in [r"C:\Work\Demo", r"c:\work\demo", r"\\?\C:\Work\Demo"] {
            assert_eq!(
                project_key_for(Path::new(text)).unwrap().as_str(),
                "28657313b6abe2e2",
                "{text}"
            );
        }
    }

    #[test]
    fn pos_real_path_is_the_canonical_path_with_the_case_kept() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("Demo");
        std::fs::create_dir(&dir).unwrap();
        let real = real_path(&dir).unwrap();
        assert_eq!(real.file_name(), Some("Demo".as_ref()));
        assert!(!real.to_str().unwrap().starts_with(r"\\?\"), "{real:?}");
        #[cfg(unix)]
        assert_eq!(real, std::fs::canonicalize(&dir).unwrap());
    }

    #[test]
    fn neg_real_path_of_a_missing_path_is_an_error() {
        let tmp = TempDir::new().unwrap();
        let error = real_path(&tmp.path().join("gone")).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn pos_xdg_runtime_dir_when_absolute() {
        let r = abs("r");
        assert_eq!(
            runtime_dir_from_env(&env(&[("XDG_RUNTIME_DIR", &r)])),
            Some(r)
        );
    }

    #[test]
    fn neg_xdg_runtime_dir_unset_empty_or_relative_is_none() {
        assert_eq!(runtime_dir_from_env(&env(&[])), None);
        for bad in ["", "rel", "./r"] {
            assert_eq!(
                runtime_dir_from_env(&env(&[("XDG_RUNTIME_DIR", Path::new(bad))])),
                None,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn pos_sized_string_that_fits() {
        let value = b"/var/folders/zz/T/\0";
        let got = read_sized_string(&mut |buf| {
            buf[..value.len()].copy_from_slice(value);
            value.len()
        });
        assert_eq!(got.as_deref(), Some(&b"/var/folders/zz/T/"[..]));
    }

    #[test]
    fn pos_sized_string_asks_again_with_the_size_it_was_told() {
        let mut sizes = Vec::new();
        let got = read_sized_string(&mut |buf| {
            sizes.push(buf.len());
            let need = 300;
            if buf.len() < need {
                // What confstr does with a small buffer: a cut value, NUL-terminated.
                buf.fill(b'a');
                if let Some(last) = buf.last_mut() {
                    *last = 0;
                }
            } else {
                buf[..need - 1].fill(b'a');
                buf[need - 1] = 0;
            }
            need
        });
        assert_eq!(got, Some(vec![b'a'; 299]));
        assert_eq!(sizes.len(), 2);
        assert!(sizes[0] < 300);
        assert_eq!(sizes[1], 300);
    }

    #[test]
    fn neg_sized_string_no_value() {
        assert_eq!(read_sized_string(&mut |_| 0), None);
    }

    #[test]
    fn neg_sized_string_without_a_terminating_nul() {
        let got = read_sized_string(&mut |buf| {
            buf[..3].copy_from_slice(b"/ab");
            3
        });
        assert_eq!(got, None);
    }

    #[test]
    fn neg_sized_string_with_a_nul_inside() {
        let got = read_sized_string(&mut |buf| {
            buf[..5].copy_from_slice(b"/a\0b\0");
            5
        });
        assert_eq!(got, None);
    }

    #[test]
    fn neg_sized_string_that_is_absurdly_large_is_not_allocated() {
        let mut calls = 0;
        let got = read_sized_string(&mut |_| {
            calls += 1;
            usize::MAX
        });
        assert_eq!(got, None);
        assert_eq!(calls, 1);
    }

    #[test]
    fn neg_sized_string_that_keeps_growing_gives_up() {
        let mut calls = 0_usize;
        let got = read_sized_string(&mut |buf| {
            calls += 1;
            buf.len() + 1
        });
        assert_eq!(got, None);
        assert_eq!(calls, CONFSTR_ATTEMPTS);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn pos_detect_gives_the_users_private_temp_folder_on_macos() {
        // `detect` reads the OS (confstr), not the process environment.
        let dir = SocketFallback::detect().runtime_dir.unwrap();
        assert!(dir.is_absolute(), "{dir:?}");
        for tmp in SHARED_TMP {
            assert!(!dir.starts_with(tmp), "{dir:?}");
        }
        assert!(bytes_of(&dir) + "/nika/host.sock".len() <= MAX_SOCKET_PATH_BYTES);
    }

    #[cfg(target_os = "macos")]
    fn bytes_of(p: &Path) -> usize {
        p.as_os_str().as_encoded_bytes().len()
    }
}
