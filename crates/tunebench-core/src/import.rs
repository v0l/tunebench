#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedChannel {
    pub id: String,
    pub title: String,
    pub handle: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    Json,
    TakeoutCsv,
    Opml,
}

pub fn is_channel_id(id: &str) -> bool {
    id.len() == 24
        && id.starts_with("UC")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn channel_id_in(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(at) = rest.find("UC") {
        let cand: String = rest[at..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if is_channel_id(&cand) {
            return Some(cand);
        }
        rest = &rest[at + 2..];
    }
    None
}

pub fn detect(text: &str) -> Option<ImportFormat> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with('[') || t.starts_with('{') {
        Some(ImportFormat::Json)
    } else if t.starts_with('<') {
        Some(ImportFormat::Opml)
    } else if t
        .lines()
        .next()
        .is_some_and(|l| l.to_ascii_lowercase().contains("channel id"))
    {
        Some(ImportFormat::TakeoutCsv)
    } else {
        None
    }
}

pub fn import(text: &str) -> Result<Vec<ImportedChannel>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let channels = match detect(text) {
        Some(ImportFormat::Json) => import_json(text)?,
        Some(ImportFormat::TakeoutCsv) => import_csv(text)?,
        Some(ImportFormat::Opml) => import_opml(text)?,
        None => {
            return Err(
                "unknown subscriptions file: expected a JSON list, a Takeout subscriptions.csv or an OPML file"
                    .into(),
            );
        }
    };
    Ok(dedupe(channels))
}

fn dedupe(channels: Vec<ImportedChannel>) -> Vec<ImportedChannel> {
    let mut seen = std::collections::HashSet::new();
    channels
        .into_iter()
        .filter(|c| seen.insert(c.id.clone()))
        .collect()
}

fn json_str(v: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn import_json(text: &str) -> Result<Vec<ImportedChannel>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("subscriptions JSON: {e}"))?;
    let list = match &v {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => o
            .values()
            .find_map(|x| x.as_array().cloned())
            .ok_or("subscriptions JSON object holds no list")?,
        _ => return Err("subscriptions JSON is not a list".into()),
    };
    let mut out = Vec::new();
    for item in &list {
        let id = json_str(item, &["id", "channel_id", "channelId"])
            .or_else(|| json_str(item, &["url", "link"]).and_then(|u| channel_id_in(&u)));
        let Some(id) = id.filter(|i| is_channel_id(i)) else {
            log::warn!("subscriptions JSON item without a channel id skipped");
            continue;
        };
        out.push(ImportedChannel {
            title: json_str(item, &["title", "name"]).unwrap_or_else(|| id.clone()),
            handle: json_str(item, &["handle"]),
            id,
        });
    }
    Ok(out)
}

fn import_csv(text: &str) -> Result<Vec<ImportedChannel>, String> {
    let mut rd = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rd
        .headers()
        .map_err(|e| format!("subscriptions CSV: {e}"))?
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    let col = |name: &str| headers.iter().position(|h| h == name);
    let id_col = col("channel id").ok_or("subscriptions CSV has no Channel Id column")?;
    let title_col = col("channel title");
    let url_col = col("channel url");
    let mut out = Vec::new();
    for rec in rd.records() {
        let rec = rec.map_err(|e| format!("subscriptions CSV: {e}"))?;
        let id = rec
            .get(id_col)
            .map(str::trim)
            .filter(|i| is_channel_id(i))
            .map(str::to_string)
            .or_else(|| url_col.and_then(|c| rec.get(c)).and_then(channel_id_in));
        let Some(id) = id else { continue };
        out.push(ImportedChannel {
            title: title_col
                .and_then(|c| rec.get(c))
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| id.clone()),
            handle: None,
            id,
        });
    }
    Ok(out)
}

fn import_opml(text: &str) -> Result<Vec<ImportedChannel>, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| format!("OPML: {e}"))?;
    let mut out = Vec::new();
    for o in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "outline")
    {
        let Some(id) = o
            .attribute("xmlUrl")
            .or_else(|| o.attribute("htmlUrl"))
            .and_then(channel_id_in)
        else {
            continue;
        };
        out.push(ImportedChannel {
            title: o
                .attribute("title")
                .or_else(|| o.attribute("text"))
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| id.clone()),
            handle: None,
            id,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "UCbbbbbbbbbbbbbbbbbbbb-_";

    #[test]
    fn the_json_list_shape_imports_ids_titles_and_handles() {
        let text = format!(
            r#"[{{"id":"{A}","handle":"@madeup","title":"Made Up Beats"}},{{"id":"{B}","title":"Other"}},{{"id":"nope"}},{{"id":"{A}","title":"dup"}}]"#
        );
        let c = import(&text).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].id, A);
        assert_eq!(c[0].handle.as_deref(), Some("@madeup"));
        assert_eq!(c[0].title, "Made Up Beats");
        assert_eq!(c[1].id, B);
        assert_eq!(c[1].handle, None);
    }

    #[test]
    fn the_takeout_csv_imports_with_a_bom_and_quoted_titles() {
        let text = format!(
            "\u{feff}Channel Id,Channel Url,Channel Title\n{A},http://www.youtube.com/channel/{A},\"Beats, Made Up\"\n,http://www.youtube.com/channel/{B},Other\n\n"
        );
        let c = import(&text).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].title, "Beats, Made Up");
        assert_eq!(c[1].id, B);
    }

    #[test]
    fn an_opml_export_imports_from_the_feed_urls() {
        let text = format!(
            r#"<?xml version="1.0"?><opml version="1.1"><body><outline text="YouTube Subscriptions" title="YouTube Subscriptions"><outline text="Made Up Beats" title="Made Up Beats" type="rss" xmlUrl="https://www.youtube.com/feeds/videos.xml?channel_id={A}"/><outline text="Not YouTube" xmlUrl="https://example.org/feed"/></outline></body></opml>"#
        );
        let c = import(&text).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].id, A);
        assert_eq!(c[0].title, "Made Up Beats");
    }

    #[test]
    fn an_unknown_file_is_refused_with_the_formats_named() {
        let e = import("hello world").unwrap_err();
        assert!(e.contains("OPML"), "{e}");
    }

    #[test]
    fn channel_ids_are_found_inside_urls() {
        assert_eq!(
            channel_id_in(&format!("https://youtube.com/channel/{A}/videos")),
            Some(A.to_string())
        );
        assert_eq!(channel_id_in("https://youtube.com/@UCLA"), None);
    }
}
