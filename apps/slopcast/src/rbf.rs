//! RBF, the binary XML the title's UI layouts are stored in: read into a
//! tree, changed, written back. A file written unchanged is the same bytes
//! (checked on all 1152 RBF files of the title's `ui_content.rpf`).
//!
//! `RBF0`, then for the newer variant `fb ff` and a u16 version; then
//! records. A record's u16 tag is a name's index (low 12 bits) and a type
//! (high 4); an index not seen before is followed by the name. `ffff` ends
//! an element, `fffd` is an element's text. Numbers are 8 bytes wide in the
//! newer variant, 4 in the older.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// An element. `head` is as read; its third number counts attributes.
    Element { name: String, head: [u16; 3], children: Vec<Node> },
    /// An attribute, or an element with only a value: its type and bytes.
    Value { name: String, kind: u8, bytes: Vec<u8> },
    /// An element's text, with its closing zero.
    Text(Vec<u8>),
}

const WHOLE: u8 = 1;
const TRUE: u8 = 2;
const FALSE: u8 = 3;
const NUMBER: u8 = 4;
const STRING: u8 = 6;

pub struct Document {
    /// `None` for the older variant.
    pub version: Option<u16>,
    pub root: Node,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or_else(|| format!("ends early at {:#x}", self.at))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn u16(&mut self) -> Result<u16, String> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
}

/// Reads the document at the start of `bytes`; what follows it is ignored.
pub fn read(bytes: &[u8]) -> Result<Document, String> {
    let mut r = Reader { bytes, at: 0 };
    if r.take(4)? != b"RBF0" {
        return Err("not RBF".into());
    }
    let version = if bytes.get(4..6) == Some(&[0xfb, 0xff]) {
        r.at = 6;
        Some(r.u16()?)
    } else {
        None
    };
    let wide = if version.is_some() { 8 } else { 4 };
    let mut names: Vec<String> = Vec::new();
    let mut open: Vec<(String, [u16; 3], Vec<Node>)> = Vec::new();
    loop {
        let tag = r.u16()?;
        let node = match tag {
            0xffff => {
                let (name, head, children) = open.pop().ok_or("an end with nothing open")?;
                Node::Element { name, head, children }
            }
            0xfffd => {
                let n = r.take(4)?;
                let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
                Node::Text(r.take(n)?.to_vec())
            }
            _ => {
                let (index, kind) = ((tag & 0xfff) as usize, (tag >> 12) as u8);
                if index == names.len() {
                    let n = r.u16()? as usize;
                    names.push(String::from_utf8(r.take(n)?.to_vec()).map_err(|e| e.to_string())?);
                }
                let name = names.get(index).cloned().ok_or_else(|| format!("name {index} of {} at {:#x}", names.len(), r.at))?;
                let size = match kind {
                    0 => {
                        open.push((name, [r.u16()?, r.u16()?, r.u16()?], Vec::new()));
                        continue;
                    }
                    WHOLE | NUMBER => wide,
                    TRUE | FALSE => 0,
                    5 => wide * 3,
                    STRING => r.u16()? as usize,
                    _ => return Err(format!("type {kind} at {:#x}", r.at)),
                };
                Node::Value { name, kind, bytes: r.take(size)?.to_vec() }
            }
        };
        match open.last_mut() {
            Some((_, _, children)) => children.push(node),
            None if matches!(node, Node::Element { .. }) => return Ok(Document { version, root: node }),
            None => return Err("a value outside any element".into()),
        }
    }
}

impl Document {
    pub fn write(&self) -> Result<Vec<u8>, String> {
        let mut out = b"RBF0".to_vec();
        if let Some(v) = self.version {
            out.extend([0xfb, 0xff]);
            out.extend(v.to_le_bytes());
        }
        put(&self.root, &mut out, &mut HashMap::new())?;
        Ok(out)
    }
}

fn put_tag<'a>(name: &'a str, kind: u8, out: &mut Vec<u8>, names: &mut HashMap<&'a str, u16>) -> Result<(), String> {
    let next = names.len();
    let (index, new) = match names.get(name) {
        Some(&i) => (i, false),
        None if next < 0xffb => (next as u16, true),
        None => return Err("too many names".into()),
    };
    out.extend((index | u16::from(kind) << 12).to_le_bytes());
    if new {
        names.insert(name, index);
        out.extend((name.len() as u16).to_le_bytes());
        out.extend(name.as_bytes());
    }
    Ok(())
}

fn put<'a>(node: &'a Node, out: &mut Vec<u8>, names: &mut HashMap<&'a str, u16>) -> Result<(), String> {
    match node {
        Node::Text(t) => {
            out.extend([0xfd, 0xff]);
            out.extend((t.len() as u32).to_le_bytes());
            out.extend(t);
        }
        Node::Value { name, kind, bytes } => {
            put_tag(name, *kind, out, names)?;
            if *kind == STRING {
                out.extend((bytes.len() as u16).to_le_bytes());
            }
            out.extend(bytes);
        }
        Node::Element { name, head, children } => {
            put_tag(name, 0, out, names)?;
            head.iter().for_each(|h| out.extend(h.to_le_bytes()));
            for c in children {
                put(c, out, names)?;
            }
            out.extend([0xff, 0xff]);
        }
    }
    Ok(())
}

/// `<name>` with these children.
pub fn element(name: &str, children: Vec<Node>) -> Node {
    Node::Element { name: name.into(), head: [0; 3], children }
}

/// `<name type="kind">` with these children.
pub fn typed(name: &str, kind: &str, mut children: Vec<Node>) -> Node {
    children.insert(0, Node::Value { name: "type".into(), kind: STRING, bytes: kind.into() });
    Node::Element { name: name.into(), head: [0, 0, 1], children }
}

/// `<name>text</name>`.
pub fn text(name: &str, value: &str) -> Node {
    let mut t = value.as_bytes().to_vec();
    t.push(0);
    element(name, vec![Node::Text(t)])
}

/// `<name value="v"/>` (the newer variant's 8-byte numbers).
pub fn number(name: &str, v: f64) -> Node {
    Node::Value { name: name.into(), kind: NUMBER, bytes: v.to_le_bytes().into() }
}

/// `<name value="v"/>` for a whole number.
pub fn whole(name: &str, v: i64) -> Node {
    Node::Value { name: name.into(), kind: WHOLE, bytes: v.to_le_bytes().into() }
}

/// `<name x="x" y="y"/>`.
pub fn pair(name: &str, x: f64, y: f64) -> Node {
    Node::Element { name: name.into(), head: [0, 0, 2], children: vec![number("x", x), number("y", y)] }
}

pub fn flag(name: &str, on: bool) -> Node {
    Node::Value { name: name.into(), kind: if on { TRUE } else { FALSE }, bytes: Vec::new() }
}

impl Node {
    pub fn name(&self) -> &str {
        match self {
            Node::Element { name, .. } | Node::Value { name, .. } => name,
            Node::Text(_) => "",
        }
    }

    pub fn children(&self) -> &[Node] {
        match self {
            Node::Element { children, .. } => children,
            _ => &[],
        }
    }

    pub fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match self {
            Node::Element { children, .. } => Some(children),
            _ => None,
        }
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children().iter().find(|c| c.name() == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Node> {
        self.children_mut()?.iter_mut().find(|c| c.name() == name)
    }

    /// The text of the child element `name`.
    pub fn child_text(&self, name: &str) -> Option<&str> {
        self.child(name)?.children().iter().find_map(|c| match c {
            Node::Text(t) => std::str::from_utf8(t.strip_suffix(&[0]).unwrap_or(t)).ok(),
            _ => None,
        })
    }

    /// The `type` attribute.
    pub fn kind(&self) -> Option<&str> {
        match self.child("type")? {
            Node::Value { bytes, .. } => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    pub fn set_kind(&mut self, kind: &str) -> Option<()> {
        match self.child_mut("type")? {
            Node::Value { bytes, .. } => *bytes = kind.into(),
            _ => return None,
        }
        Some(())
    }

    /// Puts `child` in place of the child of its name, else first after the
    /// element's own `type`.
    pub fn set(&mut self, child: Node) -> Option<()> {
        let children = self.children_mut()?;
        match children.iter().position(|c| c.name() == child.name()) {
            Some(i) => children[i] = child,
            None => {
                let at = usize::from(children.first().is_some_and(|c| c.name() == "type"));
                children.insert(at, child);
            }
        }
        Some(())
    }

    pub fn push(&mut self, child: Node) -> Option<()> {
        self.children_mut()?.push(child);
        Some(())
    }

    /// The first element inside this one (or itself) whose `<Name>` is `name`.
    pub fn named_mut(&mut self, name: &str) -> Option<&mut Node> {
        if self.child_text("Name") == Some(name) {
            return Some(self);
        }
        self.children_mut()?.iter_mut().find_map(|c| c.named_mut(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_is_written_as_it_was_read() {
        let root = element("Panel", vec![text("Name", "A"), pair("Scale", 0.5, 1.0), flag("Visible", false), typed("Item", "rage__x", vec![number("width", 232.0), text("Name", "B")])]);
        for version in [Some(1), None] {
            // The older variant's numbers are 4 bytes; none is in its sample.
            let root = if version.is_some() { root.clone() } else { element("Panel", vec![text("Name", "A"), flag("On", true)]) };
            let bytes = Document { version, root: root.clone() }.write().unwrap();
            let back = read(&bytes).unwrap();
            assert_eq!(back.root, root);
            assert_eq!(back.version, version);
            assert_eq!(back.write().unwrap(), bytes);
        }
    }

    #[test]
    fn a_cut_or_foreign_file_is_refused() {
        let bytes = Document { version: Some(1), root: element("P", vec![text("Name", "A")]) }.write().unwrap();
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n]).is_err(), "{n}");
        }
        assert!(read(b"PSIN0000").is_err());
    }

    #[test]
    fn an_element_is_found_by_its_name_and_changed() {
        let mut root = element("P", vec![typed("Item", "a", vec![text("Name", "X")])]);
        let x = root.named_mut("X").unwrap();
        x.set_kind("b").unwrap();
        x.set(flag("Visible", false)).unwrap();
        assert_eq!(x.kind(), Some("b"));
        assert_eq!(x.children()[1].name(), "Visible");
        assert!(root.named_mut("Y").is_none());
    }
}
