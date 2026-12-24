//! The list prices a cost is estimated from, in US dollars per million tokens.

/// The list price of one model, in US dollars per million tokens.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Price {
    pub(crate) model: &'static str,
    pub(crate) input: f64,
    pub(crate) output: f64,
    pub(crate) cache_read: f64,
    /// The price of a write to the 5-minute cache.
    pub(crate) cache_write: f64,
}

const fn row(
    model: &'static str,
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
) -> Price {
    Price {
        model,
        input,
        output,
        cache_read,
        cache_write,
    }
}

/// Where and when [`PRICES`] was read.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 5 of E3.3 sends it with usage.summary")
)]
pub(crate) const PRICES_OF: &str = "Anthropic list prices, 2026-12-24";

/// The list prices. A cost from them is an estimate and a lower bound: Haiku 5.5 is at its price
/// for prompts of up to 100,000 tokens (the ledger does not know a prompt's length), and every
/// cache write at the 5-minute rate.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Task 5 of E3.3 gives it to summarize")
)]
pub(crate) const PRICES: &[Price] = &[
    row("claude-fable-5-2", 8.0, 40.0, 0.20, 10.0),
    row("claude-mythos-5-2", 8.0, 40.0, 0.20, 10.0),
    row("claude-fable-5-1", 10.0, 50.0, 0.25, 12.50),
    row("claude-mythos-5-1", 10.0, 50.0, 0.25, 12.50),
    row("claude-fable-5", 10.0, 50.0, 1.0, 12.50),
    row("claude-mythos-5", 10.0, 50.0, 1.0, 12.50),
    row("claude-opus-5-6", 4.0, 20.0, 0.20, 5.0),
    row("claude-opus-5-5", 4.0, 20.0, 0.20, 5.0),
    row("claude-opus-5", 5.0, 25.0, 0.50, 6.25),
    row("claude-opus-4-8", 5.0, 25.0, 0.50, 6.25),
    row("claude-opus-4-7", 5.0, 25.0, 0.50, 6.25),
    row("claude-opus-4-6", 5.0, 25.0, 0.50, 6.25),
    row("claude-opus-4-5", 5.0, 25.0, 0.50, 6.25),
    row("claude-opus-4-1", 15.0, 75.0, 1.50, 18.75),
    row("claude-opus-4", 15.0, 75.0, 1.50, 18.75),
    row("claude-sonnet-5-6", 2.0, 10.0, 0.10, 2.50),
    row("claude-sonnet-5-5", 2.0, 10.0, 0.10, 2.50),
    row("claude-sonnet-5", 2.0, 10.0, 0.20, 2.50),
    row("claude-sonnet-4-6", 3.0, 15.0, 0.30, 3.75),
    row("claude-sonnet-4-5", 3.0, 15.0, 0.30, 3.75),
    row("claude-sonnet-4", 3.0, 15.0, 0.30, 3.75),
    row("claude-haiku-5-5", 0.10, 0.50, 0.01, 0.125),
    row("claude-haiku-4-5", 1.0, 5.0, 0.10, 1.25),
];

/// The price of `model` in `table`: of the exact id, else of the id without a `-` and 8 digits
/// at its end.
pub(crate) fn price<'a>(table: &'a [Price], model: &str) -> Option<&'a Price> {
    let find = |id: &str| table.iter().find(|price| price.model == id);
    find(model).or_else(|| {
        let (undated, date) = model.rsplit_once('-')?;
        (date.len() == 8 && date.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| find(undated))?
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use nika_kernel::ids::ModelId;

    use super::*;

    const fn test_row(model: &'static str) -> Price {
        row(model, 1.0, 2.0, 0.1, 1.25)
    }

    #[test]
    fn pos_a_dated_model_id_finds_its_price() {
        let table = [test_row("m1")];

        for model in ["m1", "m1-20260101"] {
            assert_eq!(price(&table, model).unwrap().model, "m1", "{model}");
        }
    }

    #[test]
    fn pos_an_exact_row_wins_over_the_undated_one() {
        let table = [test_row("m1"), test_row("m1-20260101")];

        assert_eq!(price(&table, "m1-20260101").unwrap().model, "m1-20260101");
    }

    #[test]
    fn neg_another_suffix_has_no_price() {
        let table = [test_row("m1")];

        for model in [
            "m1-2026",
            "m10",
            "m1-202601011",
            "m1-2026010a",
            "m120260101",
            "m1[1m]",
            "m1-20260101[1m]",
        ] {
            assert!(price(&table, model).is_none(), "{model}");
        }
    }

    #[test]
    fn neg_the_shipped_table_prices_no_other_and_no_long_context_model() {
        for model in ["claude-other", "claude-opus-5-6[1m]"] {
            assert!(price(PRICES, model).is_none(), "{model}");
        }
    }

    #[test]
    fn neg_every_shipped_price_is_a_known_model_with_positive_numbers() {
        assert_eq!(PRICES.len(), 23);
        assert_ne!(PRICES_OF, "");
        let models: BTreeSet<&str> = PRICES.iter().map(|price| price.model).collect();
        assert_eq!(models.len(), PRICES.len());
        for row in PRICES {
            assert!(row.model.starts_with("claude-"), "{}", row.model);
            assert!(ModelId::parse(row.model).is_ok(), "{}", row.model);
            for number in [row.input, row.output, row.cache_read, row.cache_write] {
                assert!(number.is_finite() && number > 0.0, "{}", row.model);
            }
        }
    }
}
