//! The projects a test seeds a host with: they go into `config.json` with `Projects::add` when
//! the host starts. Every host here runs in its own temp folder.

use std::fs;
use std::path::{Path, PathBuf};

use nika_kernel::ids::ProjectKey;
use nika_platform::paths::{project_key_for, real_path};
use nika_platform::testing::TempDir;
use serde_json::Value;

use super::tests::{FakeHardening, no_other_host, temp_config};
use super::*;

/// A folder `demo` of `temp`, and the key the host derives for it.
fn demo(temp: &TempDir) -> (PathBuf, ProjectKey) {
    let folder = temp.path().join("demo");
    fs::create_dir(&folder).unwrap();
    let key = project_key_for(&real_path(&folder).unwrap()).unwrap();
    (folder, key)
}

/// Runs a host over the folders of `temp` with `seeds`, until it has idled.
fn run_seeded(temp: &TempDir, seeds: &[(ProjectKey, &Path)]) -> Result<RunOutcome, HostError> {
    let mut config = temp_config(temp);
    config.seed_projects = seeds
        .iter()
        .map(|(key, root)| (key.clone(), root.to_path_buf()))
        .collect();
    let hardening = FakeHardening::new(&config, Ok(()));
    run_with(&config, &no_other_host(), &hardening)
}

/// How many projects the `config.json` of `temp` lists.
fn listed(temp: &TempDir) -> usize {
    let text = fs::read(temp_config(temp).paths.config_file()).unwrap();
    let doc: Value = serde_json::from_slice(&text).unwrap();
    doc["projects"].as_array().unwrap().len()
}

#[test]
fn neg_a_seed_with_the_wrong_key_stops_the_start() {
    let temp = TempDir::new().unwrap();
    let (folder, _) = demo(&temp);
    let wrong = ProjectKey::parse("2222222222222222").unwrap();

    let outcome = run_seeded(&temp, &[(wrong, &folder)]);

    let error = outcome.unwrap_err();
    assert!(
        matches!(&error, HostError::BadSeed(k) if k.as_str() == "2222222222222222"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "test seed 2222222222222222 does not match, or its folder was refused"
    );
}

#[test]
fn neg_a_seed_whose_folder_is_refused_stops_the_start() {
    let temp = TempDir::new().unwrap();
    let (_, key) = demo(&temp);
    let file = temp.path().join("f.txt");
    fs::write(&file, "x").unwrap();

    for root in [temp.path().join("missing"), file] {
        let outcome = run_seeded(&temp, &[(key.clone(), &root)]);

        assert_eq!(outcome.unwrap_err(), HostError::BadSeed(key.clone()));
    }
}

#[test]
fn pos_two_seeds_of_one_folder_and_a_second_start_list_it_once() {
    let temp = TempDir::new().unwrap();
    let (folder, key) = demo(&temp);
    let seeds = [(key.clone(), folder.as_path()), (key, folder.as_path())];

    for start in ["first", "second"] {
        let outcome = run_seeded(&temp, &seeds);

        assert!(
            matches!(outcome, Ok(RunOutcome::Exited)),
            "{start}: {outcome:?}"
        );
        assert_eq!(listed(&temp), 1, "{start}");
    }
}
