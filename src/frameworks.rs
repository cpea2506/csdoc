//! Parses `xml/FrameworksIndex/<moniker>.xml`, which lists every namespace,
//! type and member that ships in a given framework (for example `net-10.0`).

use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;

#[derive(Debug, Default)]
pub struct FrameworkType {
    /// Type `DocId` without the `T:` prefix, e.g. ``System.Collections.Generic.List`1``.
    pub id: String,
    /// Member `DocId`s with prefix, e.g. ``M:System.Collections.Generic.List`1.Add(`0)``.
    pub members: HashSet<String>,
}

#[derive(Debug, Default)]
pub struct Framework {
    pub moniker: String,
    /// namespace name -> types in it
    pub namespaces: BTreeMap<String, Vec<FrameworkType>>,
}

impl Framework {
    pub fn load(xml_root: &Path, moniker: &str) -> Result<Self> {
        let path = xml_root
            .join("FrameworksIndex")
            .join(format!("{moniker}.xml"));
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading framework index {}", path.display()))?;

        Self::parse(&text, moniker)
    }

    pub fn parse(text: &str, moniker: &str) -> Result<Self> {
        let doc = roxmltree::Document::parse(text).context("parsing framework index")?;
        let mut fw = Framework {
            moniker: moniker.to_string(),
            ..Default::default()
        };

        for ns in doc
            .root_element()
            .children()
            .filter(|element| element.has_tag_name("Namespace"))
        {
            let ns_name = ns.attribute("Name").unwrap_or_default().to_string();
            let types = fw.namespaces.entry(ns_name).or_default();

            for ty in ns.children().filter(|element| element.has_tag_name("Type")) {
                let id = ty.attribute("Id").unwrap_or_default();
                let id = id.strip_prefix("T:").unwrap_or(id).to_string();
                let members = ty
                    .children()
                    .filter(|element| element.has_tag_name("Member"))
                    .filter_map(|member_node| member_node.attribute("Id").map(str::to_string))
                    .collect();
                types.push(FrameworkType { id, members });
            }
        }

        Ok(fw)
    }

    pub fn type_count(&self) -> usize {
        self.namespaces.values().map(Vec::len).sum()
    }
}

/// Relative path of the ECMA XML file for a type, given its namespace and `DocId`.
/// `System.Collections.Generic` + `System.Collections.Generic.Dictionary`2.KeyCollection`
/// -> `System.Collections.Generic/Dictionary`2+KeyCollection.xml`
pub fn type_file(namespace: &str, type_id: &str) -> String {
    let rel = if namespace.is_empty() {
        type_id
    } else {
        type_id
            .strip_prefix(namespace)
            .and_then(|rest| rest.strip_prefix('.'))
            .unwrap_or(type_id)
    };
    let folder = if namespace.is_empty() {
        "_global"
    } else {
        namespace
    };

    format!("{folder}/{}.xml", rel.replace('.', "+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Framework Name="net-10.0">
  <Assemblies><Assembly Name="System.Collections" Version="10.0.0.0" /></Assemblies>
  <Namespace Name="System.Collections.Generic">
    <Type Name="System.Collections.Generic.List&lt;T&gt;" Id="T:System.Collections.Generic.List`1">
      <Member Id="M:System.Collections.Generic.List`1.Add(`0)" />
      <Member Id="P:System.Collections.Generic.List`1.Count" />
    </Type>
  </Namespace>
</Framework>"#;

    #[test]
    fn parses_namespaces_types_members() {
        let fw = Framework::parse(SAMPLE, "net-10.0").unwrap();
        let types = &fw.namespaces["System.Collections.Generic"];
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].id, "System.Collections.Generic.List`1");
        assert!(
            types[0]
                .members
                .contains("M:System.Collections.Generic.List`1.Add(`0)")
        );
        assert!(
            !types[0]
                .members
                .contains("M:System.Collections.Generic.List`1.Clear")
        );
    }

    #[test]
    fn nested_type_file_path() {
        assert_eq!(
            type_file(
                "System.Collections.Generic",
                "System.Collections.Generic.Dictionary`2.KeyCollection"
            ),
            "System.Collections.Generic/Dictionary`2+KeyCollection.xml"
        );
        assert_eq!(type_file("System", "System.Int32"), "System/Int32.xml");
    }
}
