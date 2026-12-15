//! The tests of how paths are resolved before the rules see them: child modules and a feature's
//! own facade.

use crate::{check, spot, spots};

const FEATURES_MOD: &str = "crates/nika-host/src/features/mod.rs";

#[test]
fn neg_child_module_path_in_features_mod_is_resolved() {
    let v = check(&[(
        FEATURES_MOD,
        "pub mod host;\npub use host::domain::Thing;\n",
    )])
    .unwrap();
    assert_eq!(spots(&v), [spot(FEATURES_MOD, 2, "facade-only")]);
    assert_eq!(v[0].detail, "crate::features::host::domain::Thing");
}

#[test]
fn neg_glob_through_a_child_module_is_resolved() {
    let v = check(&[(FEATURES_MOD, "pub mod host;\npub use host::domain::*;\n")]).unwrap();
    assert_eq!(spots(&v), [spot(FEATURES_MOD, 2, "facade-only")]);
    assert_eq!(v[0].detail, "crate::features::host::domain::*");
}

#[test]
fn neg_child_module_path_outside_a_use_is_resolved() {
    let v = check(&[(
        FEATURES_MOD,
        "mod host;\nfn f() { host::domain::make(); }\n",
    )])
    .unwrap();
    assert_eq!(spots(&v), [spot(FEATURES_MOD, 2, "facade-only")]);
}

#[test]
fn neg_child_module_declared_below_its_use_is_resolved() {
    let v = check(&[(
        FEATURES_MOD,
        "pub use host::domain::Thing;\npub mod host;\n",
    )])
    .unwrap();
    assert_eq!(spots(&v), [spot(FEATURES_MOD, 1, "facade-only")]);
}

#[test]
fn pos_features_mod_may_reexport_a_facade_item() {
    // `host::Reply` is an item of the facade, not of one of its layers.
    let v = check(&[(FEATURES_MOD, "pub mod host;\npub use host::Reply;\n")]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn pos_path_of_a_module_this_scope_does_not_declare_is_left_alone() {
    let texts = [
        // No `mod host;`: the name may be a crate.
        "pub use host::domain::Thing;\n",
        // `host` is a child of the file, not of the module `inner` inside it.
        "mod host;\nmod inner {\n    use host::domain::Thing;\n}\n",
    ];
    for text in texts {
        let v = check(&[(FEATURES_MOD, text)]).unwrap();
        assert!(v.is_empty(), "{text}: {v:#?}");
    }
}

#[test]
fn pos_facade_declares_and_reexports_its_own_layers() {
    let facade = "mod app;\nmod domain;\npub use app::Service;\npub use domain::Status;\n";
    let v = check(&[("crates/nika-host/src/features/sessions/mod.rs", facade)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}

#[test]
fn neg_layer_file_uses_its_own_facade() {
    let file = "crates/nika-host/src/features/host/domain.rs";
    let v = check(&[(file, "use crate::features::host::Reply;\n")]).unwrap();
    assert_eq!(spots(&v), [spot(file, 1, "layer-direction")]);
}

#[test]
fn neg_layer_file_uses_its_own_facade_in_every_form() {
    let app = "crates/nika-host/src/features/host/app/a.rs";
    let infra = "crates/nika-host/src/features/host/infra/b.rs";
    let api = "crates/nika-host/src/features/host/api.rs";
    let v = check(&[
        (app, "use crate::features::host;\n"),
        (infra, "fn f() { crate::features::host::Reply::new(); }\n"),
        // In a file module `super` is the feature's own facade.
        (api, "use super::Reply;\n"),
    ])
    .unwrap();
    let at = |file| spot(file, 1, "layer-direction");
    assert_eq!(spots(&v), [at(api), at(app), at(infra)]);
}

#[test]
fn pos_layer_file_uses_its_own_inner_layer() {
    let api = "crates/nika-host/src/features/host/api.rs";
    let text =
        "use crate::features::host::domain::Reply;\nuse crate::features::host::app::Service;\n";
    let v = check(&[(api, text)]).unwrap();
    assert!(v.is_empty(), "{v:#?}");
}
