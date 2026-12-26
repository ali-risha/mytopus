//! Simple full-text search in memory. Nothing about the texts is ever written to the disk.
//!
//! Ranking is BM25, the usual formula of search engines: rare words count more than common ones,
//! and a hit in a short text counts more than one in a long text.

use std::collections::BTreeSet;

/// Go through the words of a text in any language, in lower case and with their positions, until
/// `each` says stop. Chinese, Japanese, Korean and Thai have no spaces between words, so their
/// characters are taken in overlapping pairs.
fn each_word(text: &str, mut each: impl FnMut(usize, &str) -> bool) {
    let mut word = String::new();
    let mut start = 0;
    let mut previous: Option<(usize, char)> = None;
    for (at, c) in text.char_indices() {
        if is_dense(c) {
            if !word.is_empty() && !each(start, &word) {
                return;
            }
            word.clear();
            let (from, pair): (usize, String) = match previous {
                Some((from, first)) => (from, [first, c].iter().collect()),
                None => (at, c.to_string()),
            };
            if !each(from, &pair) {
                return;
            }
            previous = Some((at, c));
            continue;
        }
        previous = None;
        if c.is_alphanumeric() {
            if word.is_empty() {
                start = at;
            }
            word.extend(c.to_lowercase());
        } else if !word.is_empty() {
            if !each(start, &word) {
                return;
            }
            word.clear();
        }
    }
    if !word.is_empty() {
        each(start, &word);
    }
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

/// The words somebody is looking for.
pub struct Query(Vec<String>);

/// How often the words of a [`Query`] are in one text.
pub struct Counts {
    length: f64,
    hits: Vec<f64>,
}

impl Counts {
    pub fn any(&self) -> bool {
        self.hits.iter().any(|h| *h > 0.0)
    }
}

impl Query {
    pub fn new(text: &str) -> Self {
        let mut words = BTreeSet::new();
        each_word(text, |_, word| {
            words.insert(word.to_owned());
            true
        });
        Self(words.into_iter().collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// 1 for the wanted word itself, less for a longer word that starts with it.
    fn fits(want: &str, word: &str) -> f64 {
        if word == want {
            1.0
        } else if word.starts_with(want) && want.chars().count() >= 3 {
            0.5
        } else {
            0.0
        }
    }

    /// Count the wanted words in one text. Words of the title count three times.
    pub fn count<'a>(&self, title: &str, texts: impl IntoIterator<Item = &'a str>) -> Counts {
        let mut counts = Counts {
            length: 0.0,
            hits: vec![0.0; self.0.len()],
        };
        let mut add = |text: &str, weight: f64| {
            each_word(text, |_, word| {
                counts.length += 1.0;
                for (want, hits) in self.0.iter().zip(&mut counts.hits) {
                    *hits += weight * Self::fits(want, word);
                }
                true
            });
        };
        add(title, 3.0);
        for text in texts {
            add(text, 1.0);
        }
        counts
    }

    /// Rank texts, best first. Returns positions and scores, only of texts with a hit.
    pub fn rank(&self, texts: &[Counts]) -> Vec<(usize, f64)> {
        let count = texts.len() as f64;
        let average = (texts.iter().map(|t| t.length).sum::<f64>() / count.max(1.0)).max(1.0);
        let rarity: Vec<f64> = (0..self.0.len())
            .map(|word| {
                let found = texts.iter().filter(|t| t.hits[word] > 0.0).count() as f64;
                ((count - found + 0.5) / (found + 0.5) + 1.0).ln()
            })
            .collect();
        let mut result: Vec<(usize, f64)> = texts
            .iter()
            .enumerate()
            .filter(|(_, text)| text.any())
            .map(|(i, text)| {
                let length = 0.25 + 0.75 * text.length / average;
                let scores = text
                    .hits
                    .iter()
                    .zip(&rarity)
                    .map(|(often, rarity)| rarity * often * 2.2 / (often + 1.2 * length));
                (i, scores.sum())
            })
            .collect();
        result.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        result
    }

    /// Where the first wanted word is.
    pub fn find(&self, text: &str) -> Option<usize> {
        let mut found = None;
        each_word(text, |at, word| {
            if self.0.iter().any(|want| Self::fits(want, word) > 0.0) {
                found = Some(at);
            }
            found.is_none()
        });
        found
    }

    /// The text around the first wanted word, in one line.
    pub fn around(&self, text: &str) -> Option<String> {
        let at = self.find(text)?;
        let from = text.floor_char_boundary(at.saturating_sub(70));
        let to = text.floor_char_boundary((at + 130).min(text.len()));
        let before = if from > 0 { "…" } else { "" };
        let after = if to < text.len() { "…" } else { "" };
        let middle: Vec<&str> = text[from..to].split_whitespace().collect();
        Some(format!("{before}{}{after}", middle.join(" ")))
    }
}

/// A text to search in.
pub struct Document<'a> {
    pub title: &'a str,
    pub text: &'a str,
}

/// Rank documents for a query, best first. Returns positions and scores, only of documents that
/// contain at least one of the words or start of a word.
pub fn rank(query: &str, documents: &[Document]) -> Vec<(usize, f64)> {
    let query = Query::new(query);
    let counts: Vec<Counts> = documents
        .iter()
        .map(|d| query.count(d.title, [d.text]))
        .collect();
    query.rank(&counts)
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
        assert_eq!(order("العربية", &texts), [0]);
        assert_eq!(order("باللغة", &texts), [0]);
        assert_eq!(order("简短", &texts), [1]);
        assert_eq!(order("grösse größe", &texts), [2]);
    }

    #[test]
    fn text_around_a_word() {
        let around = |query: &str, text: &str| Query::new(query).around(text);
        assert_eq!(
            around("fox", "The quick\nbrown Fox jumps").unwrap(),
            "The quick brown Fox jumps"
        );
        let long = format!("{} fox {}", "ä ".repeat(200), "ö ".repeat(200));
        let text = around("fox", &long).unwrap();
        assert!(text.starts_with('…') && text.ends_with('…') && text.contains("fox"));
        assert_eq!(around("fox", "firefox"), None);
        assert!(
            around("简短", "用户喜欢简短的回答")
                .unwrap()
                .contains("简短")
        );
    }
}
