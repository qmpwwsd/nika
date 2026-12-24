//! Opens a web address in the user's browser: the only code of nika that starts another program
//! for a link. No shell and no `PATH` takes part.

use std::io;

/// Opens `url` in the user's browser.
///
/// Only `https://` followed by letters, digits and `. _ - / :` is opened.
///
/// # Errors
///
/// [`io::ErrorKind::InvalidInput`] for any other address, with nothing started; otherwise the
/// system refused to start the browser.
pub fn open_https(url: &str) -> io::Result<()> {
    if !plain_https(url) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a plain https address",
        ));
    }
    open(url)
}

/// `https://` and then only characters that no system reads as anything but a part of an address.
fn plain_https(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-/:".contains(&byte))
    })
}

/// The program and its one argument: `/usr/bin/open` on macOS, else the first `xdg-open` of a
/// fixed list that `exists`.
#[cfg(any(unix, test))]
fn unix_argv(url: &str, macos: bool, exists: impl Fn(&str) -> bool) -> Option<[String; 2]> {
    let program = if macos {
        "/usr/bin/open"
    } else {
        ["/usr/bin/xdg-open", "/usr/local/bin/xdg-open"]
            .into_iter()
            .find(|path| exists(path))?
    };
    Some([program.to_owned(), url.to_owned()])
}

#[cfg(unix)]
fn open(url: &str) -> io::Result<()> {
    use std::process::{Command, Stdio};

    let exists = |path: &str| std::path::Path::new(path).is_file();
    let [program, address] = unix_argv(url, cfg!(target_os = "macos"), exists)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no program opens links"))?;
    let mut child = Command::new(program)
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Waited for on its own thread, so it does not stay as a dead process. When no thread can be
    // made the link is open all the same: the child is then neither killed nor waited for, and it
    // stays as a dead process entry until this program ends.
    let waiter = std::thread::Builder::new().spawn(move || child.wait());
    drop(waiter);
    Ok(())
}

/// `ShellExecuteW` wants COM on its thread, so it gets a thread of its own, and the caller waits
/// for its answer.
#[cfg(windows)]
fn open(url: &str) -> io::Result<()> {
    let address = url.to_owned();
    std::thread::Builder::new()
        .spawn(move || shell_execute(&address))?
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("the link could not be opened")))
}

#[cfg(windows)]
fn shell_execute(url: &str) -> io::Result<()> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
    #[allow(unsafe_code, reason = "COM is started only through a foreign function")]
    // SAFETY: the call takes no pointer, and this thread is new, so no other apartment is set.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    #[allow(unsafe_code, reason = "ShellExecuteW has no safe form")]
    // SAFETY: `wide` ends in a zero and lives until the call has returned, the verb is a constant
    // and no window, parameter or folder is passed.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if com.is_ok() {
        #[allow(unsafe_code, reason = "the pair of the CoInitializeEx above")]
        // SAFETY: called on the thread whose CoInitializeEx succeeded, once.
        unsafe {
            CoUninitialize();
        }
    }
    // Microsoft's page: a result above 32 is success.
    if result.0.addr() > 32 {
        Ok(())
    } else {
        Err(io::Error::other("the link could not be opened"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::*;

    #[test]
    fn neg_anything_but_a_plain_https_address_starts_nothing() {
        for bad in [
            "",
            "https://",
            "calc.exe",
            "file:///etc/hosts",
            "http://claude.ai/code",
            "HTTPS://claude.ai/code",
            " https://claude.ai/code",
            "https://claude.ai/code session",
            "https://claude.ai/code\"",
            "https://claude.ai/code\0",
            "https://claude.ai/code\n",
            "https://claude.ai/code?x=1",
            "https://claude.ai/code#x",
            "https://claude.ai/code&calc.exe",
            "https://claude.ai/code%20",
            "https://claude.ai/code\\x",
            "https://claude.ai/code\u{e9}",
        ] {
            let kind = open_https(bad).map_err(|error| error.kind());
            assert_eq!(kind, Err(ErrorKind::InvalidInput), "{bad:?}");
        }
    }

    #[test]
    fn pos_a_plain_https_address_passes_the_check() {
        // The check alone: opening would start a browser.
        assert!(plain_https("https://claude.ai/code/session_aaaa"));
        assert!(plain_https("https://a.example:1/x_y-z.w/"));
    }

    #[test]
    fn pos_the_unix_argv_is_fixed() {
        let url = "https://claude.ai/code/session_aaaa";
        let argv = |program: &str| Some([program.to_owned(), url.to_owned()]);
        assert_eq!(unix_argv(url, true, |_| false), argv("/usr/bin/open"));
        assert_eq!(unix_argv(url, false, |_| true), argv("/usr/bin/xdg-open"));
        let local = |path: &str| path == "/usr/local/bin/xdg-open";
        assert_eq!(
            unix_argv(url, false, local),
            argv("/usr/local/bin/xdg-open")
        );
    }

    #[test]
    fn neg_without_xdg_open_nothing_is_run() {
        assert_eq!(unix_argv("https://claude.ai/", false, |_| false), None);
    }
}
