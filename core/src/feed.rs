//! RSS / Atom / JSON Feed parsing and readable article extraction.
//!
//! Network fetching lives in each client (directly from the device, never through
//! a server). This module owns validation, decoding, sanitization and conversion
//! into a small platform-neutral article AST rendered natively by desktop/mobile.

use anyhow::{Result, anyhow, bail};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use encoding_rs::{Encoding, UTF_8};
use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use url::Url;

pub const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_ARTICLE_BYTES: usize = 3 * 1024 * 1024;
const MAX_LABEL: usize = 300;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub site_url: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub items: Vec<FeedItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub published: Option<i64>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub content: Vec<ArticleBlock>,
    #[serde(default)]
    pub full_content: bool,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    pub title: String,
    #[serde(default)]
    pub byline: Option<String>,
    #[serde(default)]
    pub site_name: Option<String>,
    #[serde(default)]
    pub published: Option<i64>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub hero_image: Option<String>,
    #[serde(default)]
    pub excerpt: String,
    #[serde(default)]
    pub blocks: Vec<ArticleBlock>,
    #[serde(default)]
    pub from_feed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub text: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub code: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ArticleBlock {
    Paragraph {
        spans: Vec<Span>,
    },
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Quote {
        spans: Vec<Span>,
    },
    List {
        ordered: bool,
        items: Vec<Vec<Span>>,
    },
    Code {
        text: String,
    },
    Image {
        url: String,
        #[serde(default)]
        alt: String,
        #[serde(default)]
        caption: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
    },
    Divider,
}

/// Validate a URL that the client may fetch. Only public http(s) hosts are
/// allowed; localhost, LAN, link-local and metadata addresses are rejected.
pub fn validate_public_url(input: &str) -> Option<Url> {
    let raw = input.trim();
    if raw.is_empty() || raw.len() > 8192 || raw.contains(char::is_whitespace) {
        return None;
    }
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if url.port().is_some_and(|port| port == 0) {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.').to_lowercase();
    if host.is_empty() || is_blocked_host(&host) {
        return None;
    }
    url.set_fragment(None);
    Some(url)
}

/// Canonical form for a feed URL stored in note markup.
pub fn normalize_feed_url(input: &str) -> Option<String> {
    validate_public_url(input).map(|mut url| {
        if url.path().is_empty() {
            url.set_path("/");
        }
        url.to_string()
    })
}

pub fn is_blocked_host(host: &str) -> bool {
    let host = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_lowercase();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".lan")
        || host.ends_with(".home")
        || host == "metadata.google.internal"
    {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return !is_public_ip(ip);
    }
    false
}

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            let a = octets[0];
            let b = octets[1];
            !(a == 0
                || a == 10
                || a == 127
                || (a == 100 && (64..=127).contains(&b))
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 0 && octets[2] == 0)
                || (a == 192 && b == 0 && octets[2] == 2)
                || (a == 192 && b == 168)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && octets[2] == 100)
                || (a == 203 && b == 0 && octets[2] == 113)
                || a >= 224)
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let first = ip.segments()[0];
            let second = ip.segments()[1];
            !(ip.is_unspecified()
                || ip.is_loopback()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first & 0xff00) == 0xff00
                || (first == 0x2001 && second == 0x0db8))
        }
    }
}

/// Validate a resolved URL against the allow-list and resolve relative links.
pub fn resolve_url(base: &str, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4096 {
        return None;
    }
    let joined = Url::parse(base).ok()?.join(raw).ok()?;
    let validated = validate_public_url(joined.as_str())?;
    Some(validated.to_string())
}

// ---------------------------------------------------------------------------
// Character decoding

fn charset_from_content_type(content_type: Option<&str>) -> Option<&str> {
    let ct = content_type?;
    for part in ct.split(';').skip(1) {
        let part = part.trim();
        if let Some((key, value)) = part.split_once('=')
            && key.trim().eq_ignore_ascii_case("charset")
        {
            return Some(value.trim().trim_matches(['"', '\'']));
        }
    }
    None
}

fn sniff_charset(text: &str) -> Option<String> {
    let head = &text[..text.len().min(4096)];
    let lower = head.to_ascii_lowercase();
    for needle in [
        "charset=\"",
        "charset='",
        "charset=",
        "encoding=\"",
        "encoding='",
    ] {
        if let Some(index) = lower.find(needle) {
            let value = &head[index + needle.len()..];
            let value = if needle.ends_with(['"', '\'']) {
                value.split(needle.chars().last()?).next().unwrap_or("")
            } else {
                value
                    .split(|ch: char| ch.is_whitespace() || matches!(ch, ';' | '>' | '"' | '\''))
                    .next()
                    .unwrap_or("")
            };
            let value = value.trim();
            if !value.is_empty() && value.len() <= 40 {
                return Some(value.to_owned());
            }
        }
    }
    None
}

fn decode_text(bytes: &[u8], content_type: Option<&str>) -> String {
    let bytes = &bytes[..bytes.len().min(MAX_ARTICLE_BYTES + 1024)];
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        return encoding
            .decode_without_bom_handling(&bytes[bom_len..])
            .0
            .into_owned();
    }
    let prefix = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).into_owned();
    let charset = charset_from_content_type(content_type)
        .map(str::to_owned)
        .or_else(|| sniff_charset(&prefix));
    let encoding = charset
        .as_deref()
        .and_then(|label| Encoding::for_label(label.as_bytes()))
        .unwrap_or(UTF_8);
    encoding.decode(bytes).0.into_owned()
}

// ---------------------------------------------------------------------------
// Dates

pub fn parse_date(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(date) = DateTime::parse_from_rfc2822(raw) {
        return Some(date.timestamp_millis());
    }
    if let Some((_, rest)) = raw.split_once(',') {
        for format in ["%d %b %Y %H:%M:%S %z", "%d %b %Y %H:%M %z"] {
            if let Ok(date) = DateTime::parse_from_str(rest.trim(), format) {
                return Some(date.timestamp_millis());
            }
        }
    }
    if let Ok(date) = DateTime::parse_from_rfc3339(raw) {
        return Some(date.timestamp_millis());
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%z",
        "%a, %d %b %Y %H:%M:%S %Z",
        "%d %b %Y %H:%M:%S %Z",
    ] {
        if let Ok(date) = DateTime::parse_from_str(raw, format) {
            return Some(date.timestamp_millis());
        }
    }
    for format in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(date) = NaiveDateTime::parse_from_str(raw, format) {
            return Some(date.and_utc().timestamp_millis());
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis());
    }
    None
}

// ---------------------------------------------------------------------------
// XML / JSON Feed parsing

pub fn parse_feed(bytes: &[u8], url: &str, content_type: Option<&str>) -> Result<Feed> {
    let base = validate_public_url(url)
        .ok_or_else(|| anyhow!("Invalid feed address"))?
        .to_string();
    if bytes.len() > MAX_FEED_BYTES {
        bail!("Feed is too large");
    }
    let text = decode_text(bytes, content_type);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.is_empty() {
        bail!("Empty feed");
    }
    let is_json = content_type.is_some_and(|ct| ct.to_ascii_lowercase().contains("json"))
        || trimmed.starts_with('{');
    let mut feed = if is_json {
        parse_json_feed(trimmed, &base)?
    } else {
        parse_xml_feed(trimmed, &base)?
    };
    if feed.title.trim().is_empty() {
        feed.title = Url::parse(&base)
            .ok()
            .and_then(|url| {
                url.host_str()
                    .map(|host| host.trim_start_matches("www.").to_owned())
            })
            .unwrap_or_else(|| "RSS".into());
    }
    if feed.items.is_empty() {
        bail!("Feed has no items");
    }
    for item in &mut feed.items {
        item.source = feed.title.clone();
    }
    Ok(feed)
}

fn parse_xml_feed(text: &str, feed_url: &str) -> Result<Feed> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: 200_000,
        entity_resolver: None,
    };
    let document = roxmltree::Document::parse_with_options(text, options)
        .map_err(|error| anyhow!("Invalid XML: {error}"))?;
    let root = document.root_element();
    let root_name = local_name(root);
    match root_name.as_str() {
        "rss" => parse_rss(root, feed_url),
        "rdf" => parse_rdf(root, feed_url),
        "feed" => parse_atom(root, feed_url),
        _ => bail!("Unsupported feed format"),
    }
}

fn local_name(node: roxmltree::Node<'_, '_>) -> String {
    node.tag_name().name().to_ascii_lowercase()
}

fn child<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    names: &[&str],
) -> Option<roxmltree::Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && names.contains(&local_name(*child).as_str()))
}

fn children<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
    names: &[&str],
) -> Vec<roxmltree::Node<'a, 'input>> {
    node.children()
        .filter(|child| child.is_element() && names.contains(&local_name(*child).as_str()))
        .collect()
}

fn node_text(node: roxmltree::Node<'_, '_>) -> String {
    let mut out = String::new();
    for descendant in node.descendants() {
        if let Some(text) = descendant.text()
            && descendant.is_text()
        {
            out.push_str(text);
        }
    }
    out
}

fn child_text(node: roxmltree::Node<'_, '_>, names: &[&str]) -> String {
    child(node, names)
        .map(node_text)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn inner_xml(node: roxmltree::Node<'_, '_>) -> String {
    let mut out = String::new();
    for child in node.children() {
        write_xml_node(child, &mut out);
    }
    out
}

fn write_xml_node(node: roxmltree::Node<'_, '_>, out: &mut String) {
    if node.is_text() {
        if let Some(text) = node.text() {
            out.push_str(text);
        }
        return;
    }
    if !node.is_element() {
        return;
    }
    let name = node.tag_name().name();
    out.push('<');
    out.push_str(name);
    for attribute in node.attributes() {
        out.push(' ');
        out.push_str(attribute.name());
        out.push_str("=\"");
        out.push_str(
            &attribute
                .value()
                .replace('&', "&amp;")
                .replace('"', "&quot;"),
        );
        out.push('"');
    }
    out.push('>');
    for child in node.children() {
        write_xml_node(child, out);
    }
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

fn parse_rss(root: roxmltree::Node<'_, '_>, feed_url: &str) -> Result<Feed> {
    let channel = child(root, &["channel"]).ok_or_else(|| anyhow!("Missing channel"))?;
    let site = resolve_url(feed_url, &child_text(channel, &["link"]));
    let base = site.clone().unwrap_or_else(|| feed_url.to_owned());
    let mut feed = Feed {
        title: clean_text(&child_text(channel, &["title"]), MAX_LABEL),
        description: clean_text(&strip_html(&child_text(channel, &["description"])), 500),
        icon_url: extract_feed_icon(channel, &base),
        site_url: site,
        items: Vec::new(),
    };
    let item_nodes = children(channel, &["item"]);
    let item_nodes = if item_nodes.is_empty() {
        children(root, &["item"])
    } else {
        item_nodes
    };
    feed.items = item_nodes
        .into_iter()
        .take(60)
        .filter_map(|item| parse_rss_item(item, &base))
        .collect();
    if feed.items.is_empty() {
        bail!("Feed has no items");
    }
    Ok(feed)
}

fn parse_rdf(root: roxmltree::Node<'_, '_>, feed_url: &str) -> Result<Feed> {
    let channel = child(root, &["channel"]).ok_or_else(|| anyhow!("Missing channel"))?;
    let site = resolve_url(feed_url, &child_text(channel, &["link"]));
    let base = site.clone().unwrap_or_else(|| feed_url.to_owned());
    let feed = Feed {
        title: clean_text(&child_text(channel, &["title"]), MAX_LABEL),
        description: clean_text(&strip_html(&child_text(channel, &["description"])), 500),
        icon_url: extract_feed_icon(channel, &base),
        site_url: site,
        items: children(root, &["item"])
            .into_iter()
            .take(60)
            .filter_map(|item| parse_rss_item(item, &base))
            .collect(),
    };
    if feed.items.is_empty() {
        bail!("Feed has no items");
    }
    Ok(feed)
}

fn extract_feed_icon(node: roxmltree::Node<'_, '_>, base: &str) -> Option<String> {
    if let Some(icon) = child(node, &["image"])
        && let Some(url) = child(icon, &["url"])
        && let Some(resolved) = resolve_url(base, &node_text(url))
    {
        return Some(resolved);
    }
    for name in ["icon", "logo", "favicon"] {
        if let Some(icon) = child(node, &[name]) {
            let text = node_text(icon);
            if let Some(resolved) = resolve_url(base, &text) {
                return Some(resolved);
            }
        }
    }
    node.descendants()
        .find(|node| node.is_element() && local_name(*node) == "image")
        .and_then(|image| image.attribute("href").or_else(|| image.attribute("url")))
        .and_then(|icon| resolve_url(base, icon))
}

fn parse_rss_item(item: roxmltree::Node<'_, '_>, base: &str) -> Option<FeedItem> {
    let link = child_text(item, &["link"]);
    let link = resolve_url(base, &link).or_else(|| {
        child(item, &["guid"]).and_then(|guid| {
            if guid.attribute("isPermaLink") == Some("false") {
                None
            } else {
                resolve_url(base, &node_text(guid))
            }
        })
    });
    let title = clean_text(&strip_html(&child_text(item, &["title"])), MAX_LABEL);
    if title.is_empty() && link.is_none() {
        return None;
    }
    let item_base = link.as_deref().unwrap_or(base);
    let description_raw = child_text(item, &["description", "summary"]);
    let content_raw = child(item, &["encoded"]).map(node_text).unwrap_or_default();
    let content_raw = if content_raw.trim().is_empty() {
        child_text(item, &["content"])
    } else {
        content_raw
    };
    let explicit_content = !content_raw.trim().is_empty();
    let content_html = if !explicit_content {
        description_raw.clone()
    } else {
        content_raw.clone()
    };
    let content = convert_html(&content_html, item_base);
    let plain = strip_html(&content_html);
    let summary = clean_text(&strip_html(&description_raw), 400);
    let summary = if summary.is_empty() {
        clean_text(&plain, 400)
    } else {
        summary
    };
    let image_url = extract_item_image(item, item_base, &content_html)
        .or_else(|| first_image_in_blocks(&content));
    let date_raw = child_text(item, &["pubdate", "published", "updated", "date"]);
    let published = if date_raw.is_empty() {
        child(item, &["dc:date"])
            .map(node_text)
            .and_then(|raw| parse_date(&raw))
    } else {
        parse_date(&date_raw)
    };
    let author = author_from_node(item);
    let id = child_text(item, &["guid", "id"]);
    let id = if id.is_empty() {
        link.clone()
            .or_else(|| Some(title.clone()))
            .unwrap_or_default()
    } else {
        id
    };
    let full_content = is_full_content(&content, &plain, explicit_content);
    let mut content = content;
    if !full_content {
        // Keep a short fallback body derived from the feed when the page cannot be fetched.
        if content.is_empty() && !plain.is_empty() {
            content.push(ArticleBlock::Paragraph {
                spans: vec![Span {
                    text: clean_text(&plain, 20_000),
                    ..Default::default()
                }],
            });
        }
    }
    Some(FeedItem {
        id,
        title,
        url: link,
        published,
        author,
        summary,
        image_url,
        content,
        full_content,
        source: String::new(),
    })
}

fn author_from_node(node: roxmltree::Node<'_, '_>) -> Option<String> {
    for name in ["author", "creator"] {
        if let Some(author) = child(node, &[name]) {
            let name_text = child_text(author, &["name"]);
            let raw = if name_text.is_empty() {
                node_text(author)
            } else {
                name_text
            };
            let name = clean_text(&strip_html(&raw), 160);
            if name.is_empty() {
                continue;
            }
            if let Some(start) = name.find('(')
                && let Some(end) = name[start + 1..].find(')')
            {
                let inside = name[start + 1..start + 1 + end].trim();
                if !inside.is_empty() {
                    return Some(inside.to_owned());
                }
            }
            if !name.contains('@') {
                return Some(name);
            }
        }
    }
    None
}

fn extract_item_image(item: roxmltree::Node<'_, '_>, base: &str, html: &str) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    for node in item.descendants().filter(|node| node.is_element()) {
        let name = local_name(node);
        match name.as_str() {
            "enclosure" => {
                let kind = node.attribute("type").unwrap_or_default();
                let url = node.attribute("url")?;
                if kind.starts_with("image/")
                    || url.to_ascii_lowercase().ends_with(".jpg")
                    || url.to_ascii_lowercase().ends_with(".jpeg")
                    || url.to_ascii_lowercase().ends_with(".png")
                    || url.to_ascii_lowercase().ends_with(".webp")
                {
                    candidates.push(url.to_owned());
                }
            }
            "content" | "thumbnail" => {
                if let Some(url) = node.attribute("url") {
                    candidates.push(url.to_owned());
                }
            }
            "image" => {
                if let Some(url) = node.attribute("href").or_else(|| node.attribute("url")) {
                    candidates.push(url.to_owned());
                }
            }
            _ => {}
        }
    }
    for raw in candidates {
        if let Some(resolved) = resolve_url(base, &raw) {
            return Some(resolved);
        }
    }
    let dom = parse_html(html);
    find_first_image(&dom.document, base, html)
}

fn parse_atom(root: roxmltree::Node<'_, '_>, feed_url: &str) -> Result<Feed> {
    let site = atom_link(root, "alternate", true).and_then(|raw| resolve_url(feed_url, &raw));
    let base = site.clone().unwrap_or_else(|| feed_url.to_owned());
    let mut feed = Feed {
        title: clean_text(&child_text(root, &["title"]), MAX_LABEL),
        description: clean_text(
            &strip_html(&child_text(root, &["subtitle", "tagline"])),
            500,
        ),
        site_url: site,
        icon_url: extract_feed_icon(root, &base),
        items: Vec::new(),
    };
    feed.items = children(root, &["entry"])
        .into_iter()
        .take(60)
        .filter_map(|entry| parse_atom_entry(entry, &base))
        .collect();
    if feed.items.is_empty() {
        bail!("Feed has no items");
    }
    Ok(feed)
}

fn atom_link(node: roxmltree::Node<'_, '_>, rel: &str, prefer_html: bool) -> Option<String> {
    let mut fallback = None;
    for link in children(node, &["link"]) {
        let relation = link.attribute("rel").unwrap_or("alternate");
        if relation != rel {
            continue;
        }
        let href = link.attribute("href")?;
        let kind = link.attribute("type").unwrap_or_default();
        if prefer_html && (kind.is_empty() || kind.contains("html")) {
            return Some(href.to_owned());
        }
        if fallback.is_none() {
            fallback = Some(href.to_owned());
        }
    }
    fallback
}

fn parse_atom_entry(entry: roxmltree::Node<'_, '_>, base: &str) -> Option<FeedItem> {
    let link = atom_link(entry, "alternate", true).and_then(|raw| resolve_url(base, &raw));
    let title = clean_text(&strip_html(&child_text(entry, &["title"])), MAX_LABEL);
    if title.is_empty() && link.is_none() {
        return None;
    }
    let item_base = link.as_deref().unwrap_or(base);
    let content_node = child(entry, &["content"]);
    let content_raw = content_node
        .map(|node| {
            if node.children().any(|child| child.is_element()) {
                inner_xml(node)
            } else {
                node_text(node)
            }
        })
        .unwrap_or_default();
    let summary_raw = child_text(entry, &["summary"]);
    let explicit_content = !content_raw.trim().is_empty();
    let content_html = if !explicit_content {
        summary_raw.clone()
    } else {
        content_raw.clone()
    };
    let content = convert_html(&content_html, item_base);
    let plain = strip_html(&content_html);
    let summary = clean_text(&strip_html(&summary_raw), 400);
    let summary = if summary.is_empty() {
        clean_text(&plain, 400)
    } else {
        summary
    };
    let image_url = extract_item_image(entry, item_base, &content_html)
        .or_else(|| first_image_in_blocks(&content));
    let date_raw = child_text(entry, &["published", "updated"]);
    let published = parse_date(&date_raw);
    let author = entry
        .children()
        .find(|child| child.is_element() && local_name(*child) == "author")
        .map(|author| {
            let name = child_text(author, &["name"]);
            let raw = if name.is_empty() {
                node_text(author)
            } else {
                name
            };
            clean_text(&strip_html(&raw), 160)
        })
        .filter(|name| !name.is_empty());
    let id = child_text(entry, &["id"]);
    let id = if id.is_empty() {
        link.clone()
            .or_else(|| Some(title.clone()))
            .unwrap_or_default()
    } else {
        id
    };
    let full_content = is_full_content(&content, &plain, explicit_content);
    Some(FeedItem {
        id,
        title,
        url: link,
        published,
        author,
        summary,
        image_url,
        content,
        full_content,
        source: String::new(),
    })
}

fn parse_json_feed(text: &str, feed_url: &str) -> Result<Feed> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| anyhow!("Invalid JSON feed: {error}"))?;
    let version = value["version"].as_str().unwrap_or_default();
    if value
        .get("items")
        .and_then(|items| items.as_array())
        .is_none()
        || (!version.contains("jsonfeed") && value["items"].as_array().is_none())
    {
        bail!("Not a JSON feed");
    }
    let site = value["home_page_url"]
        .as_str()
        .and_then(|raw| resolve_url(feed_url, raw));
    let base = site.clone().unwrap_or_else(|| feed_url.to_owned());
    let mut feed = Feed {
        title: clean_text(value["title"].as_str().unwrap_or_default(), MAX_LABEL),
        description: clean_text(value["description"].as_str().unwrap_or_default(), 500),
        site_url: site,
        icon_url: value["icon"]
            .as_str()
            .or_else(|| value["favicon"].as_str())
            .and_then(|raw| resolve_url(&base, raw)),
        items: Vec::new(),
    };
    for item in value["items"].as_array().into_iter().flatten().take(60) {
        let link = item["url"]
            .as_str()
            .or_else(|| item["external_url"].as_str())
            .and_then(|raw| resolve_url(&base, raw));
        let title = clean_text(item["title"].as_str().unwrap_or_default(), MAX_LABEL);
        if title.is_empty() && link.is_none() {
            continue;
        }
        let item_base = link.as_deref().unwrap_or(base.as_str());
        let content_html = item["content_html"].as_str().unwrap_or_default();
        let content_text = item["content_text"].as_str().unwrap_or_default();
        let summary_raw = item["summary"].as_str().unwrap_or(content_text);
        let content = if !content_html.trim().is_empty() {
            convert_html(content_html, item_base)
        } else if !content_text.trim().is_empty() {
            text_to_blocks(content_text)
        } else {
            convert_html(summary_raw, item_base)
        };
        let plain = if !content_html.trim().is_empty() {
            strip_html(content_html)
        } else {
            content_text.to_owned()
        };
        let summary = clean_text(summary_raw, 400);
        let summary = if summary.is_empty() {
            clean_text(&plain, 400)
        } else {
            summary
        };
        let image_url = item["image"]
            .as_str()
            .or_else(|| item["banner_image"].as_str())
            .and_then(|raw| resolve_url(item_base, raw))
            .or_else(|| {
                item["attachments"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|attachment| {
                        let mime = attachment["mime_type"].as_str().unwrap_or_default();
                        if mime.starts_with("image/") {
                            attachment["url"]
                                .as_str()
                                .and_then(|raw| resolve_url(item_base, raw))
                        } else {
                            None
                        }
                    })
            })
            .or_else(|| first_image_in_blocks(&content));
        let published = item["date_published"]
            .as_str()
            .or_else(|| item["date_modified"].as_str())
            .and_then(parse_date);
        let author = item["authors"]
            .as_array()
            .and_then(|authors| authors.first())
            .and_then(|author| author["name"].as_str())
            .or_else(|| item["author"]["name"].as_str())
            .map(|name| clean_text(name, 160))
            .filter(|name| !name.is_empty());
        let id = item["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| link.clone())
            .or_else(|| Some(title.clone()))
            .unwrap_or_default();
        let explicit_content = !content_html.trim().is_empty() || !content_text.trim().is_empty();
        let full_content = is_full_content(&content, &plain, explicit_content);
        feed.items.push(FeedItem {
            id,
            title,
            url: link,
            published,
            author,
            summary,
            image_url,
            content,
            full_content,
            source: String::new(),
        });
    }
    if feed.items.is_empty() {
        bail!("Feed has no items");
    }
    Ok(feed)
}

// ---------------------------------------------------------------------------
// HTML → article AST

struct Converter {
    base: String,
    blocks: Vec<ArticleBlock>,
    inline: Vec<Span>,
    total_chars: usize,
    image_count: usize,
    quote_depth: usize,
    link_depth: usize,
    bold_depth: usize,
    italic_depth: usize,
    code_depth: usize,
    current_href: Option<String>,
    skip_depth: usize,
}

impl Converter {
    fn new(base: &str) -> Self {
        Self {
            base: base.to_owned(),
            blocks: Vec::new(),
            inline: Vec::new(),
            total_chars: 0,
            image_count: 0,
            quote_depth: 0,
            link_depth: 0,
            bold_depth: 0,
            italic_depth: 0,
            code_depth: 0,
            current_href: None,
            skip_depth: 0,
        }
    }

    fn flush_inline(&mut self) {
        let spans = normalize_spans(std::mem::take(&mut self.inline));
        if spans.is_empty() {
            return;
        }
        if self.quote_depth > 0 {
            if let Some(ArticleBlock::Quote { spans: quote }) = self.blocks.last_mut()
                && !quote.is_empty()
            {
                quote.push(Span {
                    text: "\n\n".into(),
                    ..Default::default()
                });
                quote.extend(spans);
                return;
            }
            self.blocks.push(ArticleBlock::Quote { spans });
        } else {
            self.blocks.push(ArticleBlock::Paragraph { spans });
        }
    }

    fn push_block(&mut self, block: ArticleBlock) {
        self.flush_inline();
        if self.blocks.len() >= 200 {
            return;
        }
        self.blocks.push(block);
    }

    fn walk(&mut self, node: &Handle) {
        if self.blocks.len() >= 200 || self.total_chars > 120_000 {
            return;
        }
        match &node.data {
            NodeData::Text { contents } => {
                if self.skip_depth > 0 {
                    return;
                }
                let text = contents.borrow().to_string();
                let text = collapse_inline_whitespace(&text);
                if text.is_empty() {
                    return;
                }
                let chars = text.chars().count();
                if self.total_chars + chars > 120_000 {
                    return;
                }
                self.total_chars += chars;
                self.push_span(Span {
                    text,
                    ..Default::default()
                });
            }
            NodeData::Element { name, attrs, .. } => {
                let tag = name.local.as_ref().to_ascii_lowercase();
                let attributes: Vec<(String, String)> = attrs
                    .borrow()
                    .iter()
                    .map(|attr| {
                        (
                            attr.name.local.as_ref().to_ascii_lowercase(),
                            attr.value.to_string(),
                        )
                    })
                    .collect();
                let attr = |key: &str| {
                    attributes
                        .iter()
                        .find(|(name, _)| name == key)
                        .map(|(_, value)| value.as_str())
                };
                if matches!(
                    tag.as_str(),
                    "script"
                        | "style"
                        | "noscript"
                        | "template"
                        | "svg"
                        | "canvas"
                        | "iframe"
                        | "form"
                        | "input"
                        | "button"
                        | "select"
                        | "textarea"
                        | "object"
                        | "embed"
                        | "audio"
                        | "video"
                        | "nav"
                        | "aside"
                        | "footer"
                ) {
                    return;
                }
                if attr("hidden").is_some()
                    || attr("aria-hidden") == Some("true")
                    || attr("style").is_some_and(|style| {
                        style
                            .replace(' ', "")
                            .to_ascii_lowercase()
                            .contains("display:none")
                    })
                    || attr("style").is_some_and(|style| {
                        style
                            .replace(' ', "")
                            .to_ascii_lowercase()
                            .contains("visibility:hidden")
                    })
                {
                    return;
                }
                if is_boilerplate_container(
                    &tag,
                    attr("class").unwrap_or_default(),
                    attr("id").unwrap_or_default(),
                ) {
                    return;
                }
                match tag.as_str() {
                    "br" => {
                        if let Some(last) = self.inline.last_mut() {
                            last.text.push(' ');
                        }
                    }
                    "img" => {
                        self.push_image_from_attrs(&attributes, "", None);
                    }
                    "picture" => {
                        let mut chosen = None;
                        let mut fallback = None;
                        for child in node.children.borrow().iter() {
                            if let NodeData::Element { name, attrs, .. } = &child.data {
                                let child_tag = name.local.as_ref().to_ascii_lowercase();
                                let attrs: Vec<(String, String)> = attrs
                                    .borrow()
                                    .iter()
                                    .map(|attr| {
                                        (
                                            attr.name.local.as_ref().to_ascii_lowercase(),
                                            attr.value.to_string(),
                                        )
                                    })
                                    .collect();
                                if child_tag == "source" {
                                    if let Some(srcset) = attrs
                                        .iter()
                                        .find(|(name, _)| name == "srcset")
                                        .map(|(_, value)| value.as_str())
                                    {
                                        chosen = best_srcset(srcset);
                                    }
                                } else if child_tag == "img" {
                                    fallback = Some(attrs.clone());
                                }
                            }
                        }
                        if let Some(attrs) = fallback {
                            self.push_image_from_attrs(&attrs, "", chosen.as_deref());
                        }
                    }
                    "figure" => {
                        self.flush_inline();
                        let mut caption = String::new();
                        let mut nodes = Vec::new();
                        collect_nodes(node, &mut nodes);
                        for descendant in nodes {
                            if let NodeData::Element { name, .. } = &descendant.data
                                && name.local.as_ref().eq_ignore_ascii_case("figcaption")
                            {
                                caption = clean_text(&collect_text(&descendant), 400);
                                break;
                            }
                        }
                        let mut found_image = false;
                        for child in node.children.borrow().iter() {
                            self.collect_images(child, &caption, &mut found_image);
                        }
                        let _ = found_image;
                    }
                    "a" => {
                        let href = attr("href").and_then(|raw| resolve_url(&self.base, raw));
                        let previous_href = self.current_href.clone();
                        let previous_depth = self.link_depth;
                        let usable = href.is_some();
                        if usable {
                            self.link_depth += 1;
                            self.current_href = href;
                        }
                        self.walk_children(node);
                        self.link_depth = previous_depth;
                        self.current_href = previous_href;
                    }
                    "strong" | "b" => {
                        let prev = self.bold_depth;
                        self.bold_depth += 1;
                        self.walk_children(node);
                        self.bold_depth = prev;
                    }
                    "em" | "i" => {
                        let prev = self.italic_depth;
                        self.italic_depth += 1;
                        self.walk_children(node);
                        self.italic_depth = prev;
                    }
                    "code" | "kbd" | "samp" => {
                        let prev = self.code_depth;
                        self.code_depth += 1;
                        self.walk_children(node);
                        self.code_depth = prev;
                    }
                    "pre" => {
                        let text = collect_text_pre(node);
                        let text = text.trim_matches('\n').to_owned();
                        if !text.trim().is_empty() && text.chars().count() <= 20_000 {
                            self.push_block(ArticleBlock::Code { text });
                        }
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        self.flush_inline();
                        let start = self.blocks.len();
                        self.quote_depth = 0;
                        self.walk_children(node);
                        let spans = normalize_spans(std::mem::take(&mut self.inline));
                        if !spans.is_empty() {
                            let level = match tag.as_str() {
                                "h1" => 1,
                                "h2" => 2,
                                "h3" => 3,
                                _ => 4,
                            };
                            self.blocks
                                .insert(start, ArticleBlock::Heading { level, spans });
                        }
                    }
                    "blockquote" | "q" if tag == "blockquote" => {
                        self.flush_inline();
                        let previous = self.quote_depth;
                        self.quote_depth += 1;
                        self.walk_children(node);
                        self.flush_inline();
                        self.quote_depth = previous;
                    }
                    "ul" | "ol" => {
                        self.flush_inline();
                        let ordered = tag == "ol";
                        let mut items = Vec::new();
                        for child in node.children.borrow().iter() {
                            if let NodeData::Element { name, .. } = &child.data
                                && name.local.as_ref().eq_ignore_ascii_case("li")
                            {
                                let mut spans = Vec::new();
                                collect_inline(child, &self.base, &mut spans);
                                let spans = normalize_spans(spans);
                                if !spans.is_empty() {
                                    items.push(spans);
                                }
                            }
                        }
                        if !items.is_empty() {
                            self.blocks.push(ArticleBlock::List { ordered, items });
                        }
                    }
                    "hr" => self.push_block(ArticleBlock::Divider),
                    "p" | "div" | "section" | "article" | "main" | "header" | "center" | "dl"
                    | "dt" | "dd" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th"
                    | "body" | "html" | "figcaption" => {
                        let has_block_child = node.children.borrow().iter().any(|child| {
                            if let NodeData::Element { name, .. } = &child.data {
                                is_block_tag(name.local.as_ref())
                            } else {
                                false
                            }
                        });
                        if has_block_child || tag == "p" {
                            self.flush_inline();
                            self.walk_children(node);
                            self.flush_inline();
                        } else {
                            self.walk_children(node);
                            if matches!(tag.as_str(), "div" | "section" | "article" | "tr") {
                                self.flush_inline();
                            }
                        }
                    }
                    _ => self.walk_children(node),
                }
            }
            NodeData::Document => self.walk_children(node),
            _ => {}
        }
    }

    fn collect_images(&mut self, node: &Handle, caption: &str, found: &mut bool) {
        let NodeData::Element { name, attrs, .. } = &node.data else {
            return;
        };
        let tag = name.local.as_ref().to_ascii_lowercase();
        if tag == "img" {
            let attrs: Vec<(String, String)> = attrs
                .borrow()
                .iter()
                .map(|attr| {
                    (
                        attr.name.local.as_ref().to_ascii_lowercase(),
                        attr.value.to_string(),
                    )
                })
                .collect();
            if self.push_image_from_attrs(&attrs, caption, None) {
                *found = true;
            }
            return;
        }
        if matches!(tag.as_str(), "script" | "style" | "noscript" | "svg") {
            return;
        }
        for child in node.children.borrow().iter() {
            self.collect_images(child, caption, found);
        }
    }

    fn push_image_from_attrs(
        &mut self,
        attrs: &[(String, String)],
        caption: &str,
        preferred: Option<&str>,
    ) -> bool {
        let attr = |key: &str| {
            attrs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
        };
        if attr("width")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|w| w <= 2)
            || attr("height")
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|h| h <= 2)
        {
            return false;
        }
        let candidate = preferred
            .map(str::to_owned)
            .or_else(|| attr("src").map(str::to_owned))
            .or_else(|| attr("data-src").map(str::to_owned))
            .or_else(|| attr("data-lazy-src").map(str::to_owned))
            .or_else(|| attr("data-original").map(str::to_owned))
            .or_else(|| attr("srcset").and_then(best_srcset));
        let Some(raw) = candidate else { return false };
        let raw = raw.trim();
        if raw.starts_with("data:") || raw.to_ascii_lowercase().ends_with(".svg") {
            return false;
        }
        let Some(url) = resolve_url(&self.base, raw) else {
            return false;
        };
        if self.blocks.last().is_some_and(
            |block| matches!(block, ArticleBlock::Image { url: existing, .. } if existing == &url),
        ) {
            return false;
        }
        if self.image_count >= 40 || self.blocks.len() >= 200 {
            return false;
        }
        self.image_count += 1;
        self.flush_inline();
        let alt = clean_text(attr("alt").unwrap_or_default(), 300);
        let width = attr("width")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|w| *w > 2 && *w <= 10_000);
        let height = attr("height")
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|h| *h > 2 && *h <= 10_000);
        self.blocks.push(ArticleBlock::Image {
            url,
            alt,
            caption: caption.to_owned(),
            width,
            height,
        });
        true
    }

    fn push_span(&mut self, mut span: Span) {
        if span.text.is_empty() {
            return;
        }
        span.bold = span.bold || self.bold_depth > 0;
        span.italic = span.italic || self.italic_depth > 0;
        span.code = span.code || self.code_depth > 0;
        if span.href.is_none() && self.link_depth > 0 {
            span.href = self.current_href.clone();
        }
        if !span.code && span.text.trim().is_empty() && self.inline.is_empty() {
            return;
        }
        self.inline.push(span);
    }

    fn walk_children(&mut self, node: &Handle) {
        for child in node.children.borrow().iter() {
            self.walk(child);
        }
    }
}

fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "p" | "div"
            | "section"
            | "article"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "blockquote"
            | "pre"
            | "figure"
            | "img"
            | "picture"
            | "hr"
            | "table"
    )
}

fn is_boilerplate_container(tag: &str, class: &str, id: &str) -> bool {
    if class.split_ascii_whitespace().any(|name| {
        matches!(
            name,
            "hatnote" | "disambig" | "infobox" | "navbox" | "mw-editsection"
        )
    }) {
        return true;
    }
    let marker = format!("{} {}", class, id).to_ascii_lowercase();
    let boilerplate = [
        "share",
        "social",
        "newsletter",
        "subscribe",
        "related",
        "comments",
        "comment-list",
        "breadcrumb",
        "cookie",
        "advert",
        "sponsored",
        "sidebar",
        "popup",
        "paywall",
    ];
    if tag == "body" || tag == "html" || tag == "article" || tag == "main" {
        return false;
    }
    boilerplate.iter().any(|needle| {
        marker
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|part| part == *needle)
    })
}

fn collapse_inline_whitespace(text: &str) -> String {
    let mut out = String::new();
    let mut last_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else if !ch.is_control() || ch == '\n' || ch == '\t' {
            out.push(ch);
            last_space = false;
        }
    }
    out
}

fn clean_text(text: &str, limit: usize) -> String {
    let collapsed = text
        .replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let chars: Vec<char> = collapsed.chars().filter(|ch| !ch.is_control()).collect();
    if chars.len() <= limit {
        chars.into_iter().collect()
    } else {
        let mut out: String = chars.into_iter().take(limit).collect();
        out.push('…');
        out
    }
}

fn collect_nodes(node: &Handle, out: &mut Vec<Handle>) {
    out.push(node.clone());
    for child in node.children.borrow().iter() {
        collect_nodes(child, out);
    }
}

fn extract_title(nodes: &[Handle]) -> String {
    let mut title = String::new();
    let mut og_title = String::new();
    let mut h1 = String::new();
    for node in nodes {
        if let NodeData::Element { name, attrs, .. } = &node.data {
            let tag = name.local.as_ref().to_ascii_lowercase();
            let attrs = attrs.borrow();
            let attr = |key: &str| {
                attrs
                    .iter()
                    .find(|a| a.name.local.as_ref().eq_ignore_ascii_case(key))
                    .map(|a| a.value.to_string())
            };
            if tag == "meta" {
                let property = attr("property")
                    .or_else(|| attr("name"))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let content = attr("content").unwrap_or_default();
                if matches!(property.as_str(), "og:title" | "twitter:title") && og_title.is_empty()
                {
                    og_title = content;
                }
            } else if tag == "title" && title.is_empty() {
                title = collect_text(node);
            } else if tag == "h1" && h1.is_empty() {
                h1 = collect_text(node);
            }
        }
    }
    let title = if !og_title.trim().is_empty() {
        og_title
    } else if !title.trim().is_empty() {
        title
    } else {
        h1
    };
    clean_text(&strip_html(&title), MAX_LABEL)
}

#[derive(Default)]
struct ArticleMetadata {
    byline: Option<String>,
    site_name: Option<String>,
    published: Option<i64>,
    hero: Option<String>,
    canonical: Option<String>,
}

fn extract_meta(nodes: &[Handle]) -> ArticleMetadata {
    let mut metadata = ArticleMetadata::default();
    for node in nodes {
        if let NodeData::Element { name, attrs, .. } = &node.data {
            let tag = name.local.as_ref().to_ascii_lowercase();
            let attrs = attrs.borrow();
            let attr = |key: &str| {
                attrs
                    .iter()
                    .find(|a| a.name.local.as_ref().eq_ignore_ascii_case(key))
                    .map(|a| a.value.to_string())
            };
            if tag == "meta" {
                let key = attr("property")
                    .or_else(|| attr("name"))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let content = attr("content").unwrap_or_default();
                if content.trim().is_empty() {
                    continue;
                }
                match key.as_str() {
                    "author" | "article:author" | "og:article:author"
                        if metadata.byline.is_none() =>
                    {
                        metadata.byline = Some(clean_text(&content, 160));
                    }
                    "og:site_name" if metadata.site_name.is_none() => {
                        metadata.site_name = Some(clean_text(&content, 160));
                    }
                    "article:published_time" | "og:published_time" | "pubdate" | "date"
                        if metadata.published.is_none() =>
                    {
                        metadata.published = parse_date(&content);
                    }
                    "og:image" | "og:image:url" | "twitter:image" | "twitter:image:src"
                        if metadata.hero.is_none() =>
                    {
                        metadata.hero = Some(content);
                    }
                    _ => {}
                }
            } else if tag == "time" && metadata.published.is_none() {
                if let Some(datetime) = attr("datetime") {
                    metadata.published = parse_date(&datetime);
                }
            } else if tag == "link" {
                let rel = attr("rel").unwrap_or_default().to_ascii_lowercase();
                if rel.split_whitespace().any(|part| part == "canonical")
                    && metadata.canonical.is_none()
                {
                    metadata.canonical = attr("href");
                }
            }
        }
    }
    metadata
}

fn parse_html(html: &str) -> RcDom {
    parse_document(RcDom::default(), Default::default()).one(html.to_owned())
}

fn collect_text(node: &Handle) -> String {
    let mut out = String::new();
    collect_text_into(node, &mut out);
    out
}

fn collect_text_into(node: &Handle, out: &mut String) {
    match &node.data {
        NodeData::Text { contents } => out.push_str(&contents.borrow()),
        NodeData::Element { name, .. } => {
            let tag = name.local.as_ref().to_ascii_lowercase();
            if matches!(
                tag.as_str(),
                "script" | "style" | "noscript" | "svg" | "template"
            ) {
                return;
            }
            for child in node.children.borrow().iter() {
                collect_text_into(child, out);
            }
            if is_block_tag(&tag) {
                out.push(' ');
            }
        }
        NodeData::Document => {
            for child in node.children.borrow().iter() {
                collect_text_into(child, out);
            }
        }
        _ => {}
    }
}

fn collect_text_pre(node: &Handle) -> String {
    let mut out = String::new();
    for child in node.children.borrow().iter() {
        match &child.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, .. } => {
                if name.local.as_ref().eq_ignore_ascii_case("br") {
                    out.push('\n');
                } else {
                    out.push_str(&collect_text_pre(child));
                }
            }
            _ => {}
        }
    }
    out
}

fn strip_html(html: &str) -> String {
    let dom = parse_html(html);
    collect_text(&dom.document)
}

fn best_srcset(srcset: &str) -> Option<String> {
    let mut best: Option<(f64, String)> = None;
    for part in srcset.split(',') {
        let mut tokens = part.split_whitespace();
        let Some(url) = tokens.next() else { continue };
        let descriptor = tokens.next().unwrap_or("1x");
        let score = if let Some(width) = descriptor.strip_suffix('w') {
            width.parse::<f64>().unwrap_or(0.0)
        } else if let Some(scale) = descriptor.strip_suffix('x') {
            scale.parse::<f64>().map(|v| v * 1000.0).unwrap_or(0.0)
        } else {
            0.0
        };
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, url.to_owned()));
        }
    }
    best.map(|(_, url)| url)
}

fn find_first_image(node: &Handle, base: &str, _html: &str) -> Option<String> {
    for child in node.children.borrow().iter() {
        if let NodeData::Element { name, attrs, .. } = &child.data {
            if name.local.as_ref().eq_ignore_ascii_case("img") {
                let attrs = attrs.borrow();
                let attr = |key: &str| {
                    attrs
                        .iter()
                        .find(|a| a.name.local.as_ref().eq_ignore_ascii_case(key))
                        .map(|a| a.value.to_string())
                };
                let raw = attr("src")
                    .or_else(|| attr("data-src"))
                    .or_else(|| attr("data-lazy-src"))
                    .or_else(|| attr("srcset").and_then(|value| best_srcset(&value)));
                if let Some(raw) = raw
                    && !raw.starts_with("data:")
                    && let Some(url) = resolve_url(base, &raw)
                {
                    return Some(url);
                }
            }
            if let Some(url) = find_first_image(child, base, _html) {
                return Some(url);
            }
        }
    }
    None
}

fn collect_inline(node: &Handle, base: &str, out: &mut Vec<Span>) {
    match &node.data {
        NodeData::Text { contents } => {
            let text = collapse_inline_whitespace(&contents.borrow());
            if !text.is_empty() {
                out.push(Span {
                    text,
                    ..Default::default()
                });
            }
        }
        NodeData::Element { name, attrs, .. } => {
            let tag = name.local.as_ref().to_ascii_lowercase();
            if matches!(
                tag.as_str(),
                "script" | "style" | "noscript" | "svg" | "template" | "ul" | "ol" | "img"
            ) {
                return;
            }
            let attrs = attrs.borrow();
            let attr = |key: &str| {
                attrs
                    .iter()
                    .find(|a| a.name.local.as_ref().eq_ignore_ascii_case(key))
                    .map(|a| a.value.to_string())
            };
            let bold = matches!(tag.as_str(), "strong" | "b");
            let italic = matches!(tag.as_str(), "em" | "i");
            let code = matches!(tag.as_str(), "code" | "kbd" | "samp");
            let href = if tag == "a" {
                attr("href").and_then(|raw| resolve_url(base, &raw))
            } else {
                None
            };
            let mut children_spans = Vec::new();
            for child in node.children.borrow().iter() {
                collect_inline(child, base, &mut children_spans);
            }
            for mut span in children_spans {
                span.bold |= bold;
                span.italic |= italic;
                span.code |= code;
                if span.href.is_none() {
                    span.href = href.clone();
                }
                out.push(span);
            }
            if tag == "br" {
                out.push(Span {
                    text: " ".into(),
                    ..Default::default()
                });
            }
        }
        _ => {}
    }
}

fn normalize_spans(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for mut span in spans {
        span.text = collapse_inline_whitespace(&span.text);
        if span.text.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.text.ends_with(' ') && span.text.starts_with(' ') {
                span.text.remove(0);
                if span.text.is_empty() {
                    continue;
                }
            }
            if last.bold == span.bold
                && last.italic == span.italic
                && last.code == span.code
                && last.href == span.href
            {
                last.text.push_str(&span.text);
                continue;
            }
        }
        out.push(span);
    }
    while let Some(first) = out.first_mut() {
        if !first.text.starts_with(' ') {
            break;
        }
        first.text.remove(0);
        if !first.text.is_empty() {
            break;
        }
        out.remove(0);
    }
    while let Some(last) = out.last_mut() {
        if !last.text.ends_with(' ') {
            break;
        }
        last.text.pop();
        if !last.text.is_empty() {
            break;
        }
        out.pop();
    }
    out
}

fn text_to_blocks(text: &str) -> Vec<ArticleBlock> {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .chunks(60)
        .take(200)
        .map(|chunk| ArticleBlock::Paragraph {
            spans: vec![Span {
                text: chunk.join(" "),
                ..Default::default()
            }],
        })
        .collect()
}

pub fn convert_html(html: &str, base: &str) -> Vec<ArticleBlock> {
    let dom = parse_html(html);
    let mut converter = Converter::new(base);
    converter.walk(&dom.document);
    converter.flush_inline();
    postprocess_blocks(converter.blocks)
}

fn postprocess_blocks(blocks: Vec<ArticleBlock>) -> Vec<ArticleBlock> {
    let mut out: Vec<ArticleBlock> = Vec::new();
    for block in blocks {
        let keep = match &block {
            ArticleBlock::Paragraph { spans }
            | ArticleBlock::Heading { spans, .. }
            | ArticleBlock::Quote { spans } => {
                !spans.is_empty() && spans.iter().any(|span| !span.text.trim().is_empty())
            }
            ArticleBlock::List { items, .. } => !items.is_empty(),
            ArticleBlock::Code { text } => !text.trim().is_empty(),
            ArticleBlock::Image { .. } => true,
            ArticleBlock::Divider => true,
        };
        if keep {
            out.push(block);
        }
    }
    out
}

fn first_image_in_blocks(blocks: &[ArticleBlock]) -> Option<String> {
    blocks.iter().find_map(|block| match block {
        ArticleBlock::Image { url, .. } => Some(url.clone()),
        _ => None,
    })
}

fn is_full_content(blocks: &[ArticleBlock], plain: &str, explicit: bool) -> bool {
    let text_len = plain.split_whitespace().map(str::len).sum::<usize>();
    let paragraphs = blocks
        .iter()
        .filter(|block| {
            matches!(
                block,
                ArticleBlock::Paragraph { .. } | ArticleBlock::Quote { .. }
            )
        })
        .count();
    if explicit {
        text_len >= 500
            || (text_len >= 200 && paragraphs >= 3)
            || (text_len >= 280 && blocks.len() >= 3)
    } else {
        text_len >= 800 && (paragraphs >= 2 || blocks.len() >= 3)
    }
}

/// Extract the readable article from a fetched HTML page.
pub fn extract_article(bytes: &[u8], url: &str, content_type: Option<&str>) -> Result<Article> {
    let base = validate_public_url(url)
        .ok_or_else(|| anyhow!("Invalid article address"))?
        .to_string();
    if bytes.len() > MAX_ARTICLE_BYTES {
        bail!("Page is too large");
    }
    if let Some(media_type) = content_type.and_then(|value| value.split(';').next())
        && !media_type.trim().is_empty()
        && !matches!(
            media_type.trim().to_ascii_lowercase().as_str(),
            "text/html" | "application/xhtml+xml" | "text/plain"
        )
    {
        bail!("Page is not HTML or text");
    }
    let html = decode_text(bytes, content_type);
    if html.trim().is_empty() {
        bail!("Empty page");
    }
    let dom = parse_html(&html);
    let mut nodes = Vec::new();
    collect_nodes(&dom.document, &mut nodes);
    let title = extract_title(&nodes);
    let metadata = extract_meta(&nodes);
    let hero_image = metadata.hero.and_then(|raw| resolve_url(&base, &raw));
    let canonical_url = metadata
        .canonical
        .and_then(|raw| resolve_url(&base, &raw))
        .unwrap_or_else(|| base.clone());
    let root = select_content_root(&dom.document);
    let mut converter = Converter::new(&base);
    converter.walk(&root);
    converter.flush_inline();
    let blocks = postprocess_blocks(converter.blocks);
    let has_text = blocks.iter().any(|block| match block {
        ArticleBlock::Paragraph { spans } | ArticleBlock::Quote { spans } => has_prose(spans),
        ArticleBlock::List { items, .. } => items.iter().any(|item| has_prose(item)),
        ArticleBlock::Code { text } => !text.trim().is_empty(),
        _ => false,
    });
    if !has_text {
        bail!("Could not find article text");
    }
    let title = if title.is_empty() {
        blocks
            .iter()
            .find_map(|block| match block {
                ArticleBlock::Heading { spans, .. } => {
                    let text = spans
                        .iter()
                        .map(|span| span.text.as_str())
                        .collect::<String>();
                    (!text.trim().is_empty()).then_some(text)
                }
                _ => None,
            })
            .unwrap_or_default()
    } else {
        title
    };
    if title.is_empty() {
        bail!("Could not find article text");
    }
    Ok(finish_article(
        title,
        metadata.byline,
        metadata.site_name,
        metadata.published,
        Some(canonical_url),
        hero_image,
        blocks,
    ))
}

fn has_prose(spans: &[Span]) -> bool {
    spans
        .iter()
        .any(|span| span.href.is_none() && span.text.chars().any(char::is_alphanumeric))
}

fn finish_article(
    title: String,
    byline: Option<String>,
    site_name: Option<String>,
    published: Option<i64>,
    url: Option<String>,
    hero_image: Option<String>,
    mut blocks: Vec<ArticleBlock>,
) -> Article {
    let excerpt = blocks
        .iter()
        .find_map(|block| match block {
            ArticleBlock::Paragraph { spans } if has_prose(spans) => Some(
                spans
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect::<String>(),
            ),
            _ => None,
        })
        .map(|text| clean_text(&text, 260))
        .unwrap_or_default();
    // Drop the first heading if it duplicates the extracted title.
    if let Some(ArticleBlock::Heading { spans, .. }) = blocks.first() {
        let heading = spans
            .iter()
            .map(|span| span.text.as_str())
            .collect::<String>();
        if normalize_compare(&heading) == normalize_compare(&title) {
            blocks.remove(0);
        }
    }
    Article {
        title: clean_text(&title, MAX_LABEL),
        byline,
        site_name,
        published,
        url,
        hero_image,
        excerpt,
        blocks: blocks.into_iter().take(200).collect(),
        from_feed: false,
    }
}

fn normalize_compare(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn select_content_root(document: &Handle) -> Handle {
    // Prefer explicit semantic containers with the most text.
    let mut best: Option<(Handle, usize)> = None;
    visit_for_content(document, &mut best, 0);
    best.map(|(node, _)| node)
        .unwrap_or_else(|| document.clone())
}

fn visit_for_content(node: &Handle, best: &mut Option<(Handle, usize)>, depth: usize) {
    if depth > 80 {
        return;
    }
    if let NodeData::Element { name, attrs, .. } = &node.data {
        let tag = name.local.as_ref().to_ascii_lowercase();
        if matches!(
            tag.as_str(),
            "script" | "style" | "noscript" | "svg" | "template"
        ) {
            return;
        }
        let attrs = attrs.borrow();
        let attr = |key: &str| {
            attrs
                .iter()
                .find(|a| a.name.local.as_ref().eq_ignore_ascii_case(key))
                .map(|a| a.value.to_string())
        };
        if attr("hidden").is_some() || attr("aria-hidden").as_deref() == Some("true") {
            return;
        }
        if is_boilerplate_container(
            &tag,
            attr("class").unwrap_or_default().as_str(),
            attr("id").unwrap_or_default().as_str(),
        ) {
            return;
        }
        if matches!(
            tag.as_str(),
            "article" | "main" | "div" | "section" | "body"
        ) {
            let mut paragraphs_text = 0usize;
            let mut paragraph_count = 0usize;
            let mut link_text = 0usize;
            let mut descendants = Vec::new();
            collect_nodes(node, &mut descendants);
            for descendant in descendants {
                if let NodeData::Element { name, .. } = &descendant.data {
                    let child_tag = name.local.as_ref().to_ascii_lowercase();
                    if child_tag == "p" {
                        let text = collect_text(&descendant);
                        let len = text.split_whitespace().map(str::len).sum::<usize>();
                        if len > 0 {
                            paragraphs_text += len;
                            paragraph_count += 1;
                        }
                    } else if child_tag == "a" {
                        link_text += collect_text(&descendant)
                            .split_whitespace()
                            .map(str::len)
                            .sum::<usize>();
                    }
                }
            }
            let mut score = paragraphs_text + paragraph_count * 40;
            score = score.saturating_sub(link_text / 2);
            match tag.as_str() {
                "article" => score = score.saturating_add(180),
                "main" => score = score.saturating_add(120),
                "body" => score = score.saturating_add(30),
                _ => {}
            }
            if best
                .as_ref()
                .is_none_or(|(_, best_score)| score > *best_score)
            {
                *best = Some((node.clone(), score));
            }
        }
    }
    for child in node.children.borrow().iter() {
        visit_for_content(child, best, depth + 1);
    }
}

/// Build a reader article from a feed item's sanitized content.
pub fn feed_article(feed: &Feed, item_id: &str) -> Option<Article> {
    let item = feed.items.iter().find(|item| item.id == item_id)?;
    Some(Article {
        title: if item.title.is_empty() {
            "Bez tytułu".into()
        } else {
            item.title.clone()
        },
        byline: item.author.clone(),
        site_name: Some(feed.title.clone()),
        published: item.published,
        url: item.url.clone(),
        hero_image: item.image_url.clone(),
        excerpt: item.summary.clone(),
        blocks: item.content.clone(),
        from_feed: true,
    })
}

/// Merge extracted page content with feed fallback when the page yields too little.
pub fn merge_article(fallback: Article, extracted: Article) -> Article {
    let extracted_len: usize = extracted.blocks.iter().map(block_text_len).sum();
    if extracted_len < 120 && !fallback.blocks.is_empty() && fallback.from_feed {
        let mut article = fallback;
        if article.title.is_empty() || article.title == "Bez tytułu" {
            article.title = extracted.title;
        }
        if article.hero_image.is_none() {
            article.hero_image = extracted.hero_image;
        }
        if article.byline.is_none() {
            article.byline = extracted.byline;
        }
        if article.published.is_none() {
            article.published = extracted.published;
        }
        return article;
    }
    let mut article = extracted;
    if article.title.is_empty() {
        article.title = fallback.title;
    }
    if article.byline.is_none() {
        article.byline = fallback.byline;
    }
    if article.site_name.is_none() {
        article.site_name = fallback.site_name;
    }
    if article.published.is_none() {
        article.published = fallback.published;
    }
    if article.hero_image.is_none() {
        article.hero_image = fallback.hero_image;
    }
    if article.excerpt.is_empty() {
        article.excerpt = fallback.excerpt;
    }
    if article.url.is_none() {
        article.url = fallback.url;
    }
    article
}

fn block_text_len(block: &ArticleBlock) -> usize {
    match block {
        ArticleBlock::Paragraph { spans }
        | ArticleBlock::Heading { spans, .. }
        | ArticleBlock::Quote { spans } => spans_text_len(spans),
        ArticleBlock::List { items, .. } => items.iter().map(|item| spans_text_len(item)).sum(),
        ArticleBlock::Code { text } => text.len(),
        ArticleBlock::Image { .. } => 60,
        ArticleBlock::Divider => 0,
    }
}

fn spans_text_len(spans: &[Span]) -> usize {
    spans
        .iter()
        .map(|span| span.text.split_whitespace().map(str::len).sum::<usize>())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:media="http://search.yahoo.com/mrss/">
<channel>
  <title>Przykładowy kanał</title>
  <link>https://example.com/</link>
  <description>Wiadomości</description>
  <item>
    <title>Pierwszy wpis</title>
    <link>https://example.com/artykul-1</link>
    <pubDate>Mon, 15 Dec 2026 10:00:00 +0000</pubDate>
    <guid>https://example.com/artykul-1</guid>
    <description><![CDATA[<p>Zajawka <strong>pierwszego</strong> wpisu.</p>]]></description>
    <content:encoded><![CDATA[<article><h1>Pierwszy wpis</h1><p>To jest <em>pełna</em> treść artykułu z <a href="/wiecej">linkiem</a>. Pierwszy akapit rozwija temat i zawiera wystarczająco dużo słów, żeby czytnik potrafił odróżnić prawdziwy artykuł od krótkiej zajawki w kanale informacyjnym.</p><figure><img src="/img/a.jpg" alt="Zdjęcie" width="1200" height="800"><figcaption>Podpis</figcaption></figure><p>Drugi akapit z treścią, która jest wystarczająco długa, żeby wyglądać jak prawdziwy artykuł w czytniku. Opisuje szczegóły wydarzenia, tło i konsekwencje, a także zawiera dodatkowe zdania potrzebne do poprawnego rozpoznania pełnej treści wpisu.</p></article>]]></content:encoded>
    <enclosure url="https://example.com/cover.jpg" type="image/jpeg" length="1234"/>
    <author>Jan Kowalski</author>
  </item>
  <item>
    <title>Drugi wpis</title>
    <link>https://example.com/artykul-2</link>
    <description>Krótka zajawka bez pełnej treści.</description>
  </item>
</channel>
</rss>"#;

    const ATOM: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Atomowy</title>
  <link href="https://example.org/" rel="alternate"/>
  <entry>
    <title>Wpis</title>
    <id>tag:example.org,2026:1</id>
    <link href="https://example.org/wpis" rel="alternate"/>
    <updated>2026-12-15T10:00:00Z</updated>
    <author><name>Anna Nowak</name></author>
    <summary>Zajawka</summary>
    <content type="html">&lt;p&gt;Treść &lt;b&gt;atomowa&lt;/b&gt;.&lt;/p&gt;</content>
  </entry>
</feed>"#;

    const JSON_FEED: &str = r#"{
      "version": "https://jsonfeed.org/version/1.1",
      "title": "JSON Kanał",
      "home_page_url": "https://example.net/",
      "items": [
        {
          "id": "1",
          "url": "https://example.net/post",
          "title": "JSON wpis",
          "content_html": "<p>Pełna treść <strong>JSON</strong>. Ten akapit jest dłuższy, ponieważ czytnik sprawdza, czy kanał dostarcza kompletny artykuł, a nie wyłącznie krótką zapowiedź.</p><p>Drugi akapit rozwija temat i opisuje szczegóły wydarzenia. Dodatkowe zdanie pomaga też w testowaniu obrazów i metadanych.</p><p>Trzeci akapit zamyka tekst i potwierdza, że kanał przekazuje pełną treść wpisu.</p>",
          "date_published": "2026-12-15T10:00:00Z",
          "authors": [{"name": "Jan"}],
          "image": "/img.png"
        }
      ]
    }"#;

    #[test]
    fn rss_parses_full_content_images_and_roundtrips_relative_urls() {
        let feed = parse_feed(
            RSS.as_bytes(),
            "https://example.com/feed.xml",
            Some("application/rss+xml"),
        )
        .unwrap();
        assert_eq!(feed.title, "Przykładowy kanał");
        assert_eq!(feed.items.len(), 2);
        let first = &feed.items[0];
        assert_eq!(first.title, "Pierwszy wpis");
        assert_eq!(first.summary, "Zajawka pierwszego wpisu.");
        assert_eq!(
            first.image_url.as_deref(),
            Some("https://example.com/cover.jpg")
        );
        assert!(first.full_content);
        assert_eq!(first.published, Some(1_797_328_800_000));
        let text = format!("{:?}", first.content);
        assert!(text.contains("https://example.com/img/a.jpg"));
        assert!(text.contains("https://example.com/wiecej"));
        assert!(text.contains("Podpis"));
    }

    #[test]
    fn atom_and_json_feed_parse() {
        let atom = parse_feed(ATOM.as_bytes(), "https://example.org/atom.xml", None).unwrap();
        assert_eq!(atom.title, "Atomowy");
        assert_eq!(atom.items[0].author.as_deref(), Some("Anna Nowak"));
        assert_eq!(
            atom.items[0].url.as_deref(),
            Some("https://example.org/wpis")
        );
        let json = parse_feed(
            JSON_FEED.as_bytes(),
            "https://example.net/feed.json",
            Some("application/feed+json"),
        )
        .unwrap();
        assert_eq!(json.title, "JSON Kanał");
        assert_eq!(
            json.items[0].image_url.as_deref(),
            Some("https://example.net/img.png")
        );
        assert!(json.items[0].full_content);
    }

    #[test]
    fn encyclopedia_preview_starts_with_article_prose() {
        let html = br#"<title>Orbit</title><main>
          <div class="disambig">See also other uses of the word.</div>
          <table class="infobox"><tr><td>Catalog data</td></tr></table>
          <p>An orbit is the path of a body moving around another body.</p>
          <div><h2>Examples</h2><span class="mw-editsection"><a href="/edit">Edit</a></span></div>
          <p>Moons orbit planets such as <a href="/wiki/Earth">Earth</a>.</p>
          <table class="navbox"><tr><td>More topics</td></tr></table>
        </main>"#;
        let article =
            extract_article(html, "https://example.org/wiki/Orbit", Some("text/html")).unwrap();
        assert_eq!(
            article.excerpt,
            "An orbit is the path of a body moving around another body."
        );
        let body = format!("{:?}", article.blocks);
        assert!(body.contains("https://example.org/wiki/Earth"));
        for chrome in ["other uses", "Catalog data", "Edit", "More topics"] {
            assert!(!body.contains(chrome), "{chrome} leaked into the article");
        }
    }

    #[test]
    fn article_extraction_rejects_non_pages_and_link_only_directories() {
        let url = "https://example.org/";
        assert!(extract_article(b"%PDF-1.6", url, Some("application/pdf")).is_err());
        assert!(
            extract_article(
                br#"<title>Directory</title><main><p><a href="/news">News</a></p></main>"#,
                url,
                Some("text/html"),
            )
            .is_err()
        );
    }

    #[test]
    fn article_extraction_strips_scripts_nav_and_resolves_content() {
        let html = r#"<!doctype html><html><head><title>Strona &amp; tytuł</title>
          <meta property="og:site_name" content="Serwis">
          <meta name="author" content="Redakcja">
          <meta property="article:published_time" content="2026-12-15T10:00:00Z">
          <meta property="og:image" content="/hero.jpg">
          <script>alert(1)</script></head><body>
          <nav><a href="/">Strona główna</a><a href="/x">Menu</a></nav>
          <article><h1>Strona &amp; tytuł</h1>
            <p>Pierwszy akapit z <a href="https://example.com/link">linkiem</a> i <strong>pogrubieniem</strong>.</p>
            <script>window.bad()</script>
            <p>Drugi akapit. <img src="data:image/gif;base64,AAAA"> <img src="/photo.jpg" alt="Foto" width="800" height="600"></p>
            <blockquote><p>Cytat w artykule.</p></blockquote>
            <ul><li>Punkt pierwszy</li><li>Punkt drugi</li></ul>
            <div class="share-buttons">Udostępnij</div>
          </article>
          <footer>Stopka serwisu</footer></body></html>"#;
        let article = extract_article(
            html.as_bytes(),
            "https://example.com/news/1",
            Some("text/html; charset=utf-8"),
        )
        .unwrap();
        assert_eq!(article.title, "Strona & tytuł");
        assert_eq!(article.byline.as_deref(), Some("Redakcja"));
        assert_eq!(
            article.hero_image.as_deref(),
            Some("https://example.com/hero.jpg")
        );
        assert_eq!(article.published, Some(1_797_328_800_000));
        let joined = format!("{:?}", article.blocks);
        assert!(joined.contains("https://example.com/link"));
        assert!(joined.contains("https://example.com/photo.jpg"));
        assert!(joined.contains("Cytat w artykule"));
        assert!(joined.contains("Punkt pierwszy"));
        let first_paragraph = article
            .blocks
            .iter()
            .find_map(|block| match block {
                ArticleBlock::Paragraph { spans } => Some(
                    spans
                        .iter()
                        .map(|span| span.text.as_str())
                        .collect::<String>(),
                ),
                _ => None,
            })
            .unwrap();
        assert_eq!(first_paragraph, "Pierwszy akapit z linkiem i pogrubieniem.");
        assert!(!joined.contains("Udostępnij"));
        assert!(!joined.contains("Stopka"));
        assert!(!joined.contains("alert"));
        assert!(!joined.contains("data:image"));
    }

    #[test]
    fn windows_1250_feed_is_decoded() {
        let (encoded, _, _) = encoding_rs::WINDOWS_1250.encode(
            r#"<?xml version="1.0" encoding="windows-1250"?><rss version="2.0"><channel><title>Żółć</title><link>https://example.pl/</link><item><title>Łódź</title><link>https://example.pl/1</link></item></channel></rss>"#,
        );
        let feed = parse_feed(
            &encoded,
            "https://example.pl/feed",
            Some("application/rss+xml"),
        )
        .unwrap();
        assert_eq!(feed.title, "Żółć");
        assert_eq!(feed.items[0].title, "Łódź");
    }

    #[test]
    fn dangerous_and_local_urls_are_rejected() {
        assert!(validate_public_url("https://example.com/feed").is_some());
        assert!(validate_public_url("http://127.0.0.1/admin").is_none());
        assert!(validate_public_url("http://192.168.1.1/").is_none());
        assert!(validate_public_url("http://localhost:8080/").is_none());
        assert!(validate_public_url("http://[::1]/").is_none());
        assert!(validate_public_url("https://user:pass@example.com/").is_none());
        assert!(validate_public_url("file:///etc/passwd").is_none());
        assert!(validate_public_url("javascript:alert(1)").is_none());
        assert!(validate_public_url("https://example.com:0/").is_none());
    }

    #[test]
    fn malformed_xml_returns_error() {
        assert!(parse_feed(b"<rss><channel>", "https://example.com/feed", None).is_err());
        assert!(
            parse_feed(
                b"<html><body>hi</body></html>",
                "https://example.com/feed",
                None
            )
            .is_err()
        );
    }

    #[test]
    fn html_to_text_handles_plain_text_and_markup() {
        assert_eq!(strip_html("Plain title"), "Plain title");
        assert_eq!(strip_html("<p>Hello <b>world</b></p>"), "Hello world ");
    }

    #[test]
    fn feed_article_fallback_merges_sparse_page_with_rss_content() {
        let feed = parse_feed(RSS.as_bytes(), "https://example.com/feed.xml", None).unwrap();
        let item = &feed.items[0];
        let fallback = feed_article(&feed, &item.id).unwrap();
        assert!(fallback.from_feed);
        assert_eq!(fallback.blocks.len(), item.content.len());
        let sparse = Article {
            title: "Krótki tytuł".into(),
            blocks: vec![ArticleBlock::Paragraph {
                spans: vec![Span {
                    text: "Za krótko".into(),
                    ..Default::default()
                }],
            }],
            ..Default::default()
        };
        let merged = merge_article(fallback.clone(), sparse);
        assert_eq!(merged.title, fallback.title);
        assert_eq!(merged.blocks, fallback.blocks);
    }
}
