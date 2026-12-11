//! A small read-only DOM over quick-xml: every element in one arena, with parent links, so
//! the parser can walk down paths and up to the device or rack that owns a parameter.

use anyhow::{Context, Result};
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};

pub type NodeId = usize;

#[derive(Debug)]
struct Node {
    tag: String,
    attrs: Vec<(String, String)>,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    text: String,
}

#[derive(Debug)]
pub struct Doc {
    nodes: Vec<Node>,
}

impl Doc {
    pub fn parse(text: &str) -> Result<Doc> {
        let mut reader = quick_xml::Reader::from_str(text);
        let mut nodes: Vec<Node> = Vec::new();
        let mut stack: Vec<NodeId> = Vec::new();
        loop {
            match reader.read_event().context("reading the set's XML")? {
                Event::Start(start) => {
                    let id = push(&mut nodes, &stack, &start)?;
                    stack.push(id);
                }
                Event::Empty(start) => {
                    push(&mut nodes, &stack, &start)?;
                }
                Event::End(_) => {
                    stack.pop();
                }
                Event::Text(text) => {
                    if let Some(&top) = stack.last() {
                        let decoded = text.decode().context("decoding XML text")?;
                        if !decoded.trim().is_empty() {
                            nodes[top].text.push_str(decoded.trim());
                        }
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        anyhow::ensure!(!nodes.is_empty(), "the file holds no XML elements");
        Ok(Doc { nodes })
    }

    pub fn root(&self) -> NodeId {
        0
    }

    pub fn tag(&self, id: NodeId) -> &str {
        &self.nodes[id].tag
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        self.nodes[id]
            .attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn text(&self, id: NodeId) -> &str {
        &self.nodes[id].text
    }

    /// The first child with `tag`.
    pub fn child(&self, id: NodeId, tag: &str) -> Option<NodeId> {
        self.children(id)
            .iter()
            .copied()
            .find(|&c| self.tag(c) == tag)
    }

    /// Every child with `tag`.
    pub fn children_named<'a>(
        &'a self,
        id: NodeId,
        tag: &'a str,
    ) -> impl Iterator<Item = NodeId> + 'a {
        self.children(id)
            .iter()
            .copied()
            .filter(move |&c| self.tag(c) == tag)
    }

    /// Follows a `/`-separated path of child tags, taking the first match at each step.
    pub fn find(&self, id: NodeId, path: &str) -> Option<NodeId> {
        path.split('/')
            .filter(|step| !step.is_empty())
            .try_fold(id, |node, step| self.child(node, step))
    }

    /// Every node at the end of `path`, following every match at each step.
    pub fn find_all(&self, id: NodeId, path: &str) -> Vec<NodeId> {
        let mut current = vec![id];
        for step in path.split('/').filter(|step| !step.is_empty()) {
            current = current
                .iter()
                .flat_map(|&node| self.children_named(node, step))
                .collect();
        }
        current
    }

    /// The `Value` attribute of the node at `path`.
    pub fn value(&self, id: NodeId, path: &str) -> Option<&str> {
        self.attr(self.find(id, path)?, "Value")
    }

    pub fn f64(&self, id: NodeId, path: &str) -> Option<f64> {
        parse_number(self.value(id, path)?)
    }

    pub fn bool(&self, id: NodeId, path: &str) -> Option<bool> {
        self.f64(id, path).map(|n| n != 0.0)
    }

    pub fn string(&self, id: NodeId, path: &str) -> String {
        self.value(id, path).unwrap_or_default().to_string()
    }

    /// The nearest ancestor (or `id` itself) for which `test` holds.
    pub fn ancestor_where(&self, id: NodeId, test: impl Fn(NodeId) -> bool) -> Option<NodeId> {
        let mut node = Some(id);
        while let Some(current) = node {
            if test(current) {
                return Some(current);
            }
            node = self.parent(current);
        }
        None
    }
}

/// Live writes numbers as decimal text, sometimes with more digits than an f64 holds.
pub fn parse_number(text: &str) -> Option<f64> {
    match text {
        "true" => Some(1.0),
        "false" => Some(0.0),
        _ => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
    }
}

fn push(nodes: &mut Vec<Node>, stack: &[NodeId], start: &BytesStart) -> Result<NodeId> {
    let tag = String::from_utf8_lossy(start.name().as_ref()).into_owned();
    let mut attrs = Vec::new();
    for attr in start.attributes() {
        let attr = attr.context("reading an XML attribute")?;
        let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .context("reading an XML attribute value")?
            .into_owned();
        attrs.push((key, value));
    }
    let id = nodes.len();
    let parent = stack.last().copied();
    nodes.push(Node {
        tag,
        attrs,
        parent,
        children: Vec::new(),
        text: String::new(),
    });
    if let Some(parent) = parent {
        nodes[parent].children.push(id);
    }
    Ok(id)
}
