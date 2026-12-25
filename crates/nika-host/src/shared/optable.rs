//! The op table: for each op the host handles, how to check its arguments and what to run.
//!
//! An op that is not in the table is not served: the `decode` stage answers `unsupported` for it,
//! whether the kernel knows its name or not.

use nika_kernel::error::ErrorBody;
use nika_kernel::ops::OpName;
use serde_json::Value;

use crate::shared::pipeline::RequestCtx;

/// Checks the `args` of a request before its handler runs; the error is what the client is told.
pub(crate) type ArgCheck = fn(&Value) -> Result<(), ErrorBody>;

/// Runs an op for the request in `ctx` and returns the `data` of the answer.
pub(crate) type Handler = Box<dyn Fn(&RequestCtx) -> Result<Value, ErrorBody> + Send + Sync>;

/// What the host is to do about an op, beyond checking its arguments and running it.
pub(crate) struct OpRule {
    /// The op.
    pub(crate) op: OpName,
    /// Whether the client's process is to be read again before the op runs, rather than taken as
    /// it was at `hello`.
    pub(crate) recheck_peer: bool,
}

/// One op of the table.
pub(crate) struct Entry {
    /// Its rule.
    pub(crate) rule: OpRule,
    /// Its argument check, run by the `args` stage.
    pub(crate) check: ArgCheck,
    /// Its handler, run after every stage.
    pub(crate) run: Handler,
}

/// The ops the host serves, in the order they were added.
#[derive(Default)]
pub(crate) struct OpTable {
    entries: Vec<Entry>,
}

impl OpTable {
    /// A table that serves nothing.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds `op`; an op that was already there is replaced.
    pub(crate) fn with(self, op: OpName, check: ArgCheck, run: Handler) -> Self {
        let rule = OpRule {
            op,
            recheck_peer: false,
        };
        self.add(rule, check, run)
    }

    /// [`with`](Self::with) for an op whose client's process is read again before it runs.
    pub(crate) fn with_recheck(self, op: OpName, check: ArgCheck, run: Handler) -> Self {
        let rule = OpRule {
            op,
            recheck_peer: true,
        };
        self.add(rule, check, run)
    }

    fn add(mut self, rule: OpRule, check: ArgCheck, run: Handler) -> Self {
        let op = rule.op;
        self.entries.retain(|entry| entry.rule.op != op);
        self.entries.push(Entry { rule, check, run });
        self
    }

    /// The entry of `op`, when the host serves it.
    pub(crate) fn get(&self, op: OpName) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.rule.op == op)
    }

    /// The ops the host serves.
    pub(crate) fn ops(&self) -> Vec<OpName> {
        self.entries.iter().map(|entry| entry.rule.op).collect()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::shared::pipeline::{ConnInfo, refusal};
    use nika_kernel::error::ErrorCode;

    #[allow(
        clippy::unnecessary_wraps,
        reason = "has the signature of an `ArgCheck`"
    )]
    fn any_args(_: &Value) -> Result<(), ErrorBody> {
        Ok(())
    }

    fn no_args(args: &Value) -> Result<(), ErrorBody> {
        if args == &json!({}) {
            Ok(())
        } else {
            Err(refusal(ErrorCode::Invalid))
        }
    }

    fn answering(text: &'static str) -> Handler {
        Box::new(move |_| Ok(json!(text)))
    }

    #[test]
    fn pos_a_registered_op_is_found_with_its_check_and_handler() {
        let table = OpTable::new().with(OpName::Ping, no_args, answering("pong"));
        let entry = table.get(OpName::Ping).unwrap();
        assert_eq!((entry.check)(&json!({})), Ok(()));
        let ctx = RequestCtx::new(ConnInfo::test());
        assert_eq!((entry.run)(&ctx), Ok(json!("pong")));
    }

    #[test]
    fn pos_the_rule_of_an_entry_names_its_op() {
        let table = OpTable::new()
            .with(OpName::Ping, any_args, answering("p"))
            .with(OpName::Status, any_args, answering("s"));
        assert_eq!(table.get(OpName::Status).unwrap().rule.op, OpName::Status);
    }

    #[test]
    fn neg_an_op_does_not_ask_for_its_client_to_be_read_again() {
        let table = OpTable::new().with(OpName::Shutdown, any_args, answering("s"));
        assert!(!table.get(OpName::Shutdown).unwrap().rule.recheck_peer);
    }

    #[test]
    fn pos_an_op_can_ask_for_its_client_to_be_read_again() {
        let table = OpTable::new().with_recheck(OpName::SessionAttach, any_args, answering("a"));
        assert!(table.get(OpName::SessionAttach).unwrap().rule.recheck_peer);
    }

    #[test]
    fn neg_an_op_that_was_not_registered_is_not_found() {
        let table = OpTable::new().with(OpName::Ping, any_args, answering("pong"));
        assert!(table.get(OpName::Status).is_none());
        assert!(OpTable::new().get(OpName::Ping).is_none());
    }

    #[test]
    fn pos_ops_lists_what_is_served_in_the_order_it_was_added() {
        let table = OpTable::new()
            .with(OpName::Status, any_args, answering("s"))
            .with(OpName::Hello, any_args, answering("h"));
        assert_eq!(table.ops(), [OpName::Status, OpName::Hello]);
        assert_eq!(OpTable::new().ops(), Vec::<OpName>::new());
    }

    #[test]
    fn neg_adding_an_op_again_replaces_it_and_keeps_one() {
        let table = OpTable::new()
            .with(OpName::Ping, any_args, answering("first"))
            .with(OpName::Ping, no_args, answering("second"));
        assert_eq!(table.ops(), [OpName::Ping]);
        let entry = table.get(OpName::Ping).unwrap();
        let ctx = RequestCtx::new(ConnInfo::test());
        assert_eq!((entry.run)(&ctx), Ok(json!("second")));
        assert!((entry.check)(&json!({"x": 1})).is_err());
    }
}
