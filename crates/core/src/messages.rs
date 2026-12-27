//! The printer's own texts for its messages. The list comes from the project `ha-bambulab`, and Nix
//! downloads it, fixed by its hash.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Texts by code. The codes of the two kinds of messages have 8 and 16 digits, so they cannot collide.
#[derive(Clone, Debug, Default)]
pub struct Messages(BTreeMap<u64, Box<str>>);

/// Texts, and the models that each one is for. An empty list of models means all the others.
type Texts = BTreeMap<String, Vec<String>>;

#[derive(Deserialize)]
struct List {
    device_error: BTreeMap<String, Texts>,
    device_hms: BTreeMap<String, Texts>,
}

/// This printer, and the older one with the same two nozzles.
const MODELS: [&str; 2] = ["X2D", "H2D"];

impl Messages {
    pub fn read(list: &str) -> Result<Self, serde_json::Error> {
        let List {
            device_error,
            device_hms,
        } = serde_json::from_str(list)?;
        Ok(Self(
            device_error
                .into_iter()
                .chain(device_hms)
                .filter_map(|(code, texts)| Some((number(&code)?, for_this_printer(texts)?)))
                .collect(),
        ))
    }

    /// `code` as the manual writes it, `0300 8003`.
    pub fn find(&self, code: &str) -> Option<&str> {
        self.0.get(&number(code)?).map(Box::as_ref)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn number(code: &str) -> Option<u64> {
    let digits: String = code.chars().filter(|c| *c != ' ').collect();
    u64::from_str_radix(&digits, 16).ok()
}

fn for_this_printer(texts: Texts) -> Option<Box<str>> {
    let of = |model: &str| {
        texts
            .iter()
            .find(|(_, models)| models.iter().any(|m| m == model))
    };
    MODELS
        .iter()
        .find_map(|model| of(model))
        .or_else(|| texts.iter().find(|(_, models)| models.is_empty()))
        .map(|(text, _)| text.trim().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_gets_the_text_for_this_printer() {
        let list = r#"{
            "device_error": {
                "03008003": {"for all": []},
                "07008011": {"for the P1S": ["P1S"], "for the H2D": ["H2D", "H2S"], "for the rest": []},
                "07FF8007": {"for the H2D": ["H2D"], "for the X2D": ["X2D"]},
                "05004003": {"for the A1": ["A1"]}
            },
            "device_hms": {"0C00030000030008": {" loose strands ": []}}
        }"#;
        let messages = Messages::read(list).expect("a list");
        assert_eq!(messages.find("0300 8003"), Some("for all"));
        assert_eq!(messages.find("0700 8011"), Some("for the H2D"));
        assert_eq!(messages.find("07FF 8007"), Some("for the X2D"));
        assert_eq!(
            messages.find("0500 4003"),
            None,
            "a text for another model may be wrong"
        );
        assert_eq!(messages.find("0C00 0300 0003 0008"), Some("loose strands"));
        assert_eq!(messages.find("FFFF FFFF"), None);
        assert_eq!(messages.find("<b>"), None);
        assert_eq!(messages.len(), 4);
    }
}
