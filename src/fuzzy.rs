//! Fuzzy filtering for the picker panels.

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// Indices of `items` matching `query`, best match first (ties keep the original order).
/// An empty query returns everything in the original order.
pub fn filter<S: AsRef<str>>(items: &[S], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..items.len()).collect();
    }
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, s)| pattern.score(Utf32Str::new(s.as_ref(), &mut buf), &mut matcher).map(|sc| (i, sc)))
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_keeps_order() {
        assert_eq!(filter(&["b", "a"], ""), vec![0, 1]);
    }

    #[test]
    fn subsequence_match_and_ranking() {
        let items = ["/home/u/src/tiny-git-graph", "/home/u/src/other", "/home/u/tgg-notes"];
        let r = filter(&items, "tgg");
        assert!(r.contains(&0) && r.contains(&2) && !r.contains(&1));
    }

    #[test]
    fn japanese_and_no_match() {
        let items = ["機能/日本語ブランチ", "main"];
        assert_eq!(filter(&items, "日本語"), vec![0]);
        assert!(filter(&items, "zzz").is_empty());
    }
}
