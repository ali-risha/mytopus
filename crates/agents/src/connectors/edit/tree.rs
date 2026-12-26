//! What a settings file says, together with the place of everything in its text. JSON, TOML and YAML
//! are all read into this one shape, so finding, comparing and checking is the same for each.

use std::ops::Range;

use serde_json::Value;

use super::Edit;

/// One value and where it stands in the text (in bytes).
#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub at: Range<usize>,
    pub what: What,
    /// Extra signs around a YAML value (`!tag`, `&name`), so that no difference goes unnoticed.
    pub marks: String,
    /// A TOML table that has no line of its own and only exists because of the tables below it.
    pub implied: bool,
}

#[derive(Debug, Clone)]
pub(crate) enum What {
    /// Text in quotes, or a block of text.
    Text(String),
    /// Anything written without quotes, exactly as it stands in the file: a number, `true`, a
    /// date, a YAML word. Empty for a YAML entry without a value.
    Plain(String),
    List(Vec<Node>),
    Map(Vec<Pair>),
}

#[derive(Debug, Clone)]
pub(crate) struct Pair {
    pub name: String,
    pub name_at: Range<usize>,
    pub value: Node,
}

/// One step on the way from the top of a file to a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step<'a> {
    Key(&'a str),
    Item(usize),
}

impl Node {
    pub fn new(at: Range<usize>, what: What) -> Self {
        Self {
            at,
            what,
            marks: String::new(),
            implied: false,
        }
    }

    /// The value at `path`, or `None` if it is not there. Fails if the way is not clear, because
    /// guessing would risk changing the wrong thing.
    pub fn get(&self, path: &[Step]) -> Edit<Option<&Node>> {
        let mut node = self;
        for step in path {
            match node.child(*step)? {
                Some(next) => node = next,
                None => return Ok(None),
            }
        }
        Ok(Some(node))
    }

    fn child(&self, step: Step) -> Edit<Option<&Node>> {
        match (step, &self.what) {
            (Step::Key(key), What::Map(pairs)) => {
                let mut same = pairs.iter().filter(|pair| pair.name == key);
                let first = same.next();
                if same.next().is_some() {
                    return Err(format!("\"{key}\" is in it twice"));
                }
                Ok(first.map(|pair| &pair.value))
            }
            (Step::Item(index), What::List(items)) => Ok(items.get(index)),
            _ if self.is_blank() => Ok(None),
            (Step::Key(key), _) => Err(format!("the place for \"{key}\" holds something else")),
            (Step::Item(_), _) => Err("a list was expected, but something else is there".into()),
        }
    }

    /// A YAML entry without a value, which can still become a list or a section.
    pub fn is_blank(&self) -> bool {
        self.marks.is_empty() && matches!(&self.what, What::Plain(word) if word.is_empty())
    }

    /// Nothing is in it.
    pub fn is_empty(&self) -> bool {
        match &self.what {
            What::Text(_) => false,
            What::Plain(word) => word.is_empty(),
            What::List(items) => items.is_empty(),
            What::Map(pairs) => pairs.is_empty(),
        }
    }

    /// The same content without the value at `path`.
    pub fn without(mut self, path: &[Step]) -> Self {
        detach(&mut self, path);
        self
    }

    /// Whether both say the same in the same order, wherever it stands in the text.
    pub fn same(&self, other: &Self) -> bool {
        if self.marks != other.marks || self.implied != other.implied {
            return false;
        }
        match (&self.what, &other.what) {
            (What::Text(a), What::Text(b)) | (What::Plain(a), What::Plain(b)) => a == b,
            (What::List(a), What::List(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b))
            }
            (What::Map(a), What::Map(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(a, b)| a.name == b.name && a.value.same(&b.value))
            }
            // A YAML section that lost its last entry is an entry without a value.
            (What::Plain(word), What::List(_) | What::Map(_)) => {
                word.is_empty() && other.is_empty()
            }
            (What::List(_) | What::Map(_), What::Plain(word)) => word.is_empty() && self.is_empty(),
            _ => false,
        }
    }

    /// The content as a JSON value, for comparing it with what we want.
    pub fn value(&self) -> Value {
        match &self.what {
            What::Text(text) => Value::String(text.clone()),
            What::Plain(word) => plain(word),
            What::List(items) => Value::Array(items.iter().map(Node::value).collect()),
            What::Map(pairs) => Value::Object(
                pairs
                    .iter()
                    .map(|pair| (pair.name.clone(), pair.value.value()))
                    .collect(),
            ),
        }
    }

    /// The places of all direct children, a pair counted from its name to the end of its value.
    pub fn parts(&self) -> Vec<Range<usize>> {
        match &self.what {
            What::List(items) => items.iter().map(|item| item.at.clone()).collect(),
            What::Map(pairs) => pairs
                .iter()
                .map(|pair| pair.name_at.start..pair.value.at.end)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Which of the direct children a step means.
    pub fn position(&self, step: Step) -> Option<usize> {
        match (step, &self.what) {
            (Step::Key(key), What::Map(pairs)) => pairs.iter().position(|pair| pair.name == key),
            (Step::Item(index), What::List(items)) => (index < items.len()).then_some(index),
            _ => None,
        }
    }
}

fn detach(node: &mut Node, path: &[Step]) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    match (*first, &mut node.what) {
        (Step::Key(key), What::Map(pairs)) => {
            if rest.is_empty() {
                pairs.retain(|pair| pair.name != key);
            } else if let Some(at) = pairs.iter().position(|pair| pair.name == key) {
                let gone = pairs.get_mut(at).is_some_and(|pair| {
                    detach(&mut pair.value, rest);
                    pair.value.implied && pair.value.is_empty()
                });
                if gone {
                    pairs.remove(at);
                }
            }
        }
        (Step::Item(index), What::List(items)) => {
            if rest.is_empty() {
                if index < items.len() {
                    items.remove(index);
                }
            } else if let Some(item) = items.get_mut(index) {
                detach(item, rest);
            }
        }
        _ => {}
    }
}

fn plain(word: &str) -> Value {
    if word.is_empty() || word == "~" {
        return Value::Null;
    }
    serde_json::from_str(word).unwrap_or_else(|_| Value::String(word.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(word: &str) -> Node {
        Node::new(0..0, What::Text(word.into()))
    }

    fn map(pairs: Vec<(&str, Node)>) -> Node {
        let pairs = pairs
            .into_iter()
            .map(|(name, value)| Pair {
                name: name.into(),
                name_at: 0..0,
                value,
            })
            .collect();
        Node::new(0..0, What::Map(pairs))
    }

    #[test]
    fn finds_and_removes_by_path() {
        let node = map(vec![
            ("a", map(vec![("b", text("1")), ("c", text("2"))])),
            ("d", Node::new(0..0, What::List(vec![text("x"), text("y")]))),
        ]);
        let path = [Step::Key("a"), Step::Key("c")];
        assert_eq!(node.get(&path).unwrap().unwrap().value(), "2");
        assert!(node.get(&[Step::Key("z")]).unwrap().is_none());
        assert!(
            node.get(&[Step::Key("d"), Step::Item(5)])
                .unwrap()
                .is_none()
        );
        let rest = node
            .clone()
            .without(&path)
            .without(&[Step::Key("d"), Step::Item(0)]);
        assert_eq!(
            rest.value(),
            serde_json::json!({"a": {"b": "1"}, "d": ["y"]})
        );
        assert!(!rest.same(&node));
        assert!(node.same(&node.clone()));
    }

    #[test]
    fn refuses_to_guess() {
        let twice = map(vec![("a", text("1")), ("a", text("2"))]);
        assert!(twice.get(&[Step::Key("a")]).is_err());
        assert!(text("x").get(&[Step::Key("a")]).is_err());
        assert!(text("x").get(&[Step::Item(0)]).is_err());
    }

    #[test]
    fn order_counts() {
        let one = map(vec![("a", text("1")), ("b", text("2"))]);
        let two = map(vec![("b", text("2")), ("a", text("1"))]);
        assert!(!one.same(&two));
    }

    #[test]
    fn words_without_quotes_become_json_values() {
        assert_eq!(plain("true"), Value::Bool(true));
        assert_eq!(plain("3"), serde_json::json!(3));
        assert_eq!(plain("npx"), "npx");
        assert_eq!(plain("~"), Value::Null);
        assert_eq!(plain(""), Value::Null);
    }
}
