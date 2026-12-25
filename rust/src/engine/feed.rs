//! Reads podcast feeds (RSS 2.0 with the iTunes and Podcasting 2.0 tags, and Atom),
//! OPML subscription lists, and the plain-text bits of HTML show notes.

use anyhow::{bail, Result};
use roxmltree::{Document, Node, ParsingOptions};

#[derive(Debug, Clone, Default)]
pub struct Feed {
    pub title: String,
    pub author: String,
    pub description: String,
    pub link: String,
    pub image: String,
    pub language: String,
    pub episodes: Vec<FeedEpisode>,
}

#[derive(Debug, Clone, Default)]
pub struct FeedEpisode {
    pub guid: String,
    pub title: String,
    /// Plain text.
    pub description: String,
    /// Milliseconds since 1970, 0 when unknown.
    pub published: i64,
    pub duration_secs: i64,
    pub url: String,
    pub mime: String,
    pub size: i64,
    pub image: String,
    pub link: String,
    pub season: i64,
    pub number: i64,
}

/// Make the XML that real feeds send acceptable to a strict parser.
fn sanitize(xml: &str) -> String {
    let xml = xml.trim_start_matches('\u{feff}').trim_start();
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    // HTML entities (&nbsp; &rsquo; …) are common outside CDATA but unknown to XML.
    while let Some(i) = rest.find(['&', '<']) {
        out.push_str(&rest[..i]);
        if rest[i..].starts_with('<') {
            // CDATA is taken as it is.
            let end = if rest[i..].starts_with("<![CDATA[") {
                rest[i..].find("]]>").map(|e| i + e + 3).unwrap_or(rest.len())
            } else {
                i + 1
            };
            out.push_str(&rest[i..end]);
            rest = &rest[end..];
            continue;
        }
        let tail = &rest[i + 1..];
        let end = tail.find(';').filter(|&e| e <= 10);
        let name = end.map(|e| &tail[..e]);
        match name {
            Some(n) if ["amp", "lt", "gt", "quot", "apos"].contains(&n) || n.starts_with('#') => {
                out.push('&');
                out.push_str(n);
                out.push(';');
                rest = &tail[n.len() + 1..];
            }
            Some(n) if n.chars().all(|c| c.is_ascii_alphanumeric()) && !n.is_empty() => {
                match html_entity(n) {
                    Some(c) => out.push_str(&format!("&#{};", c as u32)),
                    None => out.push_str(&format!("&amp;{n};")),
                }
                rest = &tail[n.len() + 1..];
            }
            _ => {
                out.push_str("&amp;");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    // Control characters are not allowed in XML 1.0.
    out.retain(|c| !(c.is_control() && !matches!(c, '\n' | '\r' | '\t')));
    out
}

fn html_entity(name: &str) -> Option<char> {
    Some(match name {
        "nbsp" => '\u{a0}',
        "rsquo" => '’',
        "lsquo" => '‘',
        "rdquo" => '”',
        "ldquo" => '“',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "eacute" => 'é',
        "egrave" => 'è',
        "aacute" => 'á',
        "agrave" => 'à',
        "iacute" => 'í',
        "oacute" => 'ó',
        "uacute" => 'ú',
        "ntilde" => 'ñ',
        "ccedil" => 'ç',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "auml" => 'ä',
        "szlig" => 'ß',
        "bull" => '•',
        "middot" => '·',
        "laquo" => '«',
        "raquo" => '»',
        "euro" => '€',
        "pound" => '£',
        _ => return None,
    })
}

fn parse_doc(xml: &str) -> Result<Document<'_>> {
    let opt = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    Ok(Document::parse_with_options(xml, opt)?)
}

fn child<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

/// A child by local name and (optional) namespace marker found in its namespace URI.
fn child_ns<'a>(n: Node<'a, 'a>, name: &str, ns: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| {
        c.is_element()
            && c.tag_name().name() == name
            && c.tag_name().namespace().unwrap_or("").contains(ns)
    })
}

fn plain<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| {
        c.is_element() && c.tag_name().name() == name && c.tag_name().namespace().is_none()
    })
}

fn text_of(n: Option<Node>) -> String {
    n.map(|n| n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect::<String>())
        .unwrap_or_default()
        .trim()
        .to_string()
}

pub fn parse(xml: &str) -> Result<Feed> {
    let clean = sanitize(xml);
    let doc = parse_doc(&clean)?;
    let root = doc.root_element();
    match root.tag_name().name() {
        "rss" | "RDF" => {
            let Some(channel) = child(root, "channel") else { bail!("this feed has no channel") };
            Ok(parse_rss(channel, root))
        }
        "feed" => Ok(parse_atom(root)),
        other => bail!("not a podcast feed (found <{other}>)"),
    }
}

const ITUNES: &str = "itunes.com";
const PODCAST: &str = "podcastindex.org";
const MEDIA: &str = "search.yahoo.com/mrss";
const YOUTUBE: &str = "youtube.com/xml/schemas";

/// Mime type given to episodes that are web videos (YouTube), downloaded with yt-dlp.
pub const WEB_VIDEO: &str = "video/x-web-page";

fn parse_rss<'a>(channel: Node<'a, 'a>, root: Node<'a, 'a>) -> Feed {
    let image = child_ns(channel, "image", ITUNES)
        .and_then(|i| i.attribute("href"))
        .map(str::to_string)
        .or_else(|| plain(channel, "image").map(|i| text_of(plain(i, "url"))))
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    let author = [
        text_of(child_ns(channel, "author", ITUNES)),
        text_of(child_ns(channel, "owner", ITUNES).and_then(|o| child_ns(o, "name", ITUNES))),
        text_of(plain(channel, "managingEditor")),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or_default();
    let description = {
        let d = text_of(plain(channel, "description"));
        if d.is_empty() { text_of(child_ns(channel, "summary", ITUNES)) } else { d }
    };
    // RSS 1.0 (RDF) keeps items beside the channel.
    let items: Vec<Node> = if root.tag_name().name() == "RDF" {
        root.children().filter(|c| c.is_element() && c.tag_name().name() == "item").collect()
    } else {
        channel.children().filter(|c| c.is_element() && c.tag_name().name() == "item").collect()
    };
    let mut episodes = Vec::new();
    for item in items {
        let enclosure = plain(item, "enclosure")
            .or_else(|| child_ns(item, "content", MEDIA).filter(|m| m.attribute("url").is_some()));
        let Some(enc) = enclosure else { continue };
        let url = enc.attribute("url").unwrap_or("").trim().to_string();
        if url.is_empty() {
            continue;
        }
        let mime = enc.attribute("type").unwrap_or("").to_string();
        if !mime.is_empty() && !mime.starts_with("audio") && !mime.starts_with("video") {
            continue;
        }
        let title = text_of(plain(item, "title"));
        let guid = {
            let g = text_of(plain(item, "guid"));
            if g.is_empty() { url.clone() } else { g }
        };
        let notes = [
            text_of(child_ns(item, "encoded", "purl.org/rss/1.0/modules/content")),
            text_of(plain(item, "description")),
            text_of(child_ns(item, "summary", ITUNES)),
        ]
        .into_iter()
        .max_by_key(|s| s.len())
        .unwrap_or_default();
        episodes.push(FeedEpisode {
            guid,
            title: html_to_text(&title),
            description: html_to_text(&notes),
            published: parse_date(&text_of(plain(item, "pubDate").or_else(|| child_ns(item, "date", "purl.org/dc")))),
            duration_secs: parse_duration(&text_of(child_ns(item, "duration", ITUNES))),
            url,
            mime,
            size: enc.attribute("length").and_then(|l| l.trim().parse().ok()).unwrap_or(0),
            image: child_ns(item, "image", ITUNES)
                .and_then(|i| i.attribute("href"))
                .unwrap_or("")
                .to_string(),
            link: text_of(plain(item, "link")),
            season: text_of(child_ns(item, "season", ITUNES))
                .parse()
                .or_else(|_| text_of(child_ns(item, "season", PODCAST)).parse())
                .unwrap_or(0),
            number: text_of(child_ns(item, "episode", ITUNES))
                .parse()
                .or_else(|_| text_of(child_ns(item, "episode", PODCAST)).parse::<f64>().map(|f| f as i64))
                .unwrap_or(0),
        });
    }
    Feed {
        title: html_to_text(&text_of(plain(channel, "title"))),
        author: html_to_text(&author),
        description: html_to_text(&description),
        link: text_of(plain(channel, "link")),
        image,
        language: text_of(plain(channel, "language")),
        episodes,
    }
}

fn parse_atom<'a>(feed: Node<'a, 'a>) -> Feed {
    let atom = |n: Node<'a, 'a>, name: &str| child(n, name);
    let link_of = |n: Node<'a, 'a>, rel: &str| {
        n.children()
            .filter(|c| c.is_element() && c.tag_name().name() == "link")
            .find(|c| c.attribute("rel").unwrap_or("alternate") == rel)
            .and_then(|c| c.attribute("href"))
            .unwrap_or("")
            .to_string()
    };
    let mut episodes = Vec::new();
    for entry in feed.children().filter(|c| c.is_element() && c.tag_name().name() == "entry") {
        let enc = entry.children().find(|c| {
            c.is_element() && c.tag_name().name() == "link" && c.attribute("rel") == Some("enclosure")
        });
        // YouTube channel and playlist feeds: each entry is a video page, fetched with yt-dlp.
        let group = child_ns(entry, "group", MEDIA);
        let is_video = enc.is_none() && child_ns(entry, "videoId", YOUTUBE).is_some();
        let (url, mime, size) = match enc {
            Some(e) => (
                e.attribute("href").unwrap_or("").to_string(),
                e.attribute("type").unwrap_or("").to_string(),
                e.attribute("length").and_then(|l| l.parse().ok()).unwrap_or(0),
            ),
            None if is_video => (link_of(entry, "alternate"), WEB_VIDEO.to_string(), 0),
            None => continue,
        };
        // Shorts make poor listening; leave them out.
        if url.is_empty() || (is_video && url.contains("/shorts/")) {
            continue;
        }
        let media_notes = text_of(group.and_then(|g| child_ns(g, "description", MEDIA)));
        let notes = [text_of(atom(entry, "content")), text_of(atom(entry, "summary")), media_notes]
            .into_iter()
            .max_by_key(|s| s.len())
            .unwrap_or_default();
        let id = text_of(atom(entry, "id"));
        let image = group
            .and_then(|g| child_ns(g, "thumbnail", MEDIA))
            .and_then(|t| t.attribute("url"))
            .unwrap_or("")
            .to_string();
        episodes.push(FeedEpisode {
            guid: if id.is_empty() { url.clone() } else { id },
            title: html_to_text(&text_of(atom(entry, "title"))),
            description: html_to_text(&notes),
            published: parse_date(&text_of(atom(entry, "published").or_else(|| atom(entry, "updated")))),
            duration_secs: parse_duration(&text_of(child_ns(entry, "duration", ITUNES))),
            link: if is_video { url.clone() } else { link_of(entry, "alternate") },
            url,
            mime,
            size,
            image,
            season: 0,
            number: 0,
        });
    }
    Feed {
        title: html_to_text(&text_of(atom(feed, "title"))),
        author: text_of(atom(feed, "author").and_then(|a| atom(a, "name"))),
        description: html_to_text(&text_of(atom(feed, "subtitle"))),
        link: link_of(feed, "alternate"),
        image: [text_of(atom(feed, "logo")), text_of(atom(feed, "icon"))]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default(),
        language: feed.attribute(("http://www.w3.org/XML/1998/namespace", "lang")).unwrap_or("").to_string(),
        episodes,
    }
}

/// One subscription in an OPML file.
#[derive(Debug, Clone, PartialEq)]
pub struct OpmlFeed {
    pub title: String,
    pub url: String,
}

pub fn parse_opml(xml: &str) -> Result<Vec<OpmlFeed>> {
    let clean = sanitize(xml);
    let doc = parse_doc(&clean)?;
    let mut out = Vec::new();
    for n in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "outline") {
        let url = n.attribute("xmlUrl").or_else(|| n.attribute("xmlurl")).unwrap_or("").trim();
        if url.is_empty() {
            continue;
        }
        let title = n.attribute("title").or_else(|| n.attribute("text")).unwrap_or("").to_string();
        if !out.iter().any(|f: &OpmlFeed| f.url == url) {
            out.push(OpmlFeed { title, url: url.to_string() });
        }
    }
    if out.is_empty() {
        bail!("no podcasts found in this file");
    }
    Ok(out)
}

pub fn write_opml(feeds: &[OpmlFeed]) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head><title>Reelstow podcasts</title></head>\n  <body>\n",
    );
    for f in feeds {
        s.push_str(&format!(
            "    <outline type=\"rss\" text=\"{0}\" title=\"{0}\" xmlUrl=\"{1}\"/>\n",
            xml_attr(&f.title),
            xml_attr(&f.url)
        ));
    }
    s.push_str("  </body>\n</opml>\n");
    s
}

fn xml_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Show notes as plain text: tags removed, paragraphs kept, entities decoded.
pub fn html_to_text(html: &str) -> String {
    if !html.contains('<') && !html.contains('&') {
        return html.trim().to_string();
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find('>') else {
            out.push_str(tail);
            rest = "";
            break;
        };
        let tag = tail[1..end].trim().to_ascii_lowercase();
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        match name.as_str() {
            "br" => out.push('\n'),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" | "blockquote" | "tr" if tag.starts_with('/') => {
                out.push_str("\n\n")
            }
            "li" if !tag.starts_with('/') => out.push_str("\n• "),
            "script" | "style" if !tag.starts_with('/') => {
                let close = format!("</{name}");
                rest = match tail.to_ascii_lowercase().find(&close) {
                    Some(c) => &tail[c..],
                    None => "",
                };
                continue;
            }
            _ => {}
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    let decoded = decode_entities(&out);
    // Tidy whitespace: single spaces, at most one blank line.
    let mut lines: Vec<String> = Vec::new();
    for line in decoded.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() && lines.last().is_some_and(|p| p.is_empty()) {
            continue;
        }
        lines.push(l);
    }
    lines.join("\n").trim().to_string()
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        let end = tail.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let n = &tail[..e];
            let c = match n {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" => Some('\''),
                _ if n.starts_with("#x") || n.starts_with("#X") => {
                    u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32)
                }
                _ if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
                _ => html_entity(n),
            };
            c.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(if c == '\u{a0}' { ' ' } else { c });
                rest = &tail[e + 1..];
            }
            None => {
                out.push('&');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// "01:02:03", "62:03", "3723" or "3723.5" -> seconds.
pub fn parse_duration(s: &str) -> i64 {
    let s = s.trim();
    if s.is_empty() {
        return 0;
    }
    let mut total = 0f64;
    for part in s.split(':') {
        let Ok(v) = part.trim().parse::<f64>() else { return 0 };
        total = total * 60.0 + v;
    }
    total.round() as i64
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// RFC 822 dates ("Wed, 23 Dec 2026 14:40:04 +0000", "GMT", "EST") and ISO 8601
/// ("2026-12-23T14:40:04Z") -> milliseconds since 1970 (0 when unreadable).
pub fn parse_date(s: &str) -> i64 {
    let s = s.trim();
    if s.is_empty() {
        return 0;
    }
    if s.len() >= 10 && s.as_bytes()[4] == b'-' {
        return parse_iso(s);
    }
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let words: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let mut day = None;
    let mut month = None;
    let mut year = None;
    let mut time = (0i64, 0i64, 0i64);
    let mut offset_min = 0i64;
    for w in words {
        let lw = w.to_ascii_lowercase();
        if let Some(m) = MONTHS.iter().position(|m| lw.starts_with(m)) {
            if lw.len() <= 9 && lw.chars().all(|c| c.is_ascii_alphabetic() || c == '.') {
                month = Some(m as i64 + 1);
                continue;
            }
        }
        if w.contains(':') {
            let p: Vec<i64> = w.split(':').filter_map(|x| x.parse().ok()).collect();
            time = (*p.first().unwrap_or(&0), *p.get(1).unwrap_or(&0), *p.get(2).unwrap_or(&0));
            continue;
        }
        if (w.starts_with('+') || w.starts_with('-')) && w.len() == 5 {
            if let (Ok(h), Ok(m)) = (w[1..3].parse::<i64>(), w[3..5].parse::<i64>()) {
                let sign = if w.starts_with('-') { -1 } else { 1 };
                offset_min = sign * (h * 60 + m);
            }
            continue;
        }
        let zone = match lw.as_str() {
            "est" => Some(-300),
            "edt" => Some(-240),
            "cst" => Some(-360),
            "cdt" => Some(-300),
            "mst" => Some(-420),
            "mdt" => Some(-360),
            "pst" => Some(-480),
            "pdt" => Some(-420),
            "gmt" | "ut" | "utc" | "z" => Some(0),
            _ => None,
        };
        if let Some(z) = zone {
            offset_min = z;
            continue;
        }
        if let Ok(n) = w.parse::<i64>() {
            if n > 31 || (day.is_some() && year.is_none()) {
                year = Some(if n < 100 { n + 2000 } else { n });
            } else if day.is_none() {
                day = Some(n);
            }
        }
    }
    match (day, month, year) {
        (Some(d), Some(m), Some(y)) => {
            let secs = days_from_civil(y, m, d) * 86_400 + time.0 * 3600 + time.1 * 60 + time.2 - offset_min * 60;
            secs * 1000
        }
        _ => 0,
    }
}

fn parse_iso(s: &str) -> i64 {
    let num = |a: usize, b: usize| s.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (num(0, 4), num(5, 7), num(8, 10)) else { return 0 };
    let (h, mi, se) = if s.len() >= 19 {
        (num(11, 13).unwrap_or(0), num(14, 16).unwrap_or(0), num(17, 19).unwrap_or(0))
    } else {
        (0, 0, 0)
    };
    let tail = s.get(19..).unwrap_or("");
    let tail = tail.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = if tail.len() >= 6 && (tail.starts_with('+') || tail.starts_with('-')) {
        let sign = if tail.starts_with('-') { -1 } else { 1 };
        let h: i64 = tail[1..3].parse().unwrap_or(0);
        let m: i64 = tail[4..6].parse().unwrap_or(0);
        sign * (h * 60 + m)
    } else {
        0
    };
    (days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + se - offset * 60) * 1000
}

/// The picture a web page offers for sharing (`<meta property="og:image">`).
pub fn find_page_image(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<meta") {
        let start = from + i;
        let end = lower[start..].find('>').map(|e| start + e)?;
        let tag = &html[start..end];
        let ltag = &lower[start..end];
        if ltag.contains("og:image") && !ltag.contains("og:image:") {
            if let Some(c) = attr_value(tag, "content").filter(|c| c.starts_with("http")) {
                return Some(decode_entities(&c));
            }
        }
        from = end;
    }
    None
}

/// The address of a feed a web page announces (`<link rel="alternate" type="application/rss+xml">`).
pub fn find_feed_link(html: &str, base: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("<link") {
        let start = from + i;
        let end = lower[start..].find('>').map(|e| start + e)?;
        let tag = &html[start..end];
        let ltag = &lower[start..end];
        if ltag.contains("alternate") && (ltag.contains("rss+xml") || ltag.contains("atom+xml")) {
            if let Some(href) = attr_value(tag, "href") {
                let href = decode_entities(&href);
                return reqwest::Url::parse(base)
                    .ok()
                    .and_then(|b| b.join(&href).ok())
                    .map(|u| u.to_string())
                    .or(Some(href));
            }
        }
        from = end;
    }
    None
}

fn attr_value(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let i = lower.find(&format!("{name}="))?;
    let rest = &tag[i + name.len() + 1..];
    let (q, rest) = match rest.chars().next()? {
        c @ ('"' | '\'') => (c, &rest[1..]),
        _ => (' ', rest),
    };
    let end = rest.find(q).unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd" xmlns:content="http://purl.org/rss/1.0/modules/content/">
<channel>
  <title>The Test Show</title>
  <link>https://example.com/show</link>
  <language>en-us</language>
  <description>A show &amp; more&nbsp;things.</description>
  <itunes:author>Jane Host</itunes:author>
  <itunes:image href="https://example.com/art.jpg"/>
  <item>
    <title>Episode 2: The sequel</title>
    <guid isPermaLink="false">ep-2</guid>
    <pubDate>Wed, 23 Dec 2026 14:40:04 +0000</pubDate>
    <itunes:duration>01:02:03</itunes:duration>
    <itunes:episode>2</itunes:episode>
    <itunes:season>1</itunes:season>
    <description>short</description>
    <content:encoded><![CDATA[<p>Longer <b>notes</b> here.</p><ul><li>One</li><li>Two</li></ul>]]></content:encoded>
    <enclosure url="https://example.com/2.mp3" length="1234" type="audio/mpeg"/>
  </item>
  <item>
    <title>Not an episode</title>
    <link>https://example.com/blog</link>
  </item>
  <item>
    <title><![CDATA[Episode 1 & more]]></title>
    <pubDate>Tue, 1 Dec 2026 06:00:00 EST</pubDate>
    <itunes:duration>754</itunes:duration>
    <enclosure url="https://example.com/1.m4a" type="audio/x-m4a"/>
  </item>
</channel>
</rss>"#;

    #[test]
    fn reads_rss() {
        let f = parse(RSS).unwrap();
        assert_eq!(f.title, "The Test Show");
        assert_eq!(f.author, "Jane Host");
        assert_eq!(f.image, "https://example.com/art.jpg");
        assert_eq!(f.description, "A show & more things.");
        assert_eq!(f.language, "en-us");
        assert_eq!(f.episodes.len(), 2);
        let e = &f.episodes[0];
        assert_eq!(e.guid, "ep-2");
        assert_eq!(e.duration_secs, 3723);
        assert_eq!((e.season, e.number), (1, 2));
        assert_eq!(e.size, 1234);
        assert_eq!(e.description, "Longer notes here.\n\n• One\n• Two");
        assert_eq!(e.published, parse_iso("2026-12-23T14:40:04Z"));
        let e1 = &f.episodes[1];
        assert_eq!(e1.title, "Episode 1 & more");
        assert_eq!(e1.guid, "https://example.com/1.m4a");
        assert_eq!(e1.published, parse_iso("2026-12-01T11:00:00Z"));
        assert_eq!(e1.duration_secs, 754);
    }

    #[test]
    fn reads_atom_and_opml() {
        let atom = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Atom cast</title>
          <entry><id>a1</id><title>First</title><updated>2026-01-02T03:04:05+02:00</updated>
          <link rel="enclosure" href="https://x.org/a.mp3" type="audio/mpeg" length="5"/></entry></feed>"#;
        let f = parse(atom).unwrap();
        assert_eq!(f.title, "Atom cast");
        assert_eq!(f.episodes[0].url, "https://x.org/a.mp3");
        assert_eq!(f.episodes[0].published, parse_iso("2026-01-02T01:04:05Z"));

        let opml = r#"<opml><body><outline text="Group"><outline text="A &amp; B" type="rss" xmlUrl="https://a.org/feed"/></outline>
          <outline title="C" xmlUrl="https://c.org/rss"/></body></opml>"#;
        let feeds = parse_opml(opml).unwrap();
        assert_eq!(feeds, vec![
            OpmlFeed { title: "A & B".into(), url: "https://a.org/feed".into() },
            OpmlFeed { title: "C".into(), url: "https://c.org/rss".into() },
        ]);
        assert_eq!(parse_opml(&write_opml(&feeds)).unwrap(), feeds);
    }

    #[test]
    fn dates_and_links() {
        assert_eq!(parse_date("2026-12-23"), parse_iso("2026-12-23T00:00:00Z"));
        assert_eq!(parse_date("23 Dec 2026 14:40 GMT"), parse_iso("2026-12-23T14:40:00Z"));
        assert_eq!(parse_date("nonsense"), 0);
        assert_eq!(parse_duration("1:00"), 60);
        let html = r#"<head><link rel="alternate" type="application/rss+xml" title="x" href="/feed.xml?a=1&amp;b=2"></head>"#;
        assert_eq!(find_feed_link(html, "https://ex.org/pod/").as_deref(), Some("https://ex.org/feed.xml?a=1&b=2"));
        let page = r#"<meta property="og:image:width" content="900"><meta property="og:image" content="https://yt3.example/a.jpg">"#;
        assert_eq!(find_page_image(page).as_deref(), Some("https://yt3.example/a.jpg"));
    }

    #[test]
    fn reads_youtube_channel_feeds() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom">
 <title>Some Channel</title>
 <link rel="alternate" href="https://www.youtube.com/channel/UCabc"/>
 <author><name>Some Channel</name></author>
 <entry>
  <id>yt:video:short1</id><yt:videoId>short1</yt:videoId>
  <title>A short</title>
  <link rel="alternate" href="https://www.youtube.com/shorts/short1"/>
  <published>2026-12-15T14:00:07+00:00</published>
 </entry>
 <entry>
  <id>yt:video:vid1</id><yt:videoId>vid1</yt:videoId>
  <title>A long talk &amp; more</title>
  <link rel="alternate" href="https://www.youtube.com/watch?v=vid1"/>
  <published>2026-12-10T10:00:00+00:00</published>
  <media:group>
   <media:thumbnail url="https://i2.ytimg.com/vi/vid1/hqdefault.jpg" width="480" height="360"/>
   <media:description>What the talk is about.</media:description>
  </media:group>
 </entry>
</feed>"#;
        let f = parse(xml).unwrap();
        assert_eq!(f.title, "Some Channel");
        assert_eq!(f.link, "https://www.youtube.com/channel/UCabc");
        assert_eq!(f.episodes.len(), 1, "shorts are left out");
        let e = &f.episodes[0];
        assert_eq!(e.url, "https://www.youtube.com/watch?v=vid1");
        assert_eq!(e.mime, WEB_VIDEO);
        assert_eq!(e.guid, "yt:video:vid1");
        assert_eq!(e.title, "A long talk & more");
        assert_eq!(e.description, "What the talk is about.");
        assert_eq!(e.image, "https://i2.ytimg.com/vi/vid1/hqdefault.jpg");
        assert!(e.published > 0);
    }
}
