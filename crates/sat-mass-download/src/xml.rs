use crate::MassDownloadError;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::BTreeMap;

#[derive(Debug)]
pub(crate) struct XmlNode {
    pub(crate) local_name: String,
    pub(crate) path: Vec<String>,
    pub(crate) attributes: BTreeMap<String, String>,
    pub(crate) text: String,
}

impl XmlNode {
    pub(crate) fn attribute(&self, local_name: &str) -> Option<&str> {
        self.attributes
            .get(&local_name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

#[derive(Debug)]
pub(crate) struct XmlDocument {
    nodes: Vec<XmlNode>,
}

impl XmlDocument {
    pub(crate) fn parse(source: &str) -> Result<Self, MassDownloadError> {
        let mut reader = Reader::from_str(source);
        reader.config_mut().trim_text(true);
        let mut stack: Vec<(String, usize)> = Vec::new();
        let mut nodes: Vec<XmlNode> = Vec::new();

        loop {
            match reader.read_event() {
                Ok(Event::Start(start)) => {
                    let local_name = local_name(start.local_name().as_ref());
                    let path = stack
                        .iter()
                        .map(|(name, _)| name.clone())
                        .chain(std::iter::once(local_name.clone()))
                        .collect();
                    let attributes = attributes(&reader, start.attributes())?;
                    let index = nodes.len();
                    nodes.push(XmlNode {
                        local_name: local_name.clone(),
                        path,
                        attributes,
                        text: String::new(),
                    });
                    stack.push((local_name, index));
                }
                Ok(Event::Empty(empty)) => {
                    let local_name = local_name(empty.local_name().as_ref());
                    let path = stack
                        .iter()
                        .map(|(name, _)| name.clone())
                        .chain(std::iter::once(local_name.clone()))
                        .collect();
                    nodes.push(XmlNode {
                        local_name,
                        path,
                        attributes: attributes(&reader, empty.attributes())?,
                        text: String::new(),
                    });
                }
                Ok(Event::Text(text)) => {
                    if let Some((_, index)) = stack.last() {
                        let value = text.unescape().map_err(|error| {
                            MassDownloadError::MalformedResponse(error.to_string())
                        })?;
                        nodes[*index].text.push_str(&value);
                    }
                }
                Ok(Event::CData(text)) => {
                    if let Some((_, index)) = stack.last() {
                        let decoded = text.decode().map_err(|error| {
                            MassDownloadError::MalformedResponse(error.to_string())
                        })?;
                        nodes[*index].text.push_str(&decoded);
                    }
                }
                Ok(Event::End(_)) => {
                    stack.pop().ok_or_else(|| {
                        MassDownloadError::MalformedResponse(
                            "unexpected closing XML element".to_owned(),
                        )
                    })?;
                }
                Ok(Event::Eof) => break,
                Ok(_) => {}
                Err(error) => {
                    return Err(MassDownloadError::MalformedResponse(error.to_string()));
                }
            }
        }

        if !stack.is_empty() {
            return Err(MassDownloadError::MalformedResponse(
                "unclosed XML element".to_owned(),
            ));
        }
        let document = Self { nodes };
        document.reject_soap_fault()?;
        Ok(document)
    }

    pub(crate) fn node(&self, local_name: &str) -> Option<&XmlNode> {
        let local_name = local_name.to_ascii_lowercase();
        self.nodes.iter().find(|node| node.local_name == local_name)
    }

    pub(crate) fn nodes(&self, local_name: &str) -> impl Iterator<Item = &XmlNode> {
        let local_name = local_name.to_ascii_lowercase();
        self.nodes
            .iter()
            .filter(move |node| node.local_name == local_name)
    }

    fn reject_soap_fault(&self) -> Result<(), MassDownloadError> {
        let Some(fault) = self.node("fault") else {
            return Ok(());
        };
        let is_fault_descendant = |node: &&XmlNode| {
            node.path.len() > fault.path.len() && node.path[..fault.path.len()] == fault.path
        };
        let code = self
            .nodes
            .iter()
            .filter(is_fault_descendant)
            .find(|node| node.local_name == "faultcode")
            .map(|node| node.text.trim().to_owned())
            .unwrap_or_default();
        let message = self
            .nodes
            .iter()
            .filter(is_fault_descendant)
            .find(|node| node.local_name == "faultstring")
            .map(|node| node.text.trim().to_owned())
            .unwrap_or_default();
        Err(MassDownloadError::SoapFault { code, message })
    }
}

fn local_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name).to_ascii_lowercase()
}

fn attributes<'a>(
    reader: &Reader<&[u8]>,
    attributes: quick_xml::events::attributes::Attributes<'a>,
) -> Result<BTreeMap<String, String>, MassDownloadError> {
    attributes
        .map(|attribute| {
            let attribute = attribute
                .map_err(|error| MassDownloadError::MalformedResponse(error.to_string()))?;
            let name = local_name(attribute.key.local_name().as_ref());
            let value = attribute
                .decode_and_unescape_value(reader.decoder())
                .map_err(|error| MassDownloadError::MalformedResponse(error.to_string()))?
                .into_owned();
            Ok((name, value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_namespace_local_names_and_unescapes_values() {
        let document = XmlDocument::parse(
            r#"<s:Envelope xmlns:s="urn:s"><s:Body><x:Result xmlns:x="urn:x" Code="5000" Message="A &amp; B">text</x:Result></s:Body></s:Envelope>"#,
        )
        .unwrap();
        let result = document.node("result").unwrap();
        assert_eq!(result.attribute("code"), Some("5000"));
        assert_eq!(result.attribute("message"), Some("A & B"));
        assert_eq!(result.text, "text");
    }

    #[test]
    fn returns_soap_fault() {
        let error = XmlDocument::parse(
            "<Envelope><Body><Fault><faultcode>a:Bad</faultcode><faultstring>broken</faultstring></Fault></Body></Envelope>",
        )
        .unwrap_err();
        assert!(matches!(
            error,
            MassDownloadError::SoapFault { ref code, ref message }
                if code == "a:Bad" && message == "broken"
        ));
    }
}
