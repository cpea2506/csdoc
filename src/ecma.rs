//! Parser for the ECMA-style XML files in `dotnet/dotnet-api-docs/xml`.
//!
//! One file describes one type: its signatures in several languages, assembly
//! info, base type, interfaces, docs, and every member. Elements may carry a
//! `FrameworkAlternate="net-8.0;net-9.0"` attribute, which restricts them to
//! those frameworks.

use crate::kind::{MemberKind, TypeKind};
use anyhow::{Context, Result};
use roxmltree::Node;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct EcmaType {
    /// `DocId` without `T:`, e.g. ``System.Collections.Generic.List`1``.
    pub docid: String,
    pub namespace: String,
    /// Display name, e.g. `List<T>` or `Dictionary<TKey,TValue>.KeyCollection`.
    pub name: String,
    pub kind: TypeKind,
    pub signature: String,
    pub assembly: Option<String>,
    pub base: Option<String>,
    pub interfaces: Vec<String>,
    pub obsolete: Option<String>,
    pub experimental: bool,
    /// Text of its `[System.AttributeUsage(...)]`, if it has one (attribute classes only).
    pub attribute_usage: Option<String>,
    /// Source text of the `<Docs>` element (re-parsed at render time).
    pub docs: String,
    pub members: Vec<EcmaMember>,
}

#[derive(Debug, Clone)]
pub struct EcmaMember {
    /// `DocId` with prefix, e.g. ``M:System.Collections.Generic.List`1.Add(`0)``.
    pub docid: String,
    pub name: String,
    pub kind: MemberKind,
    pub signature: String,
    pub value: Option<String>,
    pub return_type: Option<String>,
    pub param_names: Vec<String>,
    pub param_types: Vec<String>,
    pub obsolete: Option<String>,
    pub experimental: bool,
    pub docs: String,
}

impl EcmaMember {
    /// Explicit interface implementations have dotted names, e.g. `System.Collections.IList.Add`.
    pub fn is_explicit_impl(&self) -> bool {
        self.name.contains('.') && !self.name.starts_with('.')
    }
}

/// True when an element applies to `moniker` (no `FrameworkAlternate` means "all").
fn in_framework(node: Node, moniker: &str) -> bool {
    match node.attribute("FrameworkAlternate") {
        None => true,
        Some(list) => list.split(';').any(|framework| framework.trim() == moniker),
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|candidate| candidate.has_tag_name(tag))
}

fn text_of(node: Option<Node>) -> Option<String> {
    node.and_then(|element| element.text())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// Pick the `<X Language="lang" Value=…>` that applies to the framework.
fn signature(node: Node, tag: &str, language: &str, moniker: &str) -> Option<String> {
    let mut fallback = None;

    for element in node.children().filter(|element| {
        element.has_tag_name(tag) && element.attribute("Language") == Some(language)
    }) {
        let value = element.attribute("Value").map(str::to_string);

        if element.attribute("FrameworkAlternate").is_some() {
            if in_framework(element, moniker) {
                return value;
            }
        } else if fallback.is_none() {
            fallback = value;
        }
    }

    fallback
}

/// Returns (obsolete message, experimental, `AttributeUsage` text) from `<Attributes>`.
fn attributes(node: Node, moniker: &str) -> (Option<String>, bool, Option<String>) {
    let mut obsolete = None;
    let mut experimental = false;
    let mut usage = None;

    if let Some(attributes_node) = child(node, "Attributes") {
        for attribute in attributes_node
            .children()
            .filter(|element| element.has_tag_name("Attribute") && in_framework(*element, moniker))
        {
            let Some(name) = attribute
                .children()
                .find(|element| {
                    element.has_tag_name("AttributeName")
                        && element.attribute("Language") == Some("C#")
                })
                .and_then(|element| element.text())
            else {
                continue;
            };

            if name.starts_with("[System.Obsolete") {
                let message = name
                    .split_once('"')
                    .and_then(|(_, rest)| rest.split_once('"'))
                    .map_or_default(|(quoted, _)| quoted.to_string());
                obsolete = Some(message);
            } else if name.starts_with("[System.Diagnostics.CodeAnalysis.Experimental") {
                experimental = true;
            } else if name.starts_with("[System.AttributeUsage") {
                usage = Some(name.to_string());
            }
        }
    }

    (obsolete, experimental, usage)
}

fn docs_source(text: &str, node: Node) -> String {
    child(node, "Docs").map_or_default(|docs_node| text[docs_node.range()].to_string())
}

/// Parse one type file. `members` holds the member `DocId`s that exist in the framework;
/// any other member is dropped.
pub fn parse_type(
    text: &str,
    moniker: &str,
    namespace: &str,
    members: &HashSet<String>,
) -> Result<EcmaType> {
    let document = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .context("parsing type XML")?;
    let root = document.root_element();
    let name = root.attribute("Name").unwrap_or_default().to_string();
    let docid = signature(root, "TypeSignature", "DocId", moniker).map_or_else(
        || root.attribute("FullName").unwrap_or_default().to_string(),
        |docid_text| docid_text.trim_start_matches("T:").to_string(),
    );
    let signature_cs = signature(root, "TypeSignature", "C#", moniker).unwrap_or_default();
    let base = child(root, "Base").and_then(|base_node| text_of(child(base_node, "BaseTypeName")));
    let kind = TypeKind::from_signature(&signature_cs, base.as_deref());
    let assembly = root
        .children()
        .filter(|element| element.has_tag_name("AssemblyInfo"))
        .filter_map(|element| text_of(child(element, "AssemblyName")))
        .find(|assembly_name| assembly_name != "mscorlib" && assembly_name != "netstandard");
    let interfaces = parse_interfaces(root, moniker);
    let (obsolete, experimental, attribute_usage) = attributes(root, moniker);

    let parsed_members = child(root, "Members").map_or_default(|members_node| {
        members_node
            .children()
            .filter(|node| node.has_tag_name("Member"))
            .filter_map(|node| parse_member(node, text, moniker, members))
            .collect()
    });

    Ok(EcmaType {
        docid,
        namespace: namespace.to_string(),
        name,
        kind,
        signature: signature_cs,
        assembly,
        base,
        interfaces,
        obsolete,
        experimental,
        attribute_usage,
        docs: docs_source(text, root),
        members: parsed_members,
    })
}

/// The sorted, de-duplicated interface names of a type.
fn parse_interfaces(root: Node, moniker: &str) -> Vec<String> {
    child(root, "Interfaces").map_or_default(|interfaces_node| {
        let names = |filter: bool| -> Vec<String> {
            let mut names: Vec<String> = interfaces_node
                .children()
                .filter(|node| {
                    node.has_tag_name("Interface") && (!filter || in_framework(*node, moniker))
                })
                .filter_map(|node| text_of(child(node, "InterfaceName")))
                .collect();
            names.sort();
            names.dedup();

            names
        };
        // Some files tag every `<Interface>` with one older framework only. The filter would
        // drop them all, so keep them in that case.
        let filtered = names(true);

        if filtered.is_empty() {
            names(false)
        } else {
            filtered
        }
    })
}

/// Parse one `<Member>`. Returns `None` for members that are not in `framework_members`.
fn parse_member(
    node: Node,
    text: &str,
    moniker: &str,
    framework_members: &HashSet<String>,
) -> Option<EcmaMember> {
    let docid = signature(node, "MemberSignature", "DocId", moniker)?;

    if !framework_members.contains(&docid) {
        return None;
    }

    let name = node.attribute("MemberName").unwrap_or_default().to_string();
    let member_type = text_of(child(node, "MemberType")).unwrap_or_default();
    let kind = MemberKind::from_ecma(&member_type, &name);
    let member_signature =
        signature(node, "MemberSignature", "C#", moniker).unwrap_or_else(|| name.clone());
    let return_type = child(node, "ReturnValue")
        .and_then(|return_value| {
            return_value
                .children()
                .filter(|child_node| {
                    child_node.has_tag_name("ReturnType") && in_framework(*child_node, moniker)
                })
                .find_map(|child_node| text_of(Some(child_node)))
        })
        .filter(|return_type| return_type != "System.Void");
    let (param_names, param_types) =
        parse_parameters(node, moniker, expected_parameter_count(&docid))
            .into_iter()
            .unzip();
    let (obsolete, experimental, _) = attributes(node, moniker);

    Some(EcmaMember {
        docid,
        name,
        kind,
        signature: member_signature,
        value: text_of(child(node, "MemberValue")),
        return_type,
        param_names,
        param_types,
        obsolete,
        experimental,
        docs: docs_source(text, node),
    })
}

/// Parameter count from a member `DocId`, e.g. `M:T.M(System.Int32,System.String)` -> 2.
fn expected_parameter_count(docid: &str) -> usize {
    docid.split_once('(').map_or(0, |(_, rest)| {
        let inner = rest.trim_end_matches(|ch| ch != ')').trim_end_matches(')');
        let mut depth = 0;

        1 + inner
            .chars()
            .filter(|ch| {
                match ch {
                    '{' | '[' | '(' => depth += 1,
                    '}' | ']' | ')' => depth -= 1,
                    ',' if depth == 0 => return true,
                    _ => {}
                }

                false
            })
            .count()
    })
}

/// The `(name, type)` pairs of a member's parameters. `expected` is the count the `DocId` shows.
fn parse_parameters(member: Node, moniker: &str, expected: usize) -> Vec<(String, String)> {
    let collect = |filter: bool| -> Vec<(String, String)> {
        child(member, "Parameters").map_or_default(|parameters_node| {
            parameters_node
                .children()
                .filter(|node| {
                    node.has_tag_name("Parameter") && (!filter || in_framework(*node, moniker))
                })
                .filter_map(|node| {
                    Some((
                        node.attribute("Name")?.to_string(),
                        node.attribute("Type")?.to_string(),
                    ))
                })
                .collect()
        })
    };
    let parameters = collect(true);

    if parameters.len() == expected {
        return parameters;
    }

    // Same quirk as `<Interfaces>`: every parameter is tagged for older frameworks only.
    let all = collect(false);

    if all.len() == expected {
        all
    } else {
        parameters
    }
}

/// Namespace docs from `xml/ns-<Namespace>.xml`: returns the `<Docs>` source text.
pub fn parse_namespace_docs(text: &str) -> Result<String> {
    let document = roxmltree::Document::parse(text).context("parsing namespace XML")?;
    Ok(docs_source(text, document.root_element()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = include_str!("../tests/fixtures/List_1.xml");

    fn members() -> HashSet<String> {
        [
            "M:System.Collections.Generic.List`1.Add(`0)",
            "P:System.Collections.Generic.List`1.Count",
            "M:System.Collections.Generic.List`1.#ctor",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    }

    #[test]
    fn parses_list_fixture() {
        let parsed =
            parse_type(LIST, "net-10.0", "System.Collections.Generic", &members()).unwrap();
        assert_eq!(parsed.docid, "System.Collections.Generic.List`1");
        assert_eq!(parsed.name, "List<T>");
        assert_eq!(parsed.kind, TypeKind::Class);
        assert_eq!(parsed.assembly.as_deref(), Some("System.Collections"));
        assert_eq!(parsed.base.as_deref(), Some("System.Object"));
        assert!(parsed.signature.starts_with("public class List<T>"));
        assert!(parsed.docs.starts_with("<Docs>"));
        // Only members that exist in the framework are kept.
        assert_eq!(parsed.members.len(), 3);
        let add_method = parsed
            .members
            .iter()
            .find(|member| member.name == "Add")
            .unwrap();
        assert_eq!(add_method.kind, MemberKind::Method);
        assert_eq!(add_method.signature, "public void Add (T item);");
        assert_eq!(add_method.param_types, vec!["T"]);
        assert!(add_method.return_type.is_none());
    }

    #[test]
    fn framework_alternate_filter() {
        let xml = r#"<Interfaces><Interface FrameworkAlternate="net-8.0;net-9.0"><InterfaceName>A</InterfaceName></Interface><Interface><InterfaceName>B</InterfaceName></Interface></Interfaces>"#;
        let document = roxmltree::Document::parse(xml).unwrap();
        let kept: Vec<_> = document
            .root_element()
            .children()
            .filter(|element| in_framework(*element, "net-10.0"))
            .filter_map(|element| text_of(child(element, "InterfaceName")))
            .collect();
        assert_eq!(kept, vec!["B"]);
    }
}
