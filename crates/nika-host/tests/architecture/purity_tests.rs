//! The tests of the purity rules of the kernel, the screen and the domains.

use crate::{DOMAIN, check, spot, spots};

/// A source of `nika-kernel` and one of `nika-screen`.
const KERNEL_SRC: &str = "crates/nika-kernel/src/x.rs";
const SCREEN_SRC: &str = "crates/nika-screen/src/y.rs";

#[test]
fn neg_kernel_uses_the_os() {
    let text = r#"
use std::os::unix::net::UnixStream;
fn f() {
    let _ = std::env::var("X");
    std::thread::spawn(|| ());
    let _ = Instant::now();
    let _ = SystemTime::now();
    let _ = std::io::stdout();
    let _ = std::hash::RandomState::new();
}
"#;
    let v = check(&[(KERNEL_SRC, text)]).unwrap();
    let at = |line| spot(KERNEL_SRC, line, "kernel-screen-purity");
    assert_eq!(spots(&v), [at(2), at(4), at(5), at(6), at(7), at(8), at(9)]);
    let details: Vec<&str> = v.iter().map(|x| x.detail.as_str()).collect();
    assert_eq!(
        details,
        [
            "std::os::unix::net::UnixStream",
            "std::env::var",
            "std::thread::spawn",
            "Instant::now",
            "SystemTime::now",
            "std::io::stdout",
            "std::hash::RandomState::new",
        ]
    );
}

#[test]
fn pos_kernel_read_write_traits_pass() {
    let text = r"
use std::io::{self, Cursor, ErrorKind, Read, Write};
fn f<R: Read, W: Write>(_: R, _: W) -> io::Result<Cursor<Vec<u8>>> {
    Err(io::Error::from(io::ErrorKind::Other))
}
";
    // Domain, kernel and screen share the list of OS paths.
    let v = check(&[(DOMAIN, text), (KERNEL_SRC, text), (SCREEN_SRC, text)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_screen_uses_the_clock() {
    let text =
        "fn f() {\n    let _ = std::time::Instant::now();\n    let _ = SystemTime::now();\n}\n";
    let v = check(&[(SCREEN_SRC, text)]).unwrap();
    let at = |line| spot(SCREEN_SRC, line, "kernel-screen-purity");
    // A full clock path counts once.
    assert_eq!(spots(&v), [at(2), at(3)]);
}

#[test]
fn neg_domain_uses_stdout_or_random_state() {
    let text = r"
use std::io::stdin;
fn f() {
    let _ = std::io::stderr();
    let _ = std::hash::RandomState::new();
}
";
    let v = check(&[(DOMAIN, text)]).unwrap();
    let at = |line| spot(DOMAIN, line, "domain-purity");
    assert_eq!(spots(&v), [at(2), at(4), at(5)]);
}

#[test]
fn neg_io_stdout_through_a_module_import_is_caught() {
    // `use std::io;` is free (for `Read` and `Write`), so the streams are found by their last
    // segments, as the clock is.
    let text = r"
use std::io;
fn f() {
    let _ = io::stdout();
    let _ = io::stdin();
    let _ = io::stderr();
}
";
    let v = check(&[(DOMAIN, text), (KERNEL_SRC, text), (SCREEN_SRC, text)]).unwrap();
    let domain = |line| spot(DOMAIN, line, "domain-purity");
    let kernel = |line| spot(KERNEL_SRC, line, "kernel-screen-purity");
    let screen = |line| spot(SCREEN_SRC, line, "kernel-screen-purity");
    assert_eq!(
        spots(&v),
        [
            domain(4),
            domain(5),
            domain(6),
            kernel(4),
            kernel(5),
            kernel(6),
            screen(4),
            screen(5),
            screen(6),
        ]
    );
    assert_eq!(v[0].detail, "io::stdout");
}

#[test]
fn neg_hash_map_random_state_is_caught() {
    let text = r"
use std::collections::hash_map::RandomState;
use std::collections::hash_map;
fn f() {
    let _ = hash_map::RandomState::new();
    let _ = std::collections::hash_map::RandomState::default();
}
";
    let v = check(&[(DOMAIN, text), (KERNEL_SRC, text)]).unwrap();
    let domain = |line| spot(DOMAIN, line, "domain-purity");
    let kernel = |line| spot(KERNEL_SRC, line, "kernel-screen-purity");
    assert_eq!(
        spots(&v),
        [
            domain(2),
            domain(5),
            domain(6),
            kernel(2),
            kernel(5),
            kernel(6)
        ]
    );
    assert_eq!(v[0].detail, "std::collections::hash_map::RandomState");
}

#[test]
fn pos_io_and_hash_map_modules_without_a_stream_or_seed_pass() {
    let text = r"
use std::collections::{HashMap, hash_map};
use std::io;
fn f(m: &mut HashMap<u8, u8>) -> io::Result<hash_map::Entry<'_, u8, u8>> {
    Err(io::Error::from(io::ErrorKind::Other))
}
";
    let v = check(&[(DOMAIN, text), (KERNEL_SRC, text), (SCREEN_SRC, text)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}
