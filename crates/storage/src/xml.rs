//! A careful reader for the small XML answers of WebDAV and S3 servers.

use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::Event;
use quick_xml::name::{Namespace, ResolveResult};
use quick_xml::reader::NsReader;

/// Real answers are at most five levels deep.
const MAX_DEPTH: usize = 32;

/// The answer is not XML, or it was cut off.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Malformed;

/// The name of an element, whatever prefix the server gave its namespace.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Tag {
    /// Belongs to WebDAV.
    pub(crate) dav: bool,
    pub(crate) name: String,
}

/// Read a whole document. At the end of every element, `visit` gets the path from the outermost
/// element down to this one, and the text directly inside it, with all spaces and line ends.
pub(crate) fn read(xml: &[u8], mut visit: impl FnMut(&[Tag], &str)) -> Result<(), Malformed> {
    let xml = std::str::from_utf8(xml).map_err(|_| Malformed)?;
    let mut reader = NsReader::from_str(xml.trim_start_matches('\u{feff}'));
    reader.config_mut().expand_empty_elements = true;
    let mut path = Vec::new();
    let mut texts = Vec::new();
    let mut started = false;
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(|_| Malformed)?;
        let text = match event {
            Event::Start(element) => {
                if path.len() == MAX_DEPTH || (started && path.is_empty()) {
                    return Err(Malformed);
                }
                started = true;
                path.push(Tag {
                    dav: namespace == ResolveResult::Bound(Namespace("DAV:")),
                    name: element.local_name().into_inner().to_string(),
                });
                texts.push(String::new());
                continue;
            }
            Event::End(_) => {
                let text = texts.pop().ok_or(Malformed)?;
                visit(&path, &text);
                path.pop();
                continue;
            }
            Event::Text(text) => text.xml10_content().into_owned(),
            Event::CData(text) => text.xml10_content().into_owned(),
            // A name with a character that XML does not allow must not spoil the whole list. The
            // replacement makes sure that nobody takes it for a normal name.
            Event::GeneralRef(entity) => match entity.resolve_char_ref() {
                Ok(Some(character)) => character.to_string(),
                Ok(None) => resolve_xml_entity(&entity.xml10_content())
                    .unwrap_or("\u{fffd}")
                    .to_string(),
                Err(_) => "\u{fffd}".to_string(),
            },
            // Honest servers never send one, and it is a well-known way to attack a reader.
            Event::DocType(_) => return Err(Malformed),
            Event::Eof => break,
            _ => continue,
        };
        if let Some(inside) = texts.last_mut() {
            inside.push_str(&text);
        } else if !text.trim().is_empty() {
            return Err(Malformed);
        }
    }
    if started && path.is_empty() {
        Ok(())
    } else {
        Err(Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(xml: &str) -> Result<Vec<(String, String)>, Malformed> {
        let mut found = Vec::new();
        read(xml.as_bytes(), |path, text| {
            let path: Vec<_> = path
                .iter()
                .map(|tag| format!("{}{}", if tag.dav { "D:" } else { "" }, tag.name))
                .collect();
            found.push((path.join("/"), text.trim().to_string()));
        })?;
        Ok(found)
    }

    #[test]
    fn namespaces_with_any_prefix() {
        for xml in [
            r#"<a xmlns="DAV:"><b>1</b><c/></a>"#,
            r#"<D:a xmlns:D="DAV:"><D:b>1</D:b><D:c></D:c></D:a>"#,
            r#"<x:a xmlns:x="DAV:"><y:b xmlns:y="DAV:"> 1 </y:b><x:c/></x:a>"#,
            "\u{feff}<?xml version=\"1.0\"?>\n<!-- hello --><d:a xmlns:d='DAV:'>\
             <d:b><![CDATA[1]]></d:b><d:c/></d:a>\n",
        ] {
            let expected = [("D:a/D:b", "1"), ("D:a/D:c", ""), ("D:a", "")];
            let found = all(xml).unwrap();
            assert_eq!(found.len(), 3, "{xml}");
            for ((path, text), (expected_path, expected_text)) in found.iter().zip(expected) {
                assert_eq!(
                    (path.as_str(), text.as_str()),
                    (expected_path, expected_text)
                );
            }
        }
        // Only the namespace counts, not the letter in front.
        assert_eq!(
            all(r#"<D:a xmlns:D="other"/>"#).unwrap(),
            [("a".into(), "".into())]
        );
        assert_eq!(all("<a/>").unwrap(), [("a".into(), "".into())]);
    }

    #[test]
    fn special_characters() {
        let found = all("<a>x &amp; &lt;y&gt; &#233;&#xe9; &#0;&unknown;</a>").unwrap();
        assert_eq!(found[0].1, "x & <y> éé \u{fffd}\u{fffd}");
    }

    #[test]
    fn broken_and_hostile_documents() {
        let deep = "<a>".repeat(100_000);
        let bomb = "<!DOCTYPE a [<!ENTITY b \"boom\"><!ENTITY c \"&b;&b;&b;\">]><a>&c;</a>";
        for xml in [
            "",
            "   ",
            "hello",
            "<",
            "<a",
            "<a>",
            "<a><b></a></b>",
            "<a></b>",
            "</a>",
            "<a/><b/>",
            "<a/>text",
            "<html><body><br></body></html>",
            &deep,
            bomb,
        ] {
            let shown: String = xml.chars().take(40).collect();
            assert_eq!(all(xml), Err(Malformed), "{shown}");
        }
        assert_eq!(read(b"<a>\xff</a>", |_, _| {}), Err(Malformed));
    }
}
