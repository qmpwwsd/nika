//! The `read` ops over a real index. The cases of the real adapter run over a synthetic Claude
//! folder (`ClaudeFixture`); the rest use the fake ports of the index and of this feature.
//!
//! Over 400 lines: the cases of one service, which share their rig.

use std::sync::Arc;

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::frame::MAX_FRAME_BYTES;
use nika_kernel::ops::OpName;
use nika_kernel::proto::{Answer, Request};
use nika_kernel::view::PAGE_MAX;
use serde_json::{Value, json};

use super::domain::{ReadError, ReportText};
use super::infra::fake::FakeTranscripts;
use super::{ReadService, register};
use crate::features::index::{
    FakeGit, FakeSource, Index, IndexPorts, NoGeneral, ReportFile, TranscriptRef,
};
use crate::features::projects::{OsFolders, Projects, ProjectsSection};
use crate::features::sessions::Sessions;
use crate::features::settings::{SettingsSection, SettingsService};
use crate::shared::clock::{Clock, FakeClock};
use crate::shared::config_fixture::ConfigDir;
use crate::shared::optable::OpTable;
use crate::shared::pipeline::{ConnInfo, RequestCtx};

const S1: &str = "11111111-1111-4111-8111-111111111111";
const S9: &str = "99999999-9999-4999-8999-999999999999";

/// An index over `source`, with nothing else behind it.
fn index_of(
    config: &ConfigDir,
    source: Arc<dyn crate::features::index::SessionSource>,
) -> Arc<Index> {
    let clock = Arc::new(FakeClock::new());
    let store = Arc::new(config.store(
        vec![Arc::new(SettingsSection), Arc::new(ProjectsSection)],
        clock.clone(),
    ));
    let clock: Arc<dyn Clock> = clock;
    Arc::new(Index::new(IndexPorts {
        source,
        sessions: Arc::new(Sessions::new()),
        projects: Arc::new(Projects::new(
            store.clone(),
            Arc::new(OsFolders),
            clock.clone(),
            None,
        )),
        settings: Arc::new(SettingsService::new(store)),
        general: Arc::new(NoGeneral),
        git: Arc::new(FakeGit::default()),
        clock,
        home: None,
        temp_root: None,
    }))
}

/// The answer to `op`, the argument check first, as the pipeline runs them.
fn ask(table: &OpTable, op: OpName, args: Value) -> Result<Value, ErrorBody> {
    let entry = table.get(op).unwrap();
    (entry.check)(&args)?;
    let mut ctx = RequestCtx::new(ConnInfo::test());
    ctx.req = Some(Request {
        v: 1,
        id: 1,
        op: op.as_str().to_owned(),
        args,
    });
    (entry.run)(&ctx)
}

/// The bytes of the answer on the wire.
fn frame(data: Value) -> usize {
    let answer = Answer::Ok { id: u32::MAX, data };
    serde_json::to_vec(&answer).unwrap().len()
}

/// The field an `invalid` error names.
fn field(error: &ErrorBody) -> (ErrorCode, &str) {
    let detail = error.detail.as_ref();
    let field = detail.and_then(|detail| detail.get("field")?.as_str());
    (error.code, field.unwrap_or_default())
}

/// The ops over a fake port, with the session `S1` and a report listed.
struct Faked {
    _config: ConfigDir,
    files: Arc<FakeTranscripts>,
    table: OpTable,
}

fn faked(files: FakeTranscripts) -> Faked {
    let config = ConfigDir::new();
    let source = Arc::new(FakeSource::default());
    {
        let mut sources = source.sources.lock().unwrap();
        let session = nika_kernel::ids::SessionId::parse(S1).unwrap();
        let file = TranscriptRef {
            session: session.clone(),
            path: "demo.jsonl".into(),
            mtime_ms: 1,
            size: 1,
        };
        sources.files.insert(session.clone(), file);
        let report = ReportFile {
            name: "demo".to_owned(),
            path: "demo.md".into(),
        };
        sources.report_files.insert(session, report);
    }
    let files = Arc::new(files);
    let service = ReadService::new(index_of(&config, source), files.clone());
    Faked {
        _config: config,
        files,
        table: register(OpTable::new(), &Arc::new(service)),
    }
}

#[test]
fn neg_a_refused_argument_reaches_no_file() {
    let faked = faked(FakeTranscripts::default());
    for args in [
        json!({"session": "x"}),
        json!({"session": S1, "limit": 0}),
        json!({"session": S1, "before": -1}),
        json!({"session": S9}),
    ] {
        assert!(ask(&faked.table, OpName::HistoryPage, args).is_err());
    }
    assert_eq!(faked.files.calls(), 0);
}

#[test]
fn neg_a_missing_or_stray_argument_is_invalid() {
    let faked = faked(FakeTranscripts::default());
    for (op, args) in [
        (OpName::HistoryPage, json!({})),
        (OpName::HistoryPage, json!([])),
        (OpName::HistoryPage, json!({"session": S1, "x": 1})),
        (OpName::SubagentPage, json!({"session": S1})),
        (OpName::ReportGet, json!({})),
        (OpName::ReportGet, json!({"session": S1, "limit": 1})),
    ] {
        let code = ask(&faked.table, op, args.clone()).map_err(|e| e.code);
        assert_eq!(code, Err(ErrorCode::Invalid), "{args}");
    }
}

#[test]
fn neg_each_refusal_of_the_port_has_its_code() {
    for (error, expected) in [
        (ReadError::NoSubagent, (ErrorCode::NotFound, "")),
        (ReadError::Unreadable, (ErrorCode::NotFound, "")),
        (ReadError::BeforePastEnd, (ErrorCode::Invalid, "before")),
    ] {
        let faked = faked(FakeTranscripts::refusing(error));
        let answer = ask(&faked.table, OpName::HistoryPage, json!({"session": S1}));
        assert_eq!(field(&answer.unwrap_err()), expected, "{error:?}");
    }
}

#[test]
fn pos_a_report_is_cut_to_what_a_frame_holds() {
    // Each of these takes two bytes on the wire.
    for text in ["\"".repeat(PAGE_MAX), "é\n".repeat(PAGE_MAX)] {
        let faked = faked(FakeTranscripts::reporting(ReportText {
            text,
            truncated: false,
        }));
        let data = ask(&faked.table, OpName::ReportGet, json!({"session": S1})).unwrap();
        assert_eq!(data["truncated"], true);
        assert!(serde_json::to_vec(&data).unwrap().len() <= PAGE_MAX);
        assert_ne!(data["text"].as_str().unwrap(), "");
        assert!(frame(data) <= MAX_FRAME_BYTES as usize);
    }
}

#[test]
fn neg_a_short_report_is_not_cut() {
    let faked = faked(FakeTranscripts::reporting(ReportText {
        text: "done".to_owned(),
        truncated: false,
    }));
    assert_eq!(
        ask(&faked.table, OpName::ReportGet, json!({"session": S1})),
        Ok(json!({"name": "demo", "text": "done", "truncated": false}))
    );
}

/// The cases over the real adapter and a synthetic Claude folder.
#[cfg(feature = "test-fakes")]
mod real {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nika_claude::testing::ClaudeFixture;
    use nika_platform::user::{Owner, current_owner};

    use super::*;
    use crate::features::index::ClaudeSource;
    use crate::features::read::ClaudeTranscripts;
    use crate::features::read::domain::REPORT_MAX;
    use crate::features::read::infra::fake::counted_metas;

    const SLUG: &str = "-w-demo";
    const S2: &str = "22222222-2222-4222-8222-222222222222";

    fn not_found() -> ErrorBody {
        ErrorBody {
            code: ErrorCode::NotFound,
            reason: None,
            detail: None,
        }
    }

    fn me() -> Owner {
        current_owner().unwrap()
    }

    struct Rig {
        fixture: ClaudeFixture,
        _config: ConfigDir,
        /// How often the metas of a session were listed.
        listed: Arc<AtomicUsize>,
        table: OpTable,
    }

    impl Rig {
        fn new() -> Self {
            let fixture = ClaudeFixture::new();
            let config = ConfigDir::new();
            let source =
                ClaudeSource::new(fixture.dir(), me(), None, Some(fixture.root().join("nika")));
            let listed = Arc::new(AtomicUsize::new(0));
            let files = ClaudeTranscripts::with_metas(me(), counted_metas(&listed));
            let index = index_of(&config, Arc::new(source));
            let service = ReadService::new(index, Arc::new(files));
            Self {
                fixture,
                _config: config,
                listed,
                table: register(OpTable::new(), &Arc::new(service)),
            }
        }

        fn transcript(&self, id: &str, lines: &[Value]) -> PathBuf {
            self.fixture.transcript(SLUG, id, lines)
        }

        fn subagent(&self, agent: &str, tool_use: &str, lines: &[Value]) {
            let meta = json!({"agentType": "Explore", "toolUseId": tool_use});
            self.fixture.subagent(SLUG, S1, agent, &meta, lines);
        }

        /// Writes `<name>.session` and `<name>.md` among nika's own reports.
        fn report(&self, session: &str, name: &str, text: &[u8]) -> PathBuf {
            let dir = "nika/1111111111111111/reports";
            self.fixture
                .raw(&format!("{dir}/{name}.session"), session.as_bytes());
            self.fixture.raw(&format!("{dir}/{name}.md"), text)
        }

        fn ask(&self, op: OpName, args: Value) -> Result<Value, ErrorBody> {
            ask(&self.table, op, args)
        }

        fn page(&self, args: Value) -> Value {
            self.ask(OpName::HistoryPage, args).unwrap()
        }

        fn latest(&self) -> Value {
            self.page(json!({"session": S1}))
        }

        fn sub_page(&self, session: &str, agent: &str) -> Result<Value, ErrorBody> {
            let args = json!({"session": session, "agent": agent});
            self.ask(OpName::SubagentPage, args)
        }

        fn get_report(&self) -> Result<Value, ErrorBody> {
            self.ask(OpName::ReportGet, json!({"session": S1}))
        }
    }

    fn says(text: &str) -> Value {
        json!({"type": "user", "message": {"content": text}})
    }

    fn call(tool: &str, id: &str, input: &str) -> Value {
        json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": tool, "id": id, "input": {"prompt": input}},
        ]}})
    }

    fn entries(page: &Value) -> &Vec<Value> {
        page["entries"].as_array().unwrap()
    }

    fn links(page: &Value) -> Vec<&Value> {
        entries(page).iter().map(|e| &e["subagent"]).collect()
    }

    fn texts(page: &Value) -> Vec<&str> {
        entries(page)
            .iter()
            .map(|e| e["text"].as_str().unwrap())
            .collect()
    }

    /// Every id of the pages from the newest back to the start, each answer within a frame.
    fn walk(rig: &Rig, limit: u16) -> (Vec<String>, usize) {
        let mut ids = Vec::new();
        let mut pages = 0;
        let mut args = json!({"session": S1, "limit": limit});
        loop {
            let page = rig.page(args.clone());
            pages += 1;
            assert!(serde_json::to_vec(&page).unwrap().len() <= PAGE_MAX);
            assert!(frame(page.clone()) <= MAX_FRAME_BYTES as usize);
            let found = entries(&page).iter().rev();
            ids.extend(found.map(|e| e["id"].as_str().unwrap().to_owned()));
            if page["next_before"].is_null() {
                ids.reverse();
                return (ids, pages);
            }
            args["before"] = page["next_before"].clone();
        }
    }

    #[test]
    fn pos_a_page_of_an_outside_session() {
        let rig = Rig::new();
        rig.transcript(S1, &[says("one"), says("two"), says("three")]);
        let page = rig.latest();
        assert_eq!(texts(&page), ["one", "two", "three"]);
        assert_eq!(page["next_before"], Value::Null);
        assert_eq!(page["cut"], false);
    }

    #[test]
    fn pos_a_page_without_a_limit_holds_the_default_number() {
        let rig = Rig::new();
        let lines: Vec<Value> = (0..51).map(|_| says("x")).collect();
        rig.transcript(S1, &lines);
        let page = rig.latest();
        assert_eq!(entries(&page).len(), 50);
        assert!(page["next_before"].as_u64().is_some());
        let all = rig.page(json!({"session": S1, "limit": 200}));
        assert_eq!(entries(&all).len(), 51);
    }

    #[test]
    fn neg_the_debug_of_a_report_file_holds_no_path() {
        let file = ReportFile {
            name: "demo".to_owned(),
            path: "secret-folder/demo.md".into(),
        };
        let shown = format!("{file:?}");
        assert!(!shown.contains("secret-folder"), "{shown}");
    }

    #[test]
    fn pos_pages_of_long_entries_fit_a_frame_and_lose_nothing() {
        let rig = Rig::new();
        let long = "a".repeat(32 * 1024);
        let lines: Vec<Value> = (0..100).map(|_| says(&long)).collect();
        rig.transcript(S1, &lines);
        let (ids, pages) = walk(&rig, 200);
        assert!(pages >= 4, "{pages}");
        let distinct: std::collections::BTreeSet<&String> = ids.iter().collect();
        assert_eq!((ids.len(), distinct.len()), (100, 100));
    }

    #[test]
    fn pos_linked_pages_of_long_entries_fit_a_frame() {
        let rig = Rig::new();
        let long = "a".repeat(32 * 1024);
        let mut lines = Vec::new();
        for n in 0..60 {
            let tool_use = format!("{:t<64}", format!("toolu_{n}_"));
            let agent = format!("{:a<64}", format!("{n}_"));
            lines.push(call("Agent", &tool_use, &long));
            rig.subagent(&agent, &tool_use, &[says("x")]);
        }
        rig.transcript(S1, &lines);
        let (ids, pages) = walk(&rig, 200);
        assert!(pages >= 2, "{pages}");
        assert_eq!(ids.len(), 60);
        assert!(links(&rig.latest()).iter().all(|l| l.as_str().is_some()));
    }

    #[test]
    fn neg_ids_come_before_limits_and_limits_before_files() {
        let rig = Rig::new();
        let path = rig.transcript(S1, &[says("one")]);
        let size = fs::metadata(path).unwrap().len();
        let history = |args: Value| rig.ask(OpName::HistoryPage, args).unwrap_err();

        assert_eq!(history(json!({"session": "x", "limit": 0})), not_found());
        assert_eq!(history(json!({"session": 1, "limit": 0})), not_found());
        let bad_agent = json!({"session": S1, "agent": "a/b", "limit": 0});
        assert_eq!(rig.ask(OpName::SubagentPage, bad_agent), Err(not_found()));
        let unknown = history(json!({"session": S9, "limit": 0}));
        assert_eq!(field(&unknown), (ErrorCode::Invalid, "limit"));
        assert_eq!(history(json!({"session": S9, "limit": 50})), not_found());
        for limit in [json!(0), json!(201), json!(1.5), json!("50"), Value::Null] {
            let error = history(json!({"session": S1, "limit": limit}));
            assert_eq!(field(&error), (ErrorCode::Invalid, "limit"), "{limit}");
        }
        for before in [json!(-1), json!("0"), json!(size + 1), Value::Null] {
            let error = history(json!({"session": S1, "before": before}));
            assert_eq!(field(&error), (ErrorCode::Invalid, "before"), "{before}");
        }
        assert_eq!(rig.page(json!({"session": S1, "limit": 200}))["cut"], false);
        assert_eq!(
            rig.page(json!({"session": S1, "before": size}))["cut"],
            false
        );
    }

    #[test]
    fn neg_an_unknown_linked_or_vanished_transcript_is_not_found() {
        let rig = Rig::new();
        let path = rig.transcript(S1, &[says("one")]);
        assert_eq!(texts(&rig.latest()), ["one"]);
        let history = |session: &str| {
            let args = json!({"session": session});
            rig.ask(OpName::HistoryPage, args)
        };
        assert_eq!(history(S9), Err(not_found()));

        let other = path.with_extension("other");
        fs::hard_link(&path, &other).unwrap();
        assert_eq!(history(S1), Err(not_found()));

        fs::remove_file(&path).unwrap();
        assert_eq!(history(S1), Err(not_found()));

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, &path).unwrap();
            assert_eq!(history(S1), Err(not_found()));
        }
    }

    #[test]
    fn pos_a_subagent_page_reads_its_own_file() {
        let rig = Rig::new();
        let lines = [says("one"), call("Agent", "toolu_1", "go")];
        rig.transcript(S1, &lines);
        rig.subagent("a1", "toolu_1", &lines);
        let own = rig.latest();
        let page = rig.sub_page(S1, "a1").unwrap();
        let ids = |page: &Value| -> Vec<Value> {
            entries(page).iter().map(|e| e["id"].clone()).collect()
        };
        assert_eq!(ids(&page), ids(&own));
        assert_eq!(links(&page), [&Value::Null, &Value::Null]);
    }

    #[test]
    fn neg_a_subagent_of_another_session_a_lone_meta_or_a_linked_folder_is_not_found() {
        let rig = Rig::new();
        rig.transcript(S1, &[says("one")]);
        rig.transcript(S2, &[says("two")]);
        rig.subagent("a1", "toolu_1", &[says("x")]);
        let meta = format!("projects/{SLUG}/{S1}/subagents/agent-a2.meta.json");
        rig.fixture.raw(&meta, b"{}");
        assert!(rig.sub_page(S1, "a1").is_ok());

        assert_eq!(rig.sub_page(S2, "a1"), Err(not_found()));
        assert_eq!(rig.sub_page(S1, "a2"), Err(not_found()));
        assert_eq!(rig.sub_page(S1, "a3"), Err(not_found()));
        assert_eq!(rig.sub_page(S9, "a1"), Err(not_found()));

        #[cfg(unix)]
        {
            let session = rig.fixture.root().join("projects").join(SLUG).join(S1);
            let real = session.join("subagents");
            let moved = session.join("moved");
            fs::rename(&real, &moved).unwrap();
            std::os::unix::fs::symlink(&moved, &real).unwrap();
            assert_eq!(rig.sub_page(S1, "a1"), Err(not_found()));
        }
    }

    #[test]
    fn pos_an_agent_call_links_to_its_subagent() {
        for tool in ["Agent", "Task"] {
            let rig = Rig::new();
            rig.transcript(S1, &[call(tool, "toolu_1", "go"), says("then")]);
            rig.subagent("a1", "toolu_1", &[says("x")]);
            assert_eq!(links(&rig.latest()), [&json!("a1"), &Value::Null], "{tool}");

            let newest = rig.page(json!({"session": S1, "limit": 1}));
            let older = json!({"session": S1, "before": newest["next_before"]});
            assert_eq!(links(&rig.page(older)), [&json!("a1")], "{tool}");
        }
    }

    #[test]
    fn pos_an_agent_call_on_a_cached_long_page_links_each_time() {
        let rig = Rig::new();
        let text = json!({"type": "text", "text": "a".repeat(32 * 1024)});
        let mut blocks = vec![text; 40];
        blocks.push(json!({"type": "tool_use", "name": "Agent", "id": "toolu_1", "input": {}}));
        let line = json!({"type": "assistant", "message": {"content": blocks}});
        rig.transcript(S1, &[line]);
        let last = |page: &Value| links(page).last().map(|l| (*l).clone());

        assert_eq!(last(&rig.latest()), Some(Value::Null));
        rig.subagent("a1", "toolu_1", &[says("x")]);
        assert_eq!(last(&rig.latest()), Some(json!("a1")));
    }

    #[test]
    fn neg_no_link_without_exactly_one_meta() {
        let unlinked = |arrange: &dyn Fn(&Rig), tool: &str| {
            let rig = Rig::new();
            rig.transcript(S1, &[call(tool, "toolu_1", "go")]);
            arrange(&rig);
            assert_eq!(links(&rig.latest()), [&Value::Null]);
        };
        let meta = |rig: &Rig, name: &str, bytes: &[u8]| {
            let folder = format!("projects/{SLUG}/{S1}/subagents");
            rig.fixture.raw(&format!("{folder}/{name}"), bytes)
        };
        let named = br#"{"toolUseId":"toolu_1"}"#;

        unlinked(&|_| {}, "Agent");
        unlinked(&|rig| rig.subagent("a1", "toolu_1", &[says("x")]), "Read");
        unlinked(
            &|rig| {
                rig.subagent("a1", "toolu_1", &[says("x")]);
                rig.subagent("a2", "toolu_1", &[says("x")]);
            },
            "Agent",
        );
        unlinked(
            &|rig| {
                meta(rig, "agent-a1.meta.json", b"{\"toolUseId\":\"toolu_1\"");
                meta(rig, "agent-a1.jsonl", b"");
            },
            "Agent",
        );
        unlinked(
            &|rig| {
                meta(rig, "agent-a1.meta.json", named);
            },
            "Agent",
        );
        #[cfg(unix)]
        unlinked(
            &|rig| {
                let target = meta(rig, "target.json", named);
                meta(rig, "agent-a1.jsonl", b"");
                let link = target.with_file_name("agent-a1.meta.json");
                std::os::unix::fs::symlink(target, link).unwrap();
            },
            "Agent",
        );
    }

    #[test]
    fn neg_no_answer_holds_a_tool_use_id() {
        let rig = Rig::new();
        rig.transcript(S1, &[call("Agent", "toolu_1", "go")]);
        rig.subagent("a1", "toolu_1", &[call("Task", "toolu_1", "go")]);
        for answer in [rig.latest(), rig.sub_page(S1, "a1").unwrap()] {
            assert!(!answer.to_string().contains("toolu_1"), "{answer}");
        }
    }

    #[test]
    fn neg_metas_are_not_opened_for_a_page_without_such_a_call() {
        let rig = Rig::new();
        rig.transcript(S1, &[call("Read", "toolu_1", "go"), says("one")]);
        rig.subagent("a1", "toolu_1", &[call("Agent", "toolu_1", "go")]);
        rig.latest();
        rig.sub_page(S1, "a1").unwrap();
        assert_eq!(rig.listed.load(Ordering::SeqCst), 0);

        rig.transcript(S1, &[call("Agent", "toolu_1", "go")]);
        rig.latest();
        assert_eq!(rig.listed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn pos_a_report_is_read_by_session() {
        let rig = Rig::new();
        rig.transcript(S1, &[says("one")]);
        let path = rig.report(S1, "demo", b"# A\nSTATUS: DONE\x1b");
        assert_eq!(
            rig.get_report(),
            Ok(json!({"name": "demo", "text": "# A\nSTATUS: DONE", "truncated": false}))
        );

        let read = |bytes: &[u8]| {
            fs::write(&path, bytes).unwrap();
            let data = rig.get_report().unwrap();
            let text = data["text"].as_str().unwrap().to_owned();
            (text, data["truncated"].as_bool().unwrap())
        };
        let max = REPORT_MAX;

        let (text, truncated) = read(&vec![b'a'; max + 1]);
        assert_eq!((text.len(), truncated), (max, true));
        let (text, truncated) = read(&vec![b'a'; max]);
        assert_eq!((text.len(), truncated), (max, false));
        let shorter = "\r\n".repeat(max / 2);
        assert_eq!(read(shorter.as_bytes()), (String::new(), false));
        // A character the bound cuts is dropped; one the file itself ends in is replaced.
        let mut cut = "a".repeat(max - 1);
        cut.push('é');
        assert_eq!(read(cut.as_bytes()), ("a".repeat(max - 1), true));
        let (text, truncated) = read(&cut.as_bytes()[..max]);
        assert_eq!(text, format!("{}\u{fffd}", "a".repeat(max - 1)));
        assert!(!truncated);
    }

    #[test]
    fn neg_a_linked_hard_linked_or_missing_report_is_not_found() {
        let rig = Rig::new();
        rig.transcript(S1, &[says("one")]);
        rig.transcript(S2, &[says("two")]);
        let path = rig.report(S1, "demo", b"STATUS: DONE\n");
        assert!(rig.get_report().is_ok());
        for session in [S9, S2, "x"] {
            let args = json!({"session": session});
            assert_eq!(rig.ask(OpName::ReportGet, args), Err(not_found()));
        }

        let other = path.with_extension("other");
        fs::hard_link(&path, &other).unwrap();
        assert_eq!(rig.get_report(), Err(not_found()));

        fs::remove_file(&path).unwrap();
        assert_eq!(rig.get_report(), Err(not_found()));

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, &path).unwrap();
            assert_eq!(rig.get_report(), Err(not_found()));
        }
    }
}
