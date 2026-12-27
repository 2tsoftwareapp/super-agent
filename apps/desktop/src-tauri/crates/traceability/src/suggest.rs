//! Proposes code and tests for requirements by the words they share. Symbol
//! names are split on case and underscores, which the chunk search index does
//! not do, and rare words weigh more than common ones.

use crate::source::SourceFile;
use std::collections::{HashMap, HashSet};

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "must", "should", "shall", "may",
    "system", "user", "users", "able", "their", "they", "them", "are", "not", "all", "any", "can",
    "will", "when", "then", "given", "into", "its", "has", "have", "new", "each", "than", "under",
    "over", "one", "which", "who", "use", "let", "return", "self", "pub", "const", "function",
    "async", "await", "def", "class", "import", "export", "string", "true", "false", "none",
    "null", "test", "assert",
];

/// Crude suffix stripping, enough to match "creates"/"creation"/"create".
fn stem(word: &str) -> String {
    for suffix in [
        "ions", "ion", "ings", "ing", "ers", "ies", "ed", "es", "er", "s", "e", "y",
    ] {
        if let Some(base) = word.strip_suffix(suffix) {
            if base.len() >= 3 {
                return base.to_string();
            }
        }
    }
    word.to_string()
}

pub(crate) fn terms(text: &str) -> HashSet<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut lower_before = false;
    for c in text.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && lower_before) {
            words.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        }
        lower_before = c.is_lowercase();
    }
    words.push(word);
    words
        .iter()
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .map(|w| stem(w))
        .collect()
}

pub(crate) struct Candidate<'a> {
    pub file: &'a SourceFile,
    pub symbol: &'a str,
    pub line: usize,
    pub is_test: bool,
    name_terms: HashSet<String>,
    body_terms: HashSet<String>,
}

pub(crate) struct Ranker<'a> {
    candidates: Vec<Candidate<'a>>,
    frequency: HashMap<String, usize>,
}

impl<'a> Ranker<'a> {
    pub fn new(files: &'a [SourceFile]) -> Self {
        let mut candidates = Vec::new();
        let mut frequency: HashMap<String, usize> = HashMap::new();
        for file in files {
            let path_terms = terms(&file.path);
            for s in &file.symbols {
                let end = s.end.min(s.start + 80);
                let mut body_terms = terms(&file.lines[s.start..=end].join("\n"));
                body_terms.extend(path_terms.iter().cloned());
                let name_terms = terms(&s.name);
                for t in name_terms.union(&body_terms) {
                    *frequency.entry(t.clone()).or_default() += 1;
                }
                candidates.push(Candidate {
                    file,
                    symbol: &s.name,
                    line: s.start,
                    is_test: s.is_test,
                    name_terms,
                    body_terms,
                });
            }
        }
        Self {
            candidates,
            frequency,
        }
    }

    /// The best `limit` matches among tests or among non-tests.
    pub fn rank(&self, text: &str, tests: bool, limit: usize) -> Vec<(&Candidate<'a>, f32)> {
        let query = terms(text);
        let total = self.candidates.len() as f32;
        let mut scored: Vec<_> = self
            .candidates
            .iter()
            .filter(|c| c.is_test == tests)
            .filter_map(|c| {
                let (mut score, mut matched, mut in_name) = (0.0, 0, false);
                for t in &query {
                    let weight = if c.name_terms.contains(t) {
                        in_name = true;
                        3.0
                    } else if c.body_terms.contains(t) {
                        1.0
                    } else {
                        continue;
                    };
                    matched += 1;
                    let seen = *self.frequency.get(t).unwrap_or(&1) as f32;
                    score += weight * (1.0 + total / seen).ln();
                }
                // One shared word in a body is coincidence.
                (matched >= 2 || in_name).then_some((c, score))
            })
            .collect();
        scored.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| a.0.file.path.cmp(&b.0.file.path))
                .then_with(|| a.0.line.cmp(&b.0.line))
        });
        scored.truncate(limit);
        scored
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_identifiers_and_matches_inflections() {
        assert_eq!(terms("resetPassword"), terms("reset_passwords"));
        assert_eq!(terms("creates"), terms("creation"));
    }
}
