//! A list is cut so that its answer fits one frame.

use nika_kernel::error::{ErrorBody, ErrorCode};
use nika_kernel::view::PAGE_MAX;
use serde::Serialize;
use serde_json::to_vec;

use crate::shared::pipeline::refusal;

/// The first rows of `rows` whose answer is at most [`PAGE_MAX`] encoded bytes. `used` is the
/// size of the answer with no row in its list.
///
/// # Errors
///
/// `internal` when a row cannot be encoded.
pub(crate) fn fitting<T: Serialize>(mut rows: Vec<T>, used: usize) -> Result<Vec<T>, ErrorBody> {
    let mut bytes = used;
    let mut kept = 0;
    for row in &rows {
        let row = to_vec(row).map_err(|_| refusal(ErrorCode::Internal))?;
        // A comma before every row but the first.
        bytes += row.len() + usize::from(kept > 0);
        if bytes > PAGE_MAX {
            break;
        }
        kept += 1;
    }
    rows.truncate(kept);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_the_rows_that_reach_the_bound_exactly_are_all_kept() {
        // Two texts and their quotes, one comma: PAGE_MAX bytes with the 10 already used.
        let first = "a".repeat(PAGE_MAX - 10 - 5 - 1 - 2);
        let rows = vec![first.clone(), "bbb".to_owned()];

        assert_eq!(fitting(rows.clone(), 10), Ok(rows));
        assert_eq!(fitting(Vec::<String>::new(), PAGE_MAX + 1), Ok(vec![]));
    }

    #[test]
    fn neg_the_first_row_past_the_bound_and_all_after_it_go() {
        let first = "a".repeat(PAGE_MAX - 10 - 5 - 1 - 2);
        let rows = vec![first.clone(), "bbbb".to_owned(), String::new()];

        assert_eq!(fitting(rows, 10), Ok(vec![first.clone()]));
        assert_eq!(fitting(vec![first], PAGE_MAX), Ok(vec![]));
    }
}
