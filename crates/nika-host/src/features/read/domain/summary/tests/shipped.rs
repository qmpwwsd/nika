//! The summary with the shipped prices.

use super::*;
use crate::features::read::domain::prices;

#[test]
fn neg_other_and_long_context_models_keep_their_tokens_without_a_price() {
    for name in ["claude-other", "claude-opus-5-6[1m]"] {
        let mut transcript = file(A, None, &[]);
        let model = ModelId::parse(name).unwrap();
        transcript.1.hours.insert((NOW_HOUR, model), tokens(7));
        let groups = one(vec![transcript]);
        let (period, by) = (UsagePeriod::Day, UsageGroup::Model);

        let summed = summarize(&groups, &[], prices::PRICES, period, by, NOW);

        let made = row(&summed, name);
        assert_eq!((made.input, made.output), (7, 7), "{name}");
        assert_eq!(made.cost_est, None, "{name}");
        assert!(!made.cost_complete, "{name}");
    }
}
