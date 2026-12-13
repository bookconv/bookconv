//! EPUB font obfuscation, keyed by the package's unique identifier.

use super::{destination, parse_xml};
use roxmltree::Document;
use sha1::{Digest, Sha1};
use std::collections::HashMap;

const XMLENC: &str = "http://www.w3.org/2001/04/xmlenc#";
const IDPF: &str = "http://www.idpf.org/2008/embedding";
const DC: &str = "http://purl.org/dc/elements/1.1/";

#[derive(Default)]
pub(super) struct Obfuscation {
    // A listed font with an unsupported method must not be treated as plain.
    methods: HashMap<String, bool>,
    key: Option<[u8; 20]>,
}

impl Obfuscation {
    pub(super) fn read(encryption: Option<&str>, package: &Document<'_>) -> Self {
        let Some(doc) = encryption.and_then(|xml| parse_xml(xml).ok()) else {
            return Self::default();
        };
        let mut methods = HashMap::new();
        for entry in doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name((XMLENC, "EncryptedData")))
        {
            let supported = entry
                .children()
                .find(|n| n.has_tag_name((XMLENC, "EncryptionMethod")))
                .and_then(|node| node.attribute("Algorithm"))
                == Some(IDPF);
            let Some(uri) = entry
                .children()
                .find(|n| n.has_tag_name((XMLENC, "CipherData")))
                .and_then(|node| {
                    node.children()
                        .find(|n| n.has_tag_name((XMLENC, "CipherReference")))
                })
                .and_then(|node| node.attribute("URI"))
                .and_then(|uri| destination("encryption.xml", uri))
                .filter(|uri| uri.fragment.is_empty())
            else {
                continue;
            };
            methods
                .entry(uri.path)
                .and_modify(|value| *value = false)
                .or_insert(supported);
        }

        let key = package
            .root_element()
            .attribute("unique-identifier")
            .and_then(|id| {
                let identifier = package.descendants().find(|n| {
                    n.has_tag_name((DC, "identifier")) && n.attribute("id") == Some(id)
                })?;
                let value: String = identifier
                    .children()
                    .filter(|node| node.is_text())
                    .filter_map(|node| node.text())
                    .flat_map(str::chars)
                    .filter(|c| !matches!(c, ' ' | '\t' | '\r' | '\n'))
                    .collect();
                (!value.is_empty()).then(|| Sha1::digest(value.as_bytes()).into())
            });
        Self { methods, key }
    }

    pub(super) fn restore(&self, path: &str, bytes: &mut [u8]) -> bool {
        match (self.methods.get(path), self.key.as_ref()) {
            (None, _) => true,
            (Some(true), Some(key)) => {
                for (byte, mask) in bytes.iter_mut().take(1040).zip(key.iter().cycle()) {
                    *byte ^= mask;
                }
                true
            }
            _ => false,
        }
    }
}
