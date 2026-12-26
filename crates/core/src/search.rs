//! Simple full-text search in memory. Nothing about the texts is ever written to the disk.
//!
//! Ranking is BM25, the usual formula of search engines: rare words count more than common ones,
//! and a hit in a short text counts more than one in a long text.

use std::collections::{HashMap, HashSet};

/// Split text of any language into lower-case words. Chinese, Japanese, Korean and Thai have no
/// spaces between words, so their characters are taken in overlapping pairs.
pub fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut previous: Option<char> = None;
    for c in text.chars() {
        if is_dense(c) {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            match previous {
                Some(p) => words.push([p, c].iter().collect()),
                None => words.push(c.to_string()),
            }
            previous = Some(c);
            continue;
        }
        previous = None;
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

fn is_dense(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0E7F}'
        | '\u{3040}'..='\u{30FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{AC00}'..='\u{D7AF}'
        | '\u{20000}'..='\u{3FFFF}')
}

/// A text to search in. Words of the title count three times.
pub struct Document<'a> {
    pub title: &'a str,
    pub text: &'a str,
}

/// Rank documents for a query, best first. Returns positions and scores, only of documents that
/// contain at least one of the words or start of a word.
pub fn rank(query: &str, documents: &[Document]) -> Vec<(usize, f64)> {
    let wanted: HashSet<String> = words(query).into_iter().collect();
    if wanted.is_empty() || documents.is_empty() {
        return Vec::new();
    }
    let mut lengths = Vec::with_capacity(documents.len());
    // For each wanted word: how often it is in which document.
    let mut hits: HashMap<&str, HashMap<usize, f64>> = HashMap::new();
    for (i, document) in documents.iter().enumerate() {
        let title = words(document.title);
        let text = words(document.text);
        lengths.push((title.len() + text.len()) as f64);
        for (list, weight) in [(&title, 3.0), (&text, 1.0)] {
            for word in list {
                for want in &wanted {
                    let score = if word == want {
                        weight
                    } else if want.chars().count() >= 3 && word.starts_with(want.as_str()) {
                        weight * 0.5
                    } else {
                        continue;
                    };
                    *hits.entry(want).or_default().entry(i).or_default() += score;
                }
            }
        }
    }
    let count = documents.len() as f64;
    let average = (lengths.iter().sum::<f64>() / count).max(1.0);
    let mut scores: HashMap<usize, f64> = HashMap::new();
    for found in hits.values() {
        let in_documents = found.len() as f64;
        let rarity = ((count - in_documents + 0.5) / (in_documents + 0.5) + 1.0).ln();
        for (i, often) in found {
            let length = 0.25 + 0.75 * lengths[*i] / average;
            *scores.entry(*i).or_default() += rarity * often * 2.2 / (often + 1.2 * length);
        }
    }
    let mut result: Vec<(usize, f64)> = scores.into_iter().collect();
    result.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(query: &str, texts: &[(&str, &str)]) -> Vec<usize> {
        let documents: Vec<_> = texts
            .iter()
            .map(|(title, text)| Document { title, text })
            .collect();
        rank(query, &documents).into_iter().map(|r| r.0).collect()
    }

    #[test]
    fn best_match_first() {
        let texts = [
            ("Build", "Run cargo build before every commit"),
            ("Metric units", "The person prefers metric units"),
            ("Commit rules", "Small commits, one topic each"),
            ("Other", "Nothing to see"),
        ];
        assert_eq!(order("metric", &texts), [1]);
        assert_eq!(order("commit", &texts)[0], 2);
        assert_eq!(order("COMMIT cargo", &texts)[0], 0);
        assert_eq!(order("prefer", &texts), [1]);
        assert!(order("zebra", &texts).is_empty());
        assert!(order("", &texts).is_empty());
        assert!(order("...", &[]).is_empty());
    }

    #[test]
    fn other_scripts() {
        let texts = [
            ("", "أفضل الشرح باللغة العربية"),
            ("", "用户喜欢简短的回答"),
            ("", "Größe in Zentimetern"),
        ];
        assert_eq!(order("العربية", &texts), Vec::<usize>::new());
        assert_eq!(order("باللغة", &texts), [0]);
        assert_eq!(order("简短", &texts), [1]);
        assert_eq!(order("grösse größe", &texts), [2]);
    }
}
