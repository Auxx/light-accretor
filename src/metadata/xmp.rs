//! The XMP editor (REQ-META-007; owner decision, 2026-12-15).
//!
//! Matches schemas by namespace URI, never by prefix, because writers pick
//! their own prefixes. A property is an attribute of an `rdf:Description` or a
//! child element of one; the editor removes and keeps whole subtrees.

use crate::{Error, Result};
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};

/// Namespace URIs of the schemas the core edits (REQ-META-003, 005, 007, 008).
pub const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
pub const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";
/// The gain map description (`hdrgm`), written by libultrahdr and Adobe.
pub const HDRGM: &str = "http://ns.adobe.com/hdr-gain-map/1.0/";
/// Google's container directory (`Container:Directory`) in gain map JPEGs.
pub const GCONTAINER: &str = "http://ns.google.com/photos/1.0/container/";
/// The items of Google's container (`Item:Mime`, `Item:Semantic`, ...).
pub const GCONTAINER_ITEM: &str = "http://ns.google.com/photos/1.0/container/item/";
/// Adobe's HDR description (`hdr_metadata`, as in the AVIF sample S3).
pub const HDR: &str = "http://ns.adobe.com/hdr-metadata/1.0/";
pub const XMP_NOTE: &str = "http://ns.adobe.com/xmp/note/";
pub const XMP_MM: &str = "http://ns.adobe.com/xap/1.0/mm/";
pub const XMP: &str = "http://ns.adobe.com/xap/1.0/";

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
const META_NS: &str = "adobe:ns:meta/";

/// Prefixes for schemas the core may have to add a property to.
const KNOWN_PREFIXES: [(&str, &str); 9] = [
    (EXIF, "exif"),
    (TIFF, "tiff"),
    (HDRGM, "hdrgm"),
    (GCONTAINER, "Container"),
    (GCONTAINER_ITEM, "Item"),
    (HDR, "hdr_metadata"),
    (XMP_NOTE, "xmpNote"),
    (XMP_MM, "xmpMM"),
    (XMP, "xmp"),
];

#[derive(Debug, Clone)]
struct Attr {
    ns: String,
    prefix: String,
    local: String,
    value: String,
}

#[derive(Debug, Clone)]
struct Element {
    ns: String,
    prefix: String,
    local: String,
    attrs: Vec<Attr>,
    children: Vec<Node>,
}

#[derive(Debug, Clone)]
enum Node {
    Element(Element),
    Text(String),
}

impl Attr {
    /// Whether this is an XMP property (not `rdf:about`, `xml:lang`, ...).
    fn is_property(&self) -> bool {
        !self.ns.is_empty() && self.ns != RDF && self.ns != XML_NS
    }
}

impl Element {
    fn has_element_children(&self) -> bool {
        self.children.iter().any(|c| matches!(c, Node::Element(_)))
    }

    /// The text of an element without child elements.
    fn simple_text(&self) -> Option<String> {
        if self.has_element_children() {
            return None;
        }
        Some(
            self.children
                .iter()
                .map(|c| match c {
                    Node::Text(t) => t.as_str(),
                    Node::Element(_) => "",
                })
                .collect(),
        )
    }

    fn is_property_of(&self, namespace: &str, name: &str) -> bool {
        self.ns == namespace && self.local == name
    }

    /// Removes the properties (attributes and child elements) for which
    /// `remove` says so, at any depth: inside structs and arrays too, such as
    /// the GPS of an IPTC Extension location (REQ-META-003).
    fn remove_properties_where(&mut self, remove: &dyn Fn(&str, &str) -> bool) {
        self.attrs
            .retain(|a| !(a.is_property() && remove(&a.ns, &a.local)));
        self.children.retain(|c| match c {
            Node::Element(e) => !remove(&e.ns, &e.local),
            Node::Text(_) => true,
        });
        for child in &mut self.children {
            if let Node::Element(e) = child {
                e.remove_properties_where(remove);
            }
        }
    }

    /// Whether a property for which `matches` says so is here, at any depth.
    fn any_property(&self, matches: &dyn Fn(&str, &str) -> bool) -> bool {
        self.attrs
            .iter()
            .any(|a| a.is_property() && matches(&a.ns, &a.local))
            || self.children.iter().any(|c| match c {
                Node::Element(e) => matches(&e.ns, &e.local) || e.any_property(matches),
                Node::Text(_) => false,
            })
    }

    fn has_properties(&self) -> bool {
        self.attrs.iter().any(Attr::is_property) || self.has_element_children()
    }
}

/// A parsed XMP packet: the `rdf:Description`s of its `rdf:RDF`.
#[derive(Debug, Clone)]
pub struct Xmp {
    toolkit: Option<String>,
    descriptions: Vec<Element>,
}

fn damaged(reason: impl Into<String>) -> Error {
    Error::Damaged(format!("XMP: {}", reason.into()))
}

fn split_name(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

/// The namespace a prefix is bound to in the open elements' declarations.
fn resolve(scopes: &[Vec<(String, String)>], prefix: &str, is_attribute: bool) -> Result<String> {
    if prefix == "xml" {
        return Ok(XML_NS.to_string());
    }
    if prefix.is_empty() && is_attribute {
        return Ok(String::new());
    }
    if let Some((_, ns)) = scopes
        .iter()
        .rev()
        .flat_map(|s| s.iter().rev())
        .find(|(p, _)| p == prefix)
    {
        return Ok(ns.clone());
    }
    if prefix.is_empty() {
        Ok(String::new())
    } else {
        Err(damaged(format!("the prefix \"{prefix}\" has no namespace")))
    }
}

/// Reads a start tag into an element, and opens its namespace scope.
fn open(tag: &BytesStart, scopes: &mut Vec<Vec<(String, String)>>) -> Result<Element> {
    let mut declarations = Vec::new();
    let mut raw = Vec::new();
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(|e| damaged(e.to_string()))?;
        let key = attribute.key.as_ref().to_string();
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|e| damaged(e.to_string()))?
            .into_owned();
        if key == "xmlns" {
            declarations.push((String::new(), value));
        } else if let Some(prefix) = key.strip_prefix("xmlns:") {
            declarations.push((prefix.to_string(), value));
        } else {
            raw.push((key, value));
        }
    }
    scopes.push(declarations);

    let name = tag.name().as_ref().to_string();
    let (prefix, local) = split_name(&name);
    let mut attrs = Vec::new();
    for (key, value) in raw {
        let (attr_prefix, attr_local) = split_name(&key);
        attrs.push(Attr {
            ns: resolve(scopes, attr_prefix, true)?,
            prefix: attr_prefix.to_string(),
            local: attr_local.to_string(),
            value,
        });
    }
    Ok(Element {
        ns: resolve(scopes, prefix, false)?,
        prefix: prefix.to_string(),
        local: local.to_string(),
        attrs,
        children: Vec::new(),
    })
}

fn push_text(stack: &mut [Element], text: &str) {
    if let Some(parent) = stack.last_mut() {
        if let Some(Node::Text(last)) = parent.children.last_mut() {
            last.push_str(text);
        } else {
            parent.children.push(Node::Text(text.to_string()));
        }
    }
}

/// Drops the indentation between child elements.
fn tidy(element: &mut Element) {
    if element.has_element_children() {
        element
            .children
            .retain(|c| !matches!(c, Node::Text(t) if t.trim().is_empty()));
    }
}

fn find_rdf(element: &Element) -> Option<&Element> {
    if element.ns == RDF && element.local == "RDF" {
        return Some(element);
    }
    element.children.iter().find_map(|c| match c {
        Node::Element(e) => find_rdf(e),
        Node::Text(_) => None,
    })
}

fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
}

fn escape_attribute(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
}

/// The namespace bound to a prefix in the scope the writer has open.
fn bound<'a>(scope: &'a [(String, String)], prefix: &str) -> &'a str {
    scope
        .iter()
        .rev()
        .find(|(p, _)| p == prefix)
        .map_or("", |(_, ns)| ns.as_str())
}

fn qualified(prefix: &str, local: &str) -> String {
    if prefix.is_empty() {
        local.to_string()
    } else {
        format!("{prefix}:{local}")
    }
}

/// Writes an element, declaring the namespaces it needs where they aren't
/// declared yet.
fn write_element(
    element: &Element,
    scope: &mut Vec<(String, String)>,
    depth: usize,
    out: &mut String,
) {
    let scope_len = scope.len();
    let mut needed = vec![(element.prefix.as_str(), element.ns.as_str())];
    for a in &element.attrs {
        if !a.prefix.is_empty() && a.prefix != "xml" {
            needed.push((a.prefix.as_str(), a.ns.as_str()));
        }
    }
    let mut declarations = String::new();
    for (prefix, ns) in needed {
        if bound(scope, prefix) != ns {
            scope.push((prefix.to_string(), ns.to_string()));
            let name = if prefix.is_empty() {
                "xmlns".to_string()
            } else {
                format!("xmlns:{prefix}")
            };
            declarations.push_str(&format!(" {name}=\""));
            escape_attribute(ns, &mut declarations);
            declarations.push('"');
        }
    }

    let name = qualified(&element.prefix, &element.local);
    out.push('<');
    out.push_str(&name);
    out.push_str(&declarations);
    for a in &element.attrs {
        out.push(' ');
        out.push_str(&qualified(&a.prefix, &a.local));
        out.push_str("=\"");
        escape_attribute(&a.value, out);
        out.push('"');
    }
    if element.children.is_empty() {
        out.push_str("/>");
    } else {
        out.push('>');
        let element_only = element
            .children
            .iter()
            .all(|c| matches!(c, Node::Element(_)));
        for child in &element.children {
            if element_only {
                out.push('\n');
                out.push_str(&"  ".repeat(depth + 1));
            }
            match child {
                Node::Element(e) => write_element(e, scope, depth + 1, out),
                Node::Text(t) => escape_text(t, out),
            }
        }
        if element_only {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
        out.push_str("</");
        out.push_str(&name);
        out.push('>');
    }
    scope.truncate(scope_len);
}

impl Xmp {
    pub fn parse(packet: &[u8]) -> Result<Xmp> {
        let text = std::str::from_utf8(packet).map_err(|e| damaged(format!("not UTF-8: {e}")))?;
        let text = text.trim_start_matches('\u{FEFF}');
        let mut reader = Reader::from_str(text);
        let mut stack: Vec<Element> = Vec::new();
        let mut scopes: Vec<Vec<(String, String)>> = Vec::new();
        let mut root: Option<Element> = None;

        fn attach(element: Element, stack: &mut [Element], root: &mut Option<Element>) {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(Node::Element(element));
            } else if root.is_none() {
                *root = Some(element);
            }
        }

        loop {
            match reader.read_event().map_err(|e| damaged(e.to_string()))? {
                Event::Start(tag) => stack.push(open(&tag, &mut scopes)?),
                Event::Empty(tag) => {
                    let element = open(&tag, &mut scopes)?;
                    scopes.pop();
                    attach(element, &mut stack, &mut root);
                }
                Event::End(_) => {
                    scopes.pop();
                    let mut element = stack.pop().ok_or_else(|| damaged("unbalanced tags"))?;
                    tidy(&mut element);
                    attach(element, &mut stack, &mut root);
                }
                Event::Text(t) => push_text(&mut stack, &t.xml10_content()),
                Event::CData(c) => push_text(&mut stack, &c.xml10_content()),
                Event::GeneralRef(r) => {
                    let resolved = if r.is_char_ref() {
                        r.resolve_char_ref()
                            .map_err(|e| damaged(e.to_string()))?
                            .map(String::from)
                    } else {
                        match &*r {
                            "amp" => Some("&".to_string()),
                            "lt" => Some("<".to_string()),
                            "gt" => Some(">".to_string()),
                            "quot" => Some("\"".to_string()),
                            "apos" => Some("'".to_string()),
                            _ => None,
                        }
                    };
                    let resolved =
                        resolved.ok_or_else(|| damaged(format!("unknown entity \"&{};\"", &*r)))?;
                    push_text(&mut stack, &resolved);
                }
                Event::Eof => break,
                _ => {}
            }
        }
        if !stack.is_empty() {
            return Err(damaged("the packet ends inside an element"));
        }
        let root = root.ok_or_else(|| damaged("no XML element"))?;
        let rdf = find_rdf(&root).ok_or_else(|| damaged("no rdf:RDF element"))?;
        let toolkit = root
            .attrs
            .iter()
            .find(|a| a.ns == META_NS && a.local == "xmptk")
            .map(|a| a.value.clone());
        let descriptions = rdf
            .children
            .iter()
            .filter_map(|c| match c {
                Node::Element(e) if e.ns == RDF && e.local == "Description" => Some(e.clone()),
                _ => None,
            })
            .collect();
        Ok(Xmp {
            toolkit,
            descriptions,
        })
    }

    /// Removes every property of a schema (by namespace URI).
    pub fn remove_schema(&mut self, namespace: &str) {
        self.remove_properties(namespace, "");
    }

    /// Removes the properties whose name starts with `prefix` in a schema.
    pub fn remove_properties(&mut self, namespace: &str, prefix: &str) {
        for description in &mut self.descriptions {
            description
                .remove_properties_where(&|ns, name| ns == namespace && name.starts_with(prefix));
        }
    }

    /// Whether any property of a schema whose name starts with `prefix` is in
    /// the packet, at any depth (inside structs and arrays too).
    pub fn has_properties(&self, namespace: &str, prefix: &str) -> bool {
        self.descriptions
            .iter()
            .any(|d| d.any_property(&|ns, name| ns == namespace && name.starts_with(prefix)))
    }

    /// A simple property's value, if the packet has it.
    pub fn get_property(&self, namespace: &str, name: &str) -> Option<String> {
        for description in &self.descriptions {
            if let Some(a) = description
                .attrs
                .iter()
                .find(|a| a.is_property() && a.ns == namespace && a.local == name)
            {
                return Some(a.value.clone());
            }
            for child in &description.children {
                if let Node::Element(e) = child
                    && e.is_property_of(namespace, name)
                    && let Some(text) = e.simple_text()
                {
                    return Some(text);
                }
            }
        }
        None
    }

    /// Sets a simple property, in the form (attribute or element) it has, or
    /// as an attribute of the first description.
    pub fn set_property(&mut self, namespace: &str, name: &str, value: &str) {
        for description in &mut self.descriptions {
            if let Some(a) = description
                .attrs
                .iter_mut()
                .find(|a| a.is_property() && a.ns == namespace && a.local == name)
            {
                a.value = value.to_string();
                return;
            }
            for child in &mut description.children {
                if let Node::Element(e) = child
                    && e.is_property_of(namespace, name)
                {
                    e.children = vec![Node::Text(value.to_string())];
                    return;
                }
            }
        }
        let prefix = self.prefix_for(namespace);
        self.add_attribute(Attr {
            ns: namespace.to_string(),
            prefix,
            local: name.to_string(),
            value: value.to_string(),
        });
    }

    /// Adds every property of `other` (other's win on a clash).
    pub fn merge(&mut self, other: &Xmp) {
        if self.toolkit.is_none() {
            self.toolkit.clone_from(&other.toolkit);
        }
        for description in &other.descriptions {
            for a in description.attrs.iter().filter(|a| a.is_property()) {
                self.remove_properties_where_exact(&a.ns, &a.local);
                self.add_attribute(a.clone());
            }
            for child in &description.children {
                if let Node::Element(e) = child {
                    self.remove_properties_where_exact(&e.ns, &e.local);
                    self.first_description().children.push(child.clone());
                }
            }
        }
    }

    /// Whether the packet has no properties left.
    pub fn is_empty(&self) -> bool {
        !self.descriptions.iter().any(Element::has_properties)
    }

    /// A complete packet (REQ-META-008): without the padding the source had.
    pub fn serialise(&self) -> Vec<u8> {
        let mut out =
            String::from("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n");
        out.push_str("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"");
        if let Some(toolkit) = &self.toolkit {
            out.push_str(" x:xmptk=\"");
            escape_attribute(toolkit, &mut out);
            out.push('"');
        }
        out.push_str(">\n <rdf:RDF xmlns:rdf=\"");
        out.push_str(RDF);
        out.push_str("\">");
        let mut scope = vec![
            ("x".to_string(), META_NS.to_string()),
            ("rdf".to_string(), RDF.to_string()),
        ];
        for description in &self.descriptions {
            out.push_str("\n  ");
            write_element(description, &mut scope, 2, &mut out);
        }
        out.push_str("\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>");
        out.into_bytes()
    }

    /// Removes a top-level property, wherever its description has it: a clash
    /// in `merge` is between top-level properties only.
    fn remove_properties_where_exact(&mut self, namespace: &str, name: &str) {
        for description in &mut self.descriptions {
            description
                .attrs
                .retain(|a| !(a.is_property() && a.ns == namespace && a.local == name));
            description.children.retain(|c| match c {
                Node::Element(e) => !e.is_property_of(namespace, name),
                Node::Text(_) => true,
            });
        }
    }

    /// The first description, which is made when the packet has none.
    fn first_description(&mut self) -> &mut Element {
        if self.descriptions.is_empty() {
            self.descriptions.push(Element {
                ns: RDF.to_string(),
                prefix: "rdf".to_string(),
                local: "Description".to_string(),
                attrs: vec![Attr {
                    ns: RDF.to_string(),
                    prefix: "rdf".to_string(),
                    local: "about".to_string(),
                    value: String::new(),
                }],
                children: Vec::new(),
            });
        }
        &mut self.descriptions[0]
    }

    /// Adds an attribute to the first description, under a prefix that doesn't
    /// clash with the ones it already uses.
    fn add_attribute(&mut self, mut attr: Attr) {
        let description = self.first_description();
        let ns = attr.ns.clone();
        let clashes = |prefix: &str| {
            prefix.is_empty()
                || (description.prefix == prefix && description.ns != ns)
                || description
                    .attrs
                    .iter()
                    .any(|a| a.prefix == prefix && a.ns != ns)
        };
        let base = if attr.prefix.is_empty() {
            "ns".to_string()
        } else {
            attr.prefix.clone()
        };
        let mut n = 1;
        while clashes(&attr.prefix) {
            attr.prefix = format!("{base}{n}");
            n += 1;
        }
        description.attrs.push(attr);
    }

    /// The prefix the packet uses for a namespace, or the usual one.
    fn prefix_for(&self, namespace: &str) -> String {
        fn find(element: &Element, namespace: &str) -> Option<String> {
            if element.ns == namespace && !element.prefix.is_empty() {
                return Some(element.prefix.clone());
            }
            if let Some(a) = element
                .attrs
                .iter()
                .find(|a| a.ns == namespace && !a.prefix.is_empty())
            {
                return Some(a.prefix.clone());
            }
            element.children.iter().find_map(|c| match c {
                Node::Element(e) => find(e, namespace),
                Node::Text(_) => None,
            })
        }
        self.descriptions
            .iter()
            .find_map(|d| find(d, namespace))
            .or_else(|| {
                KNOWN_PREFIXES
                    .iter()
                    .find(|(ns, _)| *ns == namespace)
                    .map(|(_, p)| (*p).to_string())
            })
            .unwrap_or_default()
    }

    /// Every property as (namespace, name, value or canonical subtree), for
    /// comparing packets in tests.
    #[cfg(test)]
    fn properties(&self) -> std::collections::BTreeSet<(String, String, String)> {
        fn canonical(children: &[Node]) -> String {
            let mut out = String::new();
            for child in children {
                match child {
                    Node::Text(t) => out.push_str(t),
                    Node::Element(e) => {
                        let mut attrs: Vec<_> = e
                            .attrs
                            .iter()
                            .map(|a| format!(" {{{}}}{}=\"{}\"", a.ns, a.local, a.value))
                            .collect();
                        attrs.sort();
                        out.push_str(&format!(
                            "<{{{}}}{}{}>{}</>",
                            e.ns,
                            e.local,
                            attrs.concat(),
                            canonical(&e.children)
                        ));
                    }
                }
            }
            out
        }
        let mut set = std::collections::BTreeSet::new();
        for description in &self.descriptions {
            for a in description.attrs.iter().filter(|a| a.is_property()) {
                set.insert((a.ns.clone(), a.local.clone(), a.value.clone()));
            }
            for child in &description.children {
                if let Node::Element(e) = child {
                    set.insert((e.ns.clone(), e.local.clone(), canonical(&e.children)));
                }
            }
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Error;
    use std::collections::BTreeSet;

    /// The XMP packet of a sample. Gain map JPEGs are read with `jpegload`,
    /// because `uhdrload` drops the XMP (LV-9).
    fn sample_packet(file: &str) -> Vec<u8> {
        crate::init().expect("libvips starts");
        let path = crate::check::samples_dir().join(file);
        let path = path.to_str().expect("path is UTF-8");
        let image = if file.ends_with(".jpg") {
            rs_vips::VipsImage::jpegload(path)
        } else {
            rs_vips::VipsImage::new_from_file(path)
        }
        .expect("sample opens");
        crate::vips::blob(&image, "xmp-data").expect("sample has XMP")
    }

    fn sample(file: &str) -> Xmp {
        Xmp::parse(&sample_packet(file)).expect("sample's XMP parses")
    }

    /// S3 (AVIF), S5 (gain map JPEG made by Lightroom), S7 (PNG), S8 (Android
    /// gain map JPEG), S10 (Android JPEG with extended XMP).
    const S3: &str = "lr/sample.avif";
    const S5: &str = "lr/sample.jpg";
    const S7: &str = "fh.png";
    const S8: &str = "android.jpg";
    const S10: &str = "android2.jpg";

    fn reparsed(xmp: &Xmp) -> Xmp {
        Xmp::parse(&xmp.serialise()).expect("serialised packet parses")
    }

    fn has_schema(xmp: &Xmp, namespace: &str) -> bool {
        xmp.properties().iter().any(|(ns, _, _)| ns == namespace)
    }

    fn names(xmp: &Xmp, namespace: &str) -> BTreeSet<String> {
        xmp.properties()
            .into_iter()
            .filter(|(ns, _, _)| ns == namespace)
            .map(|(_, name, _)| name)
            .collect()
    }

    const DC: &str = "http://purl.org/dc/elements/1.1/";

    /// A handwritten packet: GPS as attributes and as elements, under a
    /// prefix that isn't `exif`, in two descriptions.
    const HAND: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:e="http://ns.adobe.com/exif/1.0/"
     xmlns:t="http://ns.adobe.com/tiff/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/"
     e:GPSLatitude="51,30.5N" e:DateTimeOriginal="2026-01-01T10:00:00" t:Orientation="6">
   <e:GPSLongitude>0,7.5W</e:GPSLongitude>
   <e:GPSAltitude>12/1</e:GPSAltitude>
   <e:Flash rdf:parseType="Resource"><e:Fired>True</e:Fired></e:Flash>
   <dc:creator><rdf:Seq><rdf:li>Ann</rdf:li><rdf:li>Bob</rdf:li></rdf:Seq></dc:creator>
   <dc:GPSNote>not a GPS property</dc:GPSNote>
  </rdf:Description>
  <rdf:Description rdf:about="" xmlns:exif="http://ns.adobe.com/exif/1.0/">
   <exif:GPSTimeStamp>2026-01-01T10:00:00Z</exif:GPSTimeStamp>
   <exif:ExposureTime>1/100</exif:ExposureTime>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>"#;

    fn hand() -> Xmp {
        Xmp::parse(HAND.as_bytes()).expect("handwritten packet parses")
    }

    // AC-META-003.2
    #[test]
    fn ac_meta_003_2_s10_with_gps_loses_them_and_keeps_its_other_properties() {
        let mut xmp = sample(S10);
        xmp.set_property(EXIF, "GPSLatitude", "51,30.5N");
        xmp.set_property(EXIF, "GPSLongitude", "0,7.5W");
        let mut xmp = reparsed(&xmp);
        assert_eq!(
            xmp.get_property(EXIF, "GPSLatitude").as_deref(),
            Some("51,30.5N")
        );
        assert_eq!(
            xmp.get_property(EXIF, "GPSLongitude").as_deref(),
            Some("0,7.5W")
        );

        xmp.remove_properties(EXIF, "GPS");
        let out = reparsed(&xmp);
        assert!(out.get_property(EXIF, "GPSLatitude").is_none());
        assert!(out.get_property(EXIF, "GPSLongitude").is_none());
        assert!(!has_schema(&out, EXIF), "{:?}", out.properties());
        assert!(!String::from_utf8_lossy(&out.serialise()).contains("GPS"));
        assert_eq!(
            out.get_property(XMP_NOTE, "HasExtendedXMP").as_deref(),
            Some("B3F948B083073864A9E83067EC97E4C6")
        );
    }

    /// GPS inside IPTC Extension locations: an element-form struct in a bag,
    /// and an attribute-form struct.
    const LOCATIONS: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
 <rdf:Description rdf:about="" xmlns:Iptc4xmpExt="http://iptc.org/std/Iptc4xmpExt/2008-02-29/" xmlns:exif="http://ns.adobe.com/exif/1.0/">
  <Iptc4xmpExt:LocationShown><rdf:Bag><rdf:li rdf:parseType="Resource">
   <Iptc4xmpExt:City>Lisbon</Iptc4xmpExt:City>
   <exif:GPSLatitude>38,42.0N</exif:GPSLatitude>
   <exif:GPSLongitude>9,8.0W</exif:GPSLongitude>
  </rdf:li></rdf:Bag></Iptc4xmpExt:LocationShown>
  <Iptc4xmpExt:LocationCreated><rdf:Description Iptc4xmpExt:City="Porto" exif:GPSLatitude="41,9.0N" exif:GPSAltitude="80/1"/></Iptc4xmpExt:LocationCreated>
 </rdf:Description>
</rdf:RDF></x:xmpmeta>"#;

    // AC-META-003.3
    #[test]
    fn ac_meta_003_3_gps_nested_in_structs_is_removed() {
        let mut xmp = Xmp::parse(LOCATIONS.as_bytes()).expect("parses");
        assert!(xmp.has_properties(EXIF, "GPS"), "nested GPS is found");
        assert!(!xmp.has_properties(EXIF, "Flash"));
        xmp.remove_properties(EXIF, "GPS");
        assert!(!xmp.has_properties(EXIF, "GPS"));
        let out = reparsed(&xmp);
        let text = String::from_utf8(out.serialise()).expect("UTF-8");
        assert!(!text.contains("GPS"), "{text}");
        assert!(!text.contains("38,42") && !text.contains("41,9"), "{text}");
        assert!(text.contains("Lisbon") && text.contains("Porto"), "{text}");
        assert!(out.has_properties("http://iptc.org/std/Iptc4xmpExt/2008-02-29/", "City"));
    }

    #[test]
    fn remove_properties_handles_attributes_elements_prefixes_and_descriptions() {
        let mut xmp = hand();
        xmp.remove_properties(EXIF, "GPS");
        let out = reparsed(&xmp);
        // Only the exif properties that don't start with GPS are left.
        let kept: BTreeSet<String> = ["DateTimeOriginal", "Flash", "ExposureTime"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(names(&out, EXIF), kept);
        // Other schemas are untouched, even a property named GPS...
        assert_eq!(
            out.get_property(DC, "GPSNote").as_deref(),
            Some("not a GPS property")
        );
        assert_eq!(out.get_property(TIFF, "Orientation").as_deref(), Some("6"));
        assert!(names(&out, DC).contains("creator"));
        // ...and so are nested structures of the kept properties.
        let flash = out
            .properties()
            .into_iter()
            .find(|(_, name, _)| name == "Flash")
            .expect("Flash is kept");
        assert!(
            flash.2.contains("Fired") && flash.2.contains("True"),
            "{flash:?}"
        );
    }

    #[test]
    fn remove_schema_removes_every_property_of_the_schema_whatever_the_prefix() {
        let mut xmp = hand();
        xmp.remove_schema(EXIF);
        let out = reparsed(&xmp);
        assert!(!has_schema(&out, EXIF));
        assert_eq!(out.get_property(TIFF, "Orientation").as_deref(), Some("6"));
        assert!(names(&out, DC).contains("creator"));
        assert!(String::from_utf8_lossy(&out.serialise()).contains("rdf:about"));
    }

    // AC-META-007.4: stale gain map and HDR descriptions are removed.
    #[test]
    fn ac_meta_007_4_s5_loses_the_gain_map_description_and_keeps_the_rest() {
        let mut xmp = sample(S5);
        assert_eq!(xmp.get_property(HDRGM, "Version").as_deref(), Some("1.0"));
        xmp.remove_schema(HDRGM);
        let out = reparsed(&xmp);
        assert!(!has_schema(&out, HDRGM));
        assert!(!out.is_empty());
        assert_eq!(
            out.get_property(XMP_MM, "DocumentID").as_deref(),
            Some("xmp.did:064b38ae-011a-4e4d-ad17-1b178b7b2066")
        );
        assert_eq!(
            out.get_property(XMP_MM, "OriginalDocumentID").as_deref(),
            Some("ABB611EE83AF87476E00E7AA49120E83")
        );
        assert_eq!(
            out.get_property(XMP, "MetadataDate").as_deref(),
            Some("2026-12-15T01:28:41Z")
        );
    }

    #[test]
    fn ac_meta_007_4_s8_loses_the_container_and_the_gain_map_description() {
        let xmp = sample(S8);
        assert!(has_schema(&xmp, GCONTAINER));
        assert_eq!(xmp.get_property(HDRGM, "Version").as_deref(), Some("1.0"));

        // The container goes with its items, the gain map description stays.
        let mut only_container = xmp.clone();
        only_container.remove_schema(GCONTAINER);
        let out = reparsed(&only_container);
        assert!(!has_schema(&out, GCONTAINER));
        assert!(!has_schema(&out, GCONTAINER_ITEM));
        assert!(!String::from_utf8_lossy(&out.serialise()).contains("Semantic"));
        assert_eq!(out.get_property(HDRGM, "Version").as_deref(), Some("1.0"));
        assert!(!out.is_empty());

        // Without both, nothing is left.
        let mut both = xmp.clone();
        both.remove_schema(HDRGM);
        both.remove_schema(GCONTAINER);
        assert!(both.is_empty(), "{:?}", both.properties());
        assert!(reparsed(&both).is_empty());
    }

    #[test]
    fn ac_meta_007_4_s3_loses_adobes_hdr_description_and_keeps_the_rest() {
        let mut xmp = sample(S3);
        assert_eq!(
            xmp.get_property(HDR, "ccv_max_luminance_nits").as_deref(),
            Some("703.765864")
        );
        xmp.remove_schema(HDR);
        let out = reparsed(&xmp);
        assert!(!has_schema(&out, HDR));
        assert_eq!(
            out.get_property(XMP_MM, "DocumentID").as_deref(),
            Some("xmp.did:27c943aa-634d-e146-a4f1-913af1e133ea")
        );
        assert!(!out.is_empty());
    }

    #[test]
    fn ac_meta_007_4_s10_loses_has_extended_xmp_and_is_then_empty() {
        let mut xmp = sample(S10);
        assert!(!xmp.is_empty());
        xmp.remove_properties(XMP_NOTE, "HasExtendedXMP");
        assert!(xmp.is_empty());
        assert!(reparsed(&xmp).is_empty());
    }

    // AC-META-005.2
    #[test]
    fn ac_meta_005_2_orientation_is_set_in_an_attribute() {
        let mut xmp = hand();
        assert_eq!(xmp.get_property(TIFF, "Orientation").as_deref(), Some("6"));
        xmp.set_property(TIFF, "Orientation", "1");
        let out = reparsed(&xmp);
        assert_eq!(out.get_property(TIFF, "Orientation").as_deref(), Some("1"));
        assert_eq!(names(&out, TIFF).len(), 1);
    }

    #[test]
    fn ac_meta_005_2_orientation_is_set_in_an_element() {
        let packet = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:tiff="http://ns.adobe.com/tiff/1.0/"><tiff:Orientation>8</tiff:Orientation></rdf:Description></rdf:RDF></x:xmpmeta>"#;
        let mut xmp = Xmp::parse(packet.as_bytes()).expect("parses");
        assert_eq!(xmp.get_property(TIFF, "Orientation").as_deref(), Some("8"));
        xmp.set_property(TIFF, "Orientation", "1");
        let out = reparsed(&xmp);
        assert_eq!(out.get_property(TIFF, "Orientation").as_deref(), Some("1"));
        assert_eq!(names(&out, TIFF).len(), 1);
    }

    #[test]
    fn set_property_adds_a_missing_property_with_its_namespace() {
        let mut xmp = sample(S7);
        assert!(xmp.get_property(TIFF, "Orientation").is_none());
        let before = xmp.properties();
        xmp.set_property(TIFF, "Orientation", "1");
        let out = reparsed(&xmp);
        assert_eq!(out.get_property(TIFF, "Orientation").as_deref(), Some("1"));
        // Everything else is still there.
        let mut expected = before;
        expected.insert((TIFF.into(), "Orientation".into(), "1".into()));
        assert_eq!(out.properties(), expected);
    }

    #[test]
    fn set_property_escapes_its_value() {
        let mut xmp = sample(S10);
        let value = "a < b & \"c\" > d\nnext";
        xmp.set_property(XMP, "Label", value);
        assert_eq!(
            reparsed(&xmp).get_property(XMP, "Label").as_deref(),
            Some(value)
        );
    }

    #[test]
    fn get_property_reads_attributes_and_elements() {
        let xmp = sample(S7);
        assert_eq!(
            xmp.get_property(XMP, "CreatorTool").as_deref(),
            Some("HDRFrame")
        );
        assert_eq!(
            xmp.get_property(XMP, "CreateDate").as_deref(),
            Some("2026-05-15T11:45:26.647Z")
        );
        assert_eq!(
            xmp.get_property(EXIF, "DateTimeOriginal").as_deref(),
            Some("2026:05:15 11:45:26.647")
        );
        assert!(xmp.get_property(EXIF, "GPSLatitude").is_none());
        // The name is looked up in the schema, not in any schema.
        assert!(xmp.get_property(TIFF, "CreatorTool").is_none());
    }

    // AC-META-008.x: the kept XMP and libultrahdr's `hdrgm` XMP become one packet.
    #[test]
    fn merge_adds_the_properties_of_the_other_packet_and_keeps_its_own() {
        let mut kept = sample(S7);
        let other = sample(S8);
        kept.merge(&other);
        let out = reparsed(&kept);
        assert_eq!(
            out.get_property(XMP, "CreatorTool").as_deref(),
            Some("HDRFrame")
        );
        assert_eq!(out.get_property(HDRGM, "Version").as_deref(), Some("1.0"));
        // The container's subtree comes across whole.
        let expected: BTreeSet<_> = sample(S7)
            .properties()
            .union(&other.properties())
            .cloned()
            .collect();
        assert_eq!(out.properties(), expected);
        // One packet: a single xpacket and a single xmpmeta.
        let text = String::from_utf8(kept.serialise()).expect("UTF-8");
        assert_eq!(text.matches("<x:xmpmeta").count(), 1);
        assert_eq!(text.matches("<?xpacket begin").count(), 1);
    }

    #[test]
    fn merge_lets_the_other_packet_win_a_clash() {
        let mut kept = sample(S5);
        kept.set_property(HDRGM, "Version", "0.9");
        let mut other = sample(S10);
        other.set_property(HDRGM, "Version", "1.0");
        kept.merge(&other);
        let out = reparsed(&kept);
        assert_eq!(out.get_property(HDRGM, "Version").as_deref(), Some("1.0"));
        let versions = out
            .properties()
            .iter()
            .filter(|(ns, n, _)| ns == HDRGM && n == "Version")
            .count();
        assert_eq!(versions, 1);
        assert!(out.get_property(XMP_NOTE, "HasExtendedXMP").is_some());
        assert!(out.get_property(XMP_MM, "DocumentID").is_some());
    }

    #[test]
    fn merge_into_an_emptied_packet_gives_the_other_packet() {
        let mut kept = sample(S10);
        kept.remove_schema(XMP_NOTE);
        assert!(kept.is_empty());
        let other = sample(S8);
        kept.merge(&other);
        assert!(!kept.is_empty());
        assert_eq!(reparsed(&kept).properties(), other.properties());
    }

    #[test]
    fn unknown_content_round_trips_in_every_sample() {
        for file in [S3, S5, S7, S8, S10] {
            let xmp = sample(file);
            let before = xmp.properties();
            assert!(!before.is_empty(), "{file} has properties");
            assert_eq!(reparsed(&xmp).properties(), before, "{file}");
        }
        let xmp = hand();
        assert_eq!(reparsed(&xmp).properties(), xmp.properties());
    }

    #[test]
    fn serialise_writes_a_complete_packet() {
        let text = String::from_utf8(sample(S5).serialise()).expect("UTF-8");
        assert!(text.starts_with("<?xpacket begin="), "{text}");
        assert!(text.contains("W5M0MpCehiHzreSzNTczkc9d"));
        assert!(text.trim_end().ends_with("<?xpacket end=\"w\"?>"), "{text}");
        assert!(text.contains("<x:xmpmeta"));
        assert!(text.contains("<rdf:RDF"));
        assert!(text.contains("xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\""));
    }

    #[test]
    fn is_empty_is_false_with_properties_and_true_without() {
        assert!(!sample(S5).is_empty());
        let none = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""/></rdf:RDF></x:xmpmeta>"#;
        assert!(Xmp::parse(none.as_bytes()).expect("parses").is_empty());
    }

    #[test]
    fn an_unparsable_packet_is_damaged() {
        for bad in ["not xml at all", "<x:xmpmeta><rdf:RDF>", "", "<a></b>"] {
            match Xmp::parse(bad.as_bytes()) {
                Err(Error::Damaged(reason)) => assert!(!reason.is_empty()),
                other => panic!("{bad:?} gave {other:?}"),
            }
        }
    }
}
