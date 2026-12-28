//! The rule `typing`: there is one road to an agent's terminal, and it is the guarded writer.

use std::fs;

use crate::rules::{self, Violation};
use crate::{check, spot, spots, workspace_root};

const WRITER: &str = "crates/nika-host/src/features/sessions/app/writer.rs";
const TERMINAL: &str = "crates/nika-host/src/features/sessions/app/terminal.rs";
const PTY: &str = "crates/nika-host/src/features/sessions/infra/pty.rs";
const OTHER_APP: &str = "crates/nika-host/src/features/sessions/app/other.rs";
const OTHER_INFRA: &str = "crates/nika-host/src/features/sessions/infra/other.rs";
const VIEWERS: &str = "crates/nika-host/src/features/sessions/app/viewers.rs";
const STREAM: &str = "crates/nika-host/src/features/control/app/stream.rs";

fn typing(violations: Vec<Violation>) -> Vec<Violation> {
    let typed = |v: &Violation| v.rule == "typing";
    violations.into_iter().filter(typed).collect()
}

#[test]
fn pos_the_workspace_types_only_through_the_guarded_writer() {
    let found = typing(rules::check_workspace(&workspace_root()));
    assert!(found.is_empty(), "{found:#?}");

    // The one named exception writes ConPTY's cursor answer and nothing else (R-9.3).
    let file = workspace_root().join("crates/nika-platform/src/pty/cursor_reply.rs");
    let text = fs::read_to_string(file).unwrap();
    let shipped = text.split("#[cfg(test)]").next().unwrap();
    assert_eq!(shipped.matches(".write_all(").count(), 1);
    assert!(shipped.contains(".write_all(ANSWER)"));
    assert!(shipped.contains(r#"const ANSWER: &[u8] = b"\x1b[1;1R";"#));
}

#[test]
fn neg_a_type_raw_or_take_writer_outside_its_file_is_found() {
    let found = check(&[
        (
            OTHER_APP,
            "//! x\nfn f(t: &T) {\n    t.type_raw(b\"\\r\");\n}\n",
        ),
        (OTHER_INFRA, "fn f(c: &mut C) {\n    c.take_writer();\n}\n"),
    ]);

    let found = typing(found.unwrap());

    assert_eq!(
        spots(&found),
        [spot(OTHER_APP, 3, "typing"), spot(OTHER_INFRA, 2, "typing")]
    );
}

#[test]
fn neg_a_permit_or_a_term_input_outside_its_file_is_found() {
    let found = check(&[
        (OTHER_APP, "fn f() {\n    g(&Permit(()));\n}\n"),
        (OTHER_INFRA, "struct X;\nimpl super::TermInput for X {}\n"),
        (TERMINAL, "fn f() {\n    g(Permit(()));\n}\n"),
        (WRITER, "struct W;\nimpl TermInput for W {}\n"),
    ]);

    let found = typing(found.unwrap());

    assert_eq!(
        spots(&found),
        [
            spot(OTHER_APP, 2, "typing"),
            spot(TERMINAL, 2, "typing"),
            spot(WRITER, 2, "typing"),
            spot(OTHER_INFRA, 2, "typing"),
        ]
    );
}

#[test]
fn neg_a_persons_road_outside_its_files_is_found() {
    let found = check(&[
        (
            OTHER_APP,
            "fn f(t: &T) {\n    t.person_typed(b\"1\\r\");\n}\n",
        ),
        (OTHER_INFRA, "fn f(v: &V) {\n    v.type_from_view(b);\n}\n"),
        (STREAM, "fn f(t: &T) {\n    t.person_typed(b);\n}\n"),
    ]);

    let found = typing(found.unwrap());

    assert_eq!(
        spots(&found),
        [
            spot(STREAM, 2, "typing"),
            spot(OTHER_APP, 2, "typing"),
            spot(OTHER_INFRA, 2, "typing"),
        ]
    );
}

/// A path to a method has no `(`.
#[test]
fn neg_the_path_form_of_a_persons_road_is_found() {
    let found = check(&[
        (
            OTHER_APP,
            "fn f() {\n    let f = Terminal::person_typed;\n}\n",
        ),
        (
            OTHER_INFRA,
            "fn f() {\n    let f = Viewer::type_from_view;\n}\n",
        ),
    ]);

    let found = typing(found.unwrap());

    assert_eq!(
        spots(&found),
        [spot(OTHER_APP, 2, "typing"), spot(OTHER_INFRA, 2, "typing")]
    );
}

#[test]
fn pos_a_persons_road_is_free_in_its_own_files() {
    let found = check(&[
        (WRITER, "fn person_typed(b: &[u8]) {}\n"),
        (
            VIEWERS,
            "fn type_from_view(t: &T) {\n    t.person_typed(b);\n}\n",
        ),
        (STREAM, "fn f(v: &V) {\n    v.type_from_view(b);\n}\n"),
    ]);

    let found = typing(found.unwrap());

    assert!(found.is_empty(), "{found:#?}");
}

/// The compiler lets a path or a new name reach the same thing: the bare word is what counts.
#[test]
fn neg_a_bare_name_of_a_way_is_found() {
    let found = check(&[
        (
            OTHER_APP,
            "fn f(c: &mut C) {\n    let take = C::take_writer;\n    let raw = T::type_raw;\n}\n",
        ),
        (OTHER_INFRA, "use super::TermInput as In;\n"),
    ]);

    let found = typing(found.unwrap());

    assert_eq!(
        spots(&found),
        [
            spot(OTHER_APP, 2, "typing"),
            spot(OTHER_APP, 3, "typing"),
            spot(OTHER_INFRA, 1, "typing"),
        ]
    );
}

#[test]
fn pos_each_word_is_free_in_its_own_file_and_in_text() {
    let platform = "crates/nika-platform/src/pty/start.rs";
    let found = check(&[
        (TERMINAL, "fn type_raw(x: u8) {}\n"),
        (
            WRITER,
            "struct Permit(());\nfn f(t: &T) {\n    t.type_raw(&Permit(()));\n}\n",
        ),
        (
            PTY,
            "fn f(c: C) {\n    c.take_writer();\n}\nimpl TermInput for X {}\n",
        ),
        (platform, "fn f(c: C) {\n    c.take_writer();\n}\n"),
        (
            OTHER_APP,
            "// t.type_raw(b) take_writer() Permit(\nconst A: &str = \"type_raw(\";\n\
             fn retype_raw() {}\nstruct RatePermit(u8);\n",
        ),
    ]);

    let found = typing(found.unwrap());

    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn neg_a_test_file_that_is_not_behind_cfg_test_is_scanned() {
    let domain = "crates/nika-host/src/features/sessions/domain.rs";
    let fake = "crates/nika-host/src/features/sessions/domain/fake.rs";
    let inside = "crates/nika-host/src/features/sessions/domain/tests/x.rs";
    let typed = "fn f(t: &T) {\n    t.type_raw(b);\n}\n";
    let open = check(&[
        (domain, "mod fake;\nmod tests;\n"),
        (fake, typed),
        (
            "crates/nika-host/src/features/sessions/domain/tests.rs",
            "mod x;\n",
        ),
        (inside, typed),
    ]);
    let gated = check(&[
        (
            domain,
            "#[cfg(test)]\nmod fake;\n#[cfg(all(test, unix))]\n#[rustfmt::skip]\nmod tests;\n",
        ),
        (fake, typed),
        (
            "crates/nika-host/src/features/sessions/domain/tests.rs",
            "mod x;\n",
        ),
        (inside, typed),
    ]);

    assert_eq!(
        spots(&typing(open.unwrap())),
        [spot(fake, 2, "typing"), spot(inside, 2, "typing")]
    );
    let gated = typing(gated.unwrap());
    assert!(gated.is_empty(), "{gated:#?}");
}
