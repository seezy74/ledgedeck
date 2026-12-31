//! The files in `i18n/`, taken apart.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};
use fluent_syntax::parser;

/// Stands for a value that is inserted.
pub const SLOT: char = '\u{1}';

/// The codes of all languages that there are texts in.
pub fn languages() -> Vec<String> {
    let files = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n")).unwrap();
    let directories = files.filter_map(|entry| {
        let entry = entry.unwrap();
        let is_language = entry.path().is_dir();
        is_language.then(|| entry.file_name().into_string().unwrap())
    });
    directories.collect()
}

pub struct Messages(pub Vec<Message>);

pub struct Message {
    pub name: String,
    pub arguments: BTreeSet<String>,
    /// With a [`SLOT`] for every value, one for every combination of the cases.
    pub texts: Vec<String>,
}

impl Messages {
    pub fn read(language: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let path = root.join(format!("i18n/{language}/ledgedeck.ftl"));
        let resource = parser::parse(fs::read_to_string(path).unwrap());
        let messages = resource.unwrap().body.into_iter().filter_map(|entry| {
            let Entry::Message(message) = entry else {
                return None;
            };
            assert!(message.attributes.is_empty(), "not used so far");
            let mut read = Message {
                name: message.id.name,
                arguments: BTreeSet::new(),
                texts: Vec::new(),
            };
            read.texts = read.expand(&message.value.unwrap());
            Some(read)
        });
        Self(messages.collect())
    }

    /// Whether one of the texts is exactly this one.
    pub fn have(&self, text: &str) -> bool {
        let mut texts = self.0.iter().flat_map(|message| &message.texts);
        texts.any(|other| other == text)
    }
}

impl Message {
    fn expand(&mut self, pattern: &Pattern<String>) -> Vec<String> {
        let mut texts = vec![String::new()];
        for element in &pattern.elements {
            let parts = match element {
                PatternElement::TextElement { value } => vec![value.clone()],
                PatternElement::Placeable { expression } => self.values(expression),
            };
            texts = texts
                .iter()
                .flat_map(|text| parts.iter().map(move |part| format!("{text}{part}")))
                .collect();
        }
        texts
    }

    fn values(&mut self, expression: &Expression<String>) -> Vec<String> {
        match expression {
            Expression::Inline(InlineExpression::VariableReference { id }) => {
                self.arguments.insert(id.name.clone());
                vec![SLOT.into()]
            }
            Expression::Select {
                selector: InlineExpression::VariableReference { id },
                variants,
            } => {
                self.arguments.insert(id.name.clone());
                let mut texts = Vec::new();
                for variant in variants {
                    texts.extend(self.expand(&variant.value));
                }
                texts
            }
            other => panic!("{}: not used so far: {other:?}", self.name),
        }
    }
}
