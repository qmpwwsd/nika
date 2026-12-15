//! A release build (no `test-fakes`) of `nika _host` knows no test keys. The file is empty when the
//! feature is on, so run it with `cargo test -p nika-cli --test release`.

#![cfg(not(feature = "test-fakes"))]

#[allow(dead_code, reason = "this test uses only a part of the shared helper")]
mod common;

use common::{Sandbox, TestResult};

#[test]
fn neg_release_build_refuses_test_config_before_anything_is_created() -> TestResult {
    let sandbox = Sandbox::new()?;
    let output = sandbox.nika(&["_host", "--test-config", "{}"]).output()?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(2), "stderr: {stderr}");
    assert_eq!(stderr.lines().count(), 1, "stderr: {stderr}");
    assert!(!sandbox.state_dir().exists());
    Ok(())
}
