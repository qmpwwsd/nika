use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use nika_claude::testing::{ClaudeFixture, S1, S2, S3};
use nika_kernel::ids::SessionId;
use nika_platform::testing::TempDir;
use nika_platform::user::{Owner, current_owner};
use serde_json::json;

use super::{ClaudeSource, project_reports, temp_root};
use crate::features::index::domain::rows::ACTIVE_WINDOW_MS;
use crate::features::index::domain::sources::{SessionSource, Sources};

/// A pid no process has.
const GONE_PID: u32 = 999_999_999;

fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    u64::try_from(since.unwrap().as_millis()).unwrap()
}

fn prompt(text: &str) -> serde_json::Value {
    json!({ "type": "last-prompt", "cwd": "/w/demo", "lastPrompt": text })
}

/// A read that nika owns no session of.
fn read(source: &ClaudeSource) -> Sources {
    source.read(now_ms(), &BTreeSet::new())
}

fn owned(ids: &[&str]) -> BTreeSet<SessionId> {
    ids.iter().map(|id| SessionId::parse(id).unwrap()).collect()
}

fn source(fixture: &ClaudeFixture, temp: Option<PathBuf>, max: usize) -> ClaudeSource {
    let owner = current_owner().unwrap();
    let mut source = ClaudeSource::new(fixture.dir(), owner, temp, None);
    source.max = max;
    source
}

fn age(path: &Path, ms: u64) {
    let at = SystemTime::now() - Duration::from_millis(ms);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

/// Writes other bytes of the same length and keeps the time, so a cache cannot tell.
fn change_unseen(path: &Path, from: &str, to: &str) {
    let at = fs::metadata(path).unwrap().modified().unwrap();
    let text = fs::read_to_string(path).unwrap().replace(from, to);
    fs::write(path, text).unwrap();
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

fn names<'a>(ids: impl Iterator<Item = &'a nika_kernel::ids::SessionId>) -> Vec<&'a str> {
    let mut names: Vec<&str> = ids.map(nika_kernel::ids::SessionId::as_str).collect();
    names.sort_unstable();
    names
}

fn seen(sources: &Sources) -> Vec<&str> {
    names(sources.seen.iter().map(|seen| &seen.session))
}

fn prompts(sources: &Sources) -> Vec<&str> {
    let facts = sources.seen.iter().map(|seen| &seen.facts);
    facts.filter_map(|f| f.last_prompt.as_deref()).collect()
}

#[test]
fn pos_the_claude_source_reads_a_whole_folder() {
    let fixture = ClaudeFixture::new();
    let own = std::process::id();
    fixture.registry(
        own,
        &json!({ "pid": own, "sessionId": S1, "cwd": "/w/demo", "status": "busy" }),
    );
    fixture.registry(
        GONE_PID,
        &json!({ "pid": GONE_PID, "sessionId": S3, "cwd": "/w/demo" }),
    );
    let _ = fixture.transcript("-w-demo", S1, &[prompt("one")]);
    let _ = fixture.transcript("-w-demo", S2, &[prompt("two")]);
    fixture.subagent(
        "-w-demo",
        S1,
        "abc123",
        &json!({ "agentType": "Explore", "description": "look around" }),
        &[prompt("scout")],
    );
    let temp = TempDir::new().unwrap();
    let reports = temp.path().join("demo").join(S2).join("scratchpad/reports");
    fs::create_dir_all(&reports).unwrap();
    fs::write(reports.join("demo.session"), S2).unwrap();
    fs::write(reports.join("demo.md"), "STATUS: DONE\n").unwrap();
    fs::write(reports.join("demo.rc"), "0\n").unwrap();

    let sources = read(&source(&fixture, Some(temp.path().to_path_buf()), 16));

    assert_eq!(names(sources.live.iter().map(|live| &live.session)), [S1]);
    assert_eq!(sources.live[0].status.as_deref(), Some("busy"));
    assert_eq!(seen(&sources), [S1, S2]);
    assert_eq!(names(sources.files.keys()), [S1, S2]);
    assert_eq!(sources.subs.len(), 1);
    let subs = sources.subs.values().next().unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0].row.label, "scout");
    assert_eq!(subs[0].row.description.as_deref(), Some("look around"));
    assert_eq!(sources.reports.len(), 1);
    let report = sources.reports.values().next().unwrap();
    assert_eq!(
        (report.name.as_str(), report.rc, report.has_file),
        ("demo", Some(0), true)
    );
    assert!(sources.sessions_readable && sources.transcripts_readable);
    assert_eq!((sources.skipped, sources.more), (0, 0));
}

/// A report of session [`S1`] in `<projects>/<project>/reports`.
fn own_report(projects: &Path, project: &str) {
    let reports = projects.join(project).join("reports");
    fs::create_dir_all(&reports).unwrap();
    fs::write(reports.join("demo.session"), S1).unwrap();
    fs::write(reports.join("demo.md"), "STATUS: DONE\n").unwrap();
}

fn over_projects(fixture: &ClaudeFixture, projects: &Path) -> ClaudeSource {
    let owner = current_owner().unwrap();
    ClaudeSource::new(fixture.dir(), owner, None, Some(projects.to_path_buf()))
}

#[test]
fn pos_the_reports_of_each_of_nikas_project_folders_are_read() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("go")]);
    let state = TempDir::new().unwrap();
    let projects = state.path().join("projects");
    let source = over_projects(&fixture, &projects);
    assert!(read(&source).reports.is_empty());

    // Made after the source: each read lists the folders again.
    own_report(&projects, "2222222222222222");

    let reports = read(&source).reports;
    let report = reports.get(&SessionId::parse(S1).unwrap()).unwrap();
    assert_eq!(report.name, "demo");
}

#[test]
fn neg_a_folder_that_no_project_key_names_holds_no_reports_of_nika() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("go")]);
    let state = TempDir::new().unwrap();
    let projects = state.path().join("projects");
    own_report(&projects, "not-a-key");
    #[cfg(unix)]
    {
        let elsewhere = state.path().join("elsewhere");
        own_report(&elsewhere, "real");
        std::os::unix::fs::symlink(elsewhere.join("real"), projects.join("3333333333333333"))
            .unwrap();
    }

    assert!(read(&over_projects(&fixture, &projects)).reports.is_empty());
}

#[test]
fn neg_junk_takes_no_place_within_the_bound_of_project_folders() {
    let state = TempDir::new().unwrap();
    let projects = state.path().join("projects");
    for key in ["3333333333333333", "1111111111111111", "2222222222222222"] {
        fs::create_dir_all(projects.join(key)).unwrap();
    }
    for n in 0..40 {
        fs::create_dir_all(projects.join(format!("junk-{n}"))).unwrap();
        fs::write(projects.join(format!("{n:016}")), "a file").unwrap();
    }

    let found = project_reports(&projects, 2);

    let first = ["1111111111111111", "2222222222222222"];
    assert_eq!(found, first.map(|key| projects.join(key).join("reports")));
}

#[cfg(unix)]
#[test]
fn neg_a_linked_projects_folder_is_not_listed() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("go")]);
    let state = TempDir::new().unwrap();
    let elsewhere = state.path().join("elsewhere");
    own_report(&elsewhere, "2222222222222222");
    let projects = state.path().join("projects");
    std::os::unix::fs::symlink(&elsewhere, &projects).unwrap();

    assert!(read(&over_projects(&fixture, &projects)).reports.is_empty());
}

#[test]
fn neg_an_empty_claude_folder_gives_empty_sources() {
    let fixture = ClaudeFixture::new();
    let source = source(&fixture, None, 16);
    let sources = read(&source);
    assert!(sources.live.is_empty() && sources.seen.is_empty() && sources.files.is_empty());
    assert!(sources.subs.is_empty() && sources.reports.is_empty());
    assert!(!sources.sessions_readable);
    assert!(!sources.transcripts_readable);
    assert_eq!((sources.skipped, sources.more), (0, 0));
    assert!(source.all().found.is_empty());
}

#[test]
fn pos_thousand_transcripts_are_read_within_five_seconds() {
    let fixture = ClaudeFixture::new();
    let mut paths = Vec::new();
    for n in 0..1_000 {
        let id = format!("11111111-1111-4111-8111-{n:012}");
        paths.push(fixture.transcript("-w-demo", &id, &[prompt("kept")]));
    }
    let source = source(&fixture, None, 4096);
    let started = Instant::now();
    let first = read(&source);
    assert_eq!(first.seen.len(), 1_000);
    assert!(started.elapsed() < Duration::from_secs(5));
    for path in &paths {
        change_unseen(path, "kept", "lost");
    }
    // A file that were opened again would say "lost".
    let second = read(&source);
    assert_eq!(prompts(&second), vec!["kept"; 1_000]);
}

#[test]
fn pos_a_read_after_all_opens_no_file_again() {
    let fixture = ClaudeFixture::new();
    let recent = fixture.transcript("-w-demo", S1, &[prompt("kept")]);
    let old = fixture.transcript("-w-demo", S2, &[prompt("kept")]);
    age(&old, ACTIVE_WINDOW_MS + 3_600_000);
    let source = source(&fixture, None, 16);
    read(&source);
    source.all();
    change_unseen(&recent, "kept", "lost");
    change_unseen(&old, "kept", "lost");
    assert_eq!(prompts(&read(&source)), ["kept"]);
    let all = source.all().found;
    assert!(
        all.iter()
            .all(|(seen, _)| seen.facts.last_prompt.as_deref() == Some("kept"))
    );
}

#[test]
fn neg_a_transcript_past_the_window_is_named_and_not_read() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("one")]);
    let old = fixture.transcript("-w-demo", S2, &[prompt("two")]);
    let edge = fixture.transcript("-w-demo", S3, &[prompt("three")]);
    age(&old, ACTIVE_WINDOW_MS + 3_600_000);
    age(&edge, ACTIVE_WINDOW_MS - 3_600_000);
    let source = source(&fixture, None, 16);
    let sources = read(&source);
    assert_eq!(seen(&sources), [S1, S3]);
    assert_eq!(names(sources.files.keys()), [S1, S2, S3]);
    assert_eq!(sources.more, 0);
}

#[test]
fn pos_all_and_one_read_a_transcript_of_any_age() {
    let fixture = ClaudeFixture::new();
    let old = fixture.transcript("-w-demo", S2, &[prompt("two")]);
    age(&old, ACTIVE_WINDOW_MS * 4);
    let source = source(&fixture, None, 16);
    let all = source.all().found;
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0.facts.last_prompt.as_deref(), Some("two"));
    let file = &all[0].1;
    assert_eq!(
        (file.session.as_str(), file.path.clone()),
        (S2, old.clone())
    );
    assert_eq!(file.mtime_ms, all[0].0.mtime_ms);
    assert_eq!(file.size, fs::metadata(&old).unwrap().len());
    let one = source.one(file).unwrap();
    assert_eq!(one.facts.last_prompt.as_deref(), Some("two"));
    fs::remove_file(&old).unwrap();
    let gone = crate::features::index::domain::sources::TranscriptRef {
        size: file.size + 1,
        ..file.clone()
    };
    assert!(source.one(&gone).is_none());
}

#[test]
fn neg_past_the_cap_only_the_newest_are_read_and_the_rest_counted() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("one")]);
    let second = fixture.transcript("-w-demo", S2, &[prompt("two")]);
    let third = fixture.transcript("-w-demo", S3, &[prompt("three")]);
    age(&second, 60_000);
    age(&third, 120_000);
    let source = source(&fixture, None, 2);
    let sources = read(&source);
    assert_eq!(seen(&sources), [S1, S2]);
    assert_eq!(sources.more, 1);
    assert_eq!(names(sources.files.keys()), [S1, S2, S3]);
    let all = source.all().found;
    assert_eq!(names(all.iter().map(|(seen, _)| &seen.session)), [S1, S2]);
}

#[test]
fn pos_a_live_and_an_owned_session_are_read_at_any_age() {
    let fixture = ClaudeFixture::new();
    let own = std::process::id();
    fixture.registry(own, &json!({ "pid": own, "sessionId": S1 }));
    let lines = |title: &str| {
        [
            json!({ "type": "custom-title", "customTitle": title }),
            json!({
                "type": "assistant",
                "message": { "model": "claude-haiku-5-5", "usage": { "input_tokens": 1000 } },
            }),
        ]
    };
    for (id, title) in [(S1, "live"), (S2, "owned"), (S3, "nobody")] {
        let path = fixture.transcript("-w-demo", id, &lines(title));
        age(&path, ACTIVE_WINDOW_MS + 86_400_000);
    }
    let without = "44444444-4444-4444-8444-444444444444";
    let temp = TempDir::new().unwrap();
    for (name, id) in [("kept", S2), ("bare", without), ("other", S3)] {
        let reports = temp.path().join("demo").join(id).join("scratchpad/reports");
        fs::create_dir_all(&reports).unwrap();
        fs::write(reports.join(format!("{name}.session")), id).unwrap();
    }
    let source = source(&fixture, Some(temp.path().to_path_buf()), 16);

    let sources = source.read(now_ms(), &owned(&[S2, without]));

    // Two transcripts are read: the third is nobody's and old.
    assert_eq!(seen(&sources), [S1, S2]);
    for seen in &sources.seen {
        assert!(seen.facts.custom_title.is_some());
        assert_eq!(seen.facts.context.as_ref().map(|c| c.tokens), Some(1_000));
    }
    assert_eq!(names(sources.files.keys()), [S1, S2, S3]);
    assert_eq!(names(sources.reports.keys()), [S2, without]);
}

#[test]
fn neg_the_cap_keeps_an_old_running_session_and_drops_the_newest_ended_one() {
    let fixture = ClaudeFixture::new();
    let own = std::process::id();
    fixture.registry(own, &json!({ "pid": own, "sessionId": S1 }));
    let running = fixture.transcript("-w-demo", S1, &[prompt("one")]);
    let kept = fixture.transcript("-w-demo", S2, &[prompt("two")]);
    let _ = fixture.transcript("-w-demo", S3, &[prompt("three")]);
    age(&running, ACTIVE_WINDOW_MS * 2);
    age(&kept, ACTIVE_WINDOW_MS * 3);
    let sources = source(&fixture, None, 2).read(now_ms(), &owned(&[S2]));
    assert_eq!(seen(&sources), [S1, S2]);
    assert_eq!(sources.more, 1);
}

#[cfg(unix)]
#[test]
fn pos_sessions_of_one_job_share_a_job_name() {
    let fixture = ClaudeFixture::new();
    let own = std::process::id();
    let parent = std::os::unix::process::parent_id();
    fixture.registry(
        own,
        &json!({ "pid": own, "sessionId": S1, "jobId": "abc", "kind": "bg" }),
    );
    fixture.registry(
        parent,
        &json!({ "pid": parent, "sessionId": S2, "parkedJobId": "abc" }),
    );
    let sources = read(&source(&fixture, None, 16));
    let of = |id: &str| sources.live.iter().find(|l| l.session.as_str() == id);
    let (one, two) = (of(S1).unwrap(), of(S2).unwrap());
    assert!(one.job.is_some());
    assert_eq!(one.job, two.parked_job);
    assert_eq!((one.parked_job.as_ref(), two.job.as_ref()), (None, None));
}

#[cfg(unix)]
#[test]
fn pos_the_temp_root_is_the_users_own_under_the_systems_temp_folder() {
    let base = if cfg!(target_os = "macos") {
        "/private/tmp"
    } else {
        "/tmp"
    };
    let expected = Path::new(base).join(format!("claude-{}", 7));
    assert_eq!(temp_root(&Owner::Uid(7)), Some(expected));
}

#[test]
fn neg_an_owner_with_no_uid_has_no_temp_root() {
    assert_eq!(temp_root(&Owner::Sid("S-1-5-21".to_owned())), None);
}

#[test]
fn neg_a_cache_poisoned_by_a_panic_still_gives_the_transcripts() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("one")]);
    let source = source(&fixture, None, 16);
    let panicked = std::thread::scope(|scope| {
        let holder = scope.spawn(|| {
            let _held = source.cache.lock().unwrap();
            panic!("a reader that fails while it holds the cache");
        });
        holder.join().is_err()
    });
    assert!(panicked && source.cache.is_poisoned());

    let sources = read(&source);

    assert_eq!(sources.seen.len(), 1);
    assert!(
        source
            .all()
            .found
            .first()
            .is_some_and(|(seen, _)| seen.session.as_str() == S1)
    );
}

#[cfg(unix)]
#[test]
fn neg_a_linked_temp_root_lists_no_report() {
    let fixture = ClaudeFixture::new();
    let _ = fixture.transcript("-w-demo", S1, &[prompt("one")]);
    let temp = TempDir::new().unwrap();
    let real = temp.path().join("real");
    let reports = real.join("demo").join(S1).join("scratchpad/reports");
    fs::create_dir_all(&reports).unwrap();
    fs::write(reports.join("demo.session"), S1).unwrap();
    let link = temp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let below = |root: PathBuf| read(&source(&fixture, Some(root), 16)).reports;
    assert_eq!(below(real).len(), 1);
    assert_eq!(below(link).len(), 0);
    assert_eq!(below(temp.path().join("missing")).len(), 0);
}
