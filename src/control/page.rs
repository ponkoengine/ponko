//! One page of a long list, as `entities.list` and `editor.hierarchy` answer: the
//! reader (a coding agent, mostly) pays for every character of an answer.

use serde_json::{Value, json};

use super::usize_param;

/// Upper bound for `limit`, so one request can't produce gigabytes.
pub(super) const MOST: usize = 10_000;
/// How many entries an answer has when nobody says.
const USUAL: usize = 100;
/// How many characters those may take together, before the page ends early.
const ROOM: usize = 16_000;

/// The entries of a long list from `offset` on, up to `limit` of them: as
/// many as a program reads in one go, unless the request says how many.
#[derive(Debug)]
pub struct Page {
    offset: usize,
    limit: usize,
    /// Characters left; `None` when the request said how many entries.
    room: Option<usize>,
    /// Entries seen, on this page or not.
    total: usize,
    entries: Vec<Value>,
}

impl Page {
    /// From a request's `limit` and `offset`.
    ///
    /// # Errors
    /// When one of them is no number.
    pub fn of(params: &Value) -> Result<Self, String> {
        let said = params.get("limit").is_some_and(|l| !l.is_null());
        Ok(Page {
            offset: usize_param(params, "offset", 0)?,
            limit: usize_param(params, "limit", USUAL)?.min(MOST),
            room: (!said).then_some(ROOM),
            total: 0,
            entries: Vec::new(),
        })
    }

    /// Counts the next entry, and puts it on the page if it belongs there.
    ///
    /// # Errors
    /// Those of `entry`, which is only called for one on the page.
    pub fn next(&mut self, entry: impl FnOnce() -> Result<Value, String>) -> Result<(), String> {
        let at = self.total;
        self.total += 1;
        // In order without a gap: after one that didn't fit, none does.
        if at != self.offset + self.entries.len() || self.entries.len() >= self.limit {
            return Ok(());
        }
        let entry = entry()?;
        if let Some(room) = &mut self.room {
            let size = entry.to_string().len();
            // One entry always fits, however long, or paging would stand still.
            if size > *room && !self.entries.is_empty() {
                self.limit = self.entries.len();
                return Ok(());
            }
            *room = room.saturating_sub(size);
        }
        self.entries.push(entry);
        Ok(())
    }

    /// The answer, the entries as `name`; `next_offset` when there are more.
    #[must_use]
    pub fn answer(self, name: &str) -> Value {
        let after = self.offset + self.entries.len();
        let more = !self.entries.is_empty() && after < self.total;
        let mut answer = json!({ "total": self.total, "offset": self.offset });
        if more {
            answer["next_offset"] = json!(after);
        }
        answer[name] = Value::Array(self.entries);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(params: Value, sizes: &[usize]) -> Value {
        let mut page = Page::of(&params).unwrap();
        for (i, size) in sizes.iter().enumerate() {
            page.next(|| Ok(json!(format!("{i}{}", "x".repeat(*size))))).unwrap();
        }
        page.answer("things")
    }

    fn first_and_count(answer: &Value) -> (String, usize) {
        let things = answer["things"].as_array().unwrap();
        let first = things.first().map(|t| t.as_str().unwrap().trim_end_matches('x'));
        (first.unwrap_or("").to_string(), things.len())
    }

    #[test]
    fn a_page_holds_what_fits_and_says_where_the_next_starts() {
        let small = page(json!({}), &[10; 250]);
        assert_eq!(
            (small["total"].clone(), small["next_offset"].clone()),
            (json!(250), json!(100))
        );
        let last = page(json!({ "offset": 200 }), &[10; 250]);
        assert_eq!(first_and_count(&last), ("200".into(), 50));
        assert_eq!(last.get("next_offset"), None);

        // Long entries end the page early, unless the request says how many.
        let long = page(json!({}), &[5_000; 10]);
        assert_eq!((first_and_count(&long).1, long["next_offset"].clone()), (3, json!(3)));
        assert_eq!(long["total"], 10);
        assert_eq!(first_and_count(&page(json!({ "limit": 8 }), &[5_000; 10])).1, 8);
        // A small one after a long one that didn't fit isn't pulled forward.
        let mixed = page(json!({}), &[15_000, 5_000, 10]);
        assert_eq!((first_and_count(&mixed).1, mixed["next_offset"].clone()), (1, json!(1)));
        let huge = page(json!({ "offset": 1 }), &[10, 50_000, 10]);
        assert_eq!(
            (first_and_count(&huge), huge["next_offset"].clone()),
            (("1".into(), 1), json!(2))
        );
    }

    #[test]
    fn a_limit_of_none_only_counts() {
        let counted = page(json!({ "limit": 0 }), &[10; 5]);
        assert_eq!(counted, json!({ "total": 5, "offset": 0, "things": [] }));
        assert_eq!(page(json!({ "offset": 9 }), &[10; 5])["things"], json!([]));
        assert!(Page::of(&json!({ "limit": -1 })).is_err());
    }
}
